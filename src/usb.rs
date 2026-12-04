use embassy_futures::join::join3;
use embassy_futures::select::select;
use embassy_rp::{peripherals::USB, usb::Driver};
use embassy_time::{Duration, Instant, with_timeout};
use embassy_usb::{
    Builder, Config,
    class::{cdc_acm, hid},
    driver::EndpointError,
};
use rp_morse::protocol::{Command, parse, usage};

use crate::controller::{COMMANDS, KEYBOARD, REPLIES};
use crate::screen::{self, Request};

const PACKET: usize = 64;
const HELP: &str = "status | speed 5..60 | spacing 5..60 | mode a|b | tx on|off | hid on|off\r\n\
    dit [ms] | dah [ms] | squeeze [ms] | release\r\n\
    memory 1..4 | store 1..4 [message] | play 1..4 | stop | clear\r\n\
    display | display reset|redraw|test [blocking|dma]\r\n\
    display speed 100000..32000000 | bootloader\r\n";
const REPORT_BYTES: usize = 8;

// Standard keyboard array report, including the modifier and reserved bytes.
const KEYBOARD_DESCRIPTOR: &[u8] = &[
    0x05, 0x01, // Generic desktop
    0x09, 0x06, // Keyboard
    0xa1, 0x01, // Application collection
    0x05, 0x07, // Keyboard usage page
    0x19, 0xe0, 0x29, 0xe7, // Modifier range
    0x15, 0x00, 0x25, 0x01, // Logical range
    0x75, 0x01, 0x95, 0x08, 0x81, 0x02, // Eight modifier bits
    0x75, 0x08, 0x95, 0x01, 0x81, 0x01, // Reserved byte
    0x19, 0x00, 0x29, 0x65, 0x15, 0x00, 0x25, 0x65, 0x75, 0x08, 0x95, 0x06, 0x81,
    0x00, // Six keycodes
    0xc0,
];

pub async fn run(driver: Driver<'static, USB>) {
    // pid.codes test VID/PID. Use an assigned pair before distributing hardware.
    let mut config = Config::new(0x1209, 0x0001);
    config.manufacturer = Some("N9IOX");
    config.product = Some("RP Morse Touch LCD 1.28");
    config.device_class = 0xef;
    config.device_sub_class = 0x02;
    config.device_protocol = 0x01;
    config.composite_with_iads = true;
    let mut config_descriptor = [0; 256];
    let mut bos_descriptor = [0; 64];
    let mut msos_descriptor = [0; 64];
    let mut control_buffer = [0; 64];
    let mut serial_state = cdc_acm::State::new();
    let mut keyboard_state = hid::State::new();

    let mut builder = Builder::new(
        driver,
        config,
        &mut config_descriptor,
        &mut bos_descriptor,
        &mut msos_descriptor,
        &mut control_buffer,
    );
    let mut serial = cdc_acm::CdcAcmClass::new(&mut builder, &mut serial_state, PACKET as u16);
    let mut keys = hid::HidWriter::<_, REPORT_BYTES>::new(
        &mut builder,
        &mut keyboard_state,
        hid::Config {
            report_descriptor: KEYBOARD_DESCRIPTOR,
            request_handler: None,
            poll_ms: 5,
            max_packet_size: REPORT_BYTES as u16,
            hid_subclass: hid::HidSubclass::No,
            hid_boot_protocol: hid::HidBootProtocol::None,
        },
    );
    let mut device = builder.build();
    loop {
        select(
            join3(
                device.run(),
                serial_loop(&mut serial),
                keyboard_loop(&mut keys),
            ),
            crate::power::USB.wait_request(),
        )
        .await;
        // run() is not cancellation safe: disable resets its logical state.
        device.disable().await;
        // Embassy RP 0.10's Bus::disable() is a no-op. Explicitly detach and
        // mask IRQs while parked; the host will enumerate afresh after wake.
        // All USB futures have been dropped, so only this task owns these regs.
        let regs = embassy_rp::pac::USB;
        regs.sie_ctrl().modify(|w| w.set_pullup_en(false));
        let interrupts = regs.inte().read();
        regs.inte().write(|w| w.0 = 0);
        for i in 0..15 {
            regs_dpram_disable_endpoint(i);
        }
        embassy_time::Timer::after_millis(20).await;
        crate::power::USB.park().await;
        regs.inte().write_value(interrupts);
        regs.sie_ctrl().modify(|w| w.set_pullup_en(true));
    }
}

fn regs_dpram_disable_endpoint(index: usize) {
    let dpram = embassy_rp::pac::USB_DPRAM;
    dpram.ep_in_control(index).modify(|w| w.set_enable(false));
    dpram.ep_out_control(index).modify(|w| w.set_enable(false));
}

async fn serial_loop<'a>(serial: &mut cdc_acm::CdcAcmClass<'a, Driver<'a, USB>>) {
    loop {
        serial.wait_connection().await;
        let _ = serial_session(serial).await;
        COMMANDS.send(Command::Stop).await;
        let _ = REPLIES.wait().await;
        COMMANDS.send(Command::Hid(false)).await;
        let _ = REPLIES.wait().await;
    }
}

async fn serial_session<'a>(
    serial: &mut cdc_acm::CdcAcmClass<'a, Driver<'a, USB>>,
) -> Result<(), EndpointError> {
    let mut packet = [0; PACKET];
    let mut line = [0; 96];
    let mut len = 0;
    let mut overflow = false;
    loop {
        let count = serial.read_packet(&mut packet).await?;
        crate::power::note_activity();
        for &byte in &packet[..count] {
            match byte {
                b'\r' | b'\n' => {
                    if overflow {
                        send_text(serial, "ERR line too long\r\n").await?;
                    } else if let Ok(s) = core::str::from_utf8(&line[..len]) {
                        let s = s.trim();
                        if s == "help" {
                            send_text(serial, HELP).await?;
                        } else if s == "display" {
                            send_text(serial, screen::diagnostics().as_str()).await?;
                        } else if let Some(args) = s.strip_prefix("display ") {
                            let request = match args {
                                "reset" => Some(Request::Reset),
                                "redraw" => Some(Request::Redraw),
                                "test" | "test dma" => Some(Request::Test(false)),
                                "test blocking" => Some(Request::Test(true)),
                                _ => args
                                    .strip_prefix("speed ")
                                    .and_then(|hz| hz.parse::<u32>().ok())
                                    .filter(|hz| (100_000..=32_000_000).contains(hz))
                                    .map(Request::Speed),
                            };
                            if let Some(request) = request {
                                // A synchronous pixel transfer can delay keyer polling.
                                // Disarm TX and cancel playback before display diagnostics.
                                COMMANDS.send(Command::Stop).await;
                                let _ = REPLIES.wait().await;
                                let response = if screen::REQUESTS.try_send(request).is_ok() {
                                    "OK display request queued\r\n"
                                } else {
                                    "ERR display request queue full\r\n"
                                };
                                send_text(serial, response).await?;
                            } else {
                                send_text(serial, "ERR invalid display command (try help)\r\n")
                                    .await?;
                            }
                        } else if s == "bootloader" {
                            COMMANDS.send(Command::Stop).await;
                            let _ = REPLIES.wait().await;
                            send_text(serial, "OK entering BOOTSEL\r\n").await?;
                            embassy_time::Timer::after_millis(100).await;
                            embassy_rp::rom_data::reset_to_usb_boot(0, 0);
                        } else if !s.is_empty() {
                            if let Some(command) = parse(s) {
                                COMMANDS.send(command).await;
                                let mut reply = REPLIES.wait().await;
                                let _ = reply.push_str("\r\n");
                                send_text(serial, reply.as_str()).await?;
                            } else {
                                send_text(serial, "ERR invalid command (try help)\r\n").await?;
                            }
                        }
                    } else {
                        send_text(serial, "ERR expected ASCII\r\n").await?;
                    }
                    len = 0;
                    overflow = false;
                }
                8 | 127 if !overflow => len = len.saturating_sub(1),
                _ if len < line.len() => {
                    line[len] = byte;
                    len += 1;
                }
                _ => overflow = true,
            }
        }
    }
}

async fn send_text<'a>(
    serial: &mut cdc_acm::CdcAcmClass<'a, Driver<'a, USB>>,
    text: &str,
) -> Result<(), EndpointError> {
    // Short packets flush each reply on Windows without an extra zero-length packet.
    for chunk in text.as_bytes().chunks(PACKET - 1) {
        serial.write_packet(chunk).await?;
    }
    Ok(())
}

async fn keyboard_loop<'a>(keys: &mut hid::HidWriter<'a, Driver<'a, USB>, REPORT_BYTES>) {
    loop {
        keys.ready().await;
        if keys.write(&[0; REPORT_BYTES]).await.is_err() {
            continue;
        }
        loop {
            let key = KEYBOARD.receive().await;
            if Instant::now() >= key.expires {
                continue;
            }
            let Some((modifier, code)) = usage(key.byte) else {
                continue;
            };
            let report = [modifier, 0, code, 0, 0, 0, 0, 0];
            let sent = with_timeout(Duration::from_millis(150), keys.write(&report)).await;
            // Always clear the report after a press, including a timed-out write.
            if !matches!(keys.write(&[0; REPORT_BYTES]).await, Ok(()))
                || !matches!(sent, Ok(Ok(())))
            {
                break;
            }
        }
    }
}
