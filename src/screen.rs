use crate::controller::SCREEN;
use core::{cell::Cell, fmt::Write as _};
use embassy_futures::select::{Either3, select3};
use embassy_rp::{
    gpio::Output,
    peripherals::SPI1,
    spi::{Async, Error, Spi},
};
use embassy_sync::{
    blocking_mutex::{Mutex, raw::CriticalSectionRawMutex},
    channel::Channel,
};
use embassy_time::{Duration, Instant, Timer, with_timeout};
use heapless::String;
use rp_morse::display::{Band, HEIGHT, LEFT, Line, ROW_COUNT, WIDTH, draw_line, row_y, rows};

#[derive(Clone, Copy)]
pub enum Request {
    Reset,
    Redraw,
    Test(bool),
    Speed(u32),
}

pub static REQUESTS: Channel<CriticalSectionRawMutex, Request, 2> = Channel::new();

#[derive(Clone, Copy)]
struct Diagnostics {
    stage: &'static str,
    resets: u32,
    writes: u32,
    bytes: u32,
    rows: u32,
    timeouts: u32,
    hz: u32,
    blocking: bool,
    register: u8,
}

static DIAGNOSTICS: Mutex<CriticalSectionRawMutex, Cell<Diagnostics>> =
    Mutex::new(Cell::new(Diagnostics {
        stage: "waiting for view",
        resets: 0,
        writes: 0,
        bytes: 0,
        rows: 0,
        timeouts: 0,
        hz: 16_000_000,
        blocking: false,
        register: 0,
    }));

fn update(f: impl FnOnce(&mut Diagnostics)) {
    DIAGNOSTICS.lock(|cell| {
        let mut diagnostics = cell.get();
        f(&mut diagnostics);
        cell.set(diagnostics);
    });
}

pub fn diagnostics() -> String<512> {
    let d = DIAGNOSTICS.lock(|cell| cell.get());
    let mut text = String::new();
    let _ = write!(
        text,
        "DISPLAY RP2040-Touch-LCD-1.28 uptime={}ms stage={} resets={} rows={} writes={} bytes={} dma_timeouts={} mode={} requested_hz={} last_cmd={:02X}\r\nGC9A01A round 240x240 SPI1 SCK=10 MOSI=11 DC=8 CS=9 RST=13 BL=25; MISO=12 (unused)\r\n",
        Instant::now().as_millis(),
        d.stage,
        d.resets,
        d.rows,
        d.writes,
        d.bytes,
        d.timeouts,
        if d.blocking { "blocking" } else { "DMA" },
        d.hz,
        d.register
    );
    text
}

pub struct Display {
    spi: Spi<'static, SPI1, Async>,
    dc: Output<'static>,
    cs: Output<'static>,
    reset: Output<'static>,
}

impl Display {
    async fn standby(&mut self, backlight: &mut Output<'static>) {
        backlight.set_low();
        // Only called between completed transfers. Reset on a command failure;
        // wake always runs full initialization and redraws every row.
        let off = self.command(0x28, &[]);
        let sleep = self.command(0x10, &[]);
        Timer::after_millis(120).await;
        self.cs.set_high();
        if off.is_err() || sleep.is_err() {
            self.reset.set_low();
        }
        update(|d| d.stage = "standby");
        crate::power::DISPLAY.park().await;
    }

    pub fn new(
        spi: Spi<'static, SPI1, Async>,
        dc: Output<'static>,
        cs: Output<'static>,
        reset: Output<'static>,
    ) -> Self {
        Self { spi, dc, cs, reset }
    }

    async fn init(&mut self) -> Result<(), Error> {
        update(|d| {
            d.stage = "reset";
            d.resets += 1;
        });
        self.cs.set_high();
        self.reset.set_high();
        Timer::after_millis(100).await;
        self.reset.set_low();
        Timer::after_millis(100).await;
        self.reset.set_high();
        self.cs.set_low();
        Timer::after_millis(100).await;
        update(|d| d.stage = "register init");
        for &(register, data) in INIT {
            self.command(register, data)?;
        }
        self.command(0x11, &[])?; // Sleep out
        Timer::after_millis(120).await;
        self.command(0x29, &[])?; // Display on
        Timer::after_millis(120).await;
        update(|d| d.stage = "clearing display");
        self.window(0, 0, 240, 240)?;
        let clear = [0; 240 * 8 * 2];
        self.cs.set_low();
        self.dc.set_high();
        for _ in 0..30 {
            self.write(&clear).await?;
        }
        update(|d| d.stage = "initialized");
        Ok(())
    }

    async fn write(&mut self, bytes: &[u8]) -> Result<(), Error> {
        let blocking = DIAGNOSTICS.lock(|cell| cell.get().blocking);
        if blocking {
            self.spi.blocking_write(bytes)?;
        } else if let Ok(result) =
            with_timeout(Duration::from_millis(100), self.spi.write(bytes)).await
        {
            result?;
        } else {
            // Dropping the DMA future aborts the transfer. Retry synchronously so
            // a missed DMA interrupt doesn't leave the display task stuck.
            update(|d| {
                d.timeouts += 1;
                d.blocking = true;
            });
            self.spi.blocking_write(bytes)?;
        }
        self.spi.flush()?;
        update(|d| {
            d.writes += 1;
            d.bytes += bytes.len() as u32;
        });
        if DIAGNOSTICS.lock(|cell| cell.get().blocking) {
            // Let the controller feed its watchdog between synchronous chunks,
            // including a full-screen clear at a slow diagnostic clock.
            Timer::after_micros(1).await;
        }
        Ok(())
    }

    fn command(&mut self, register: u8, data: &[u8]) -> Result<(), Error> {
        update(|d| d.register = register);
        self.dc.set_low();
        self.cs.set_low();
        // Register data can reside in mapped flash. Keep DMA limited to pixel
        // buffers, since the controller can temporarily take flash offline.
        self.spi.blocking_write(&[register])?;
        self.spi.flush()?;
        if !data.is_empty() {
            self.dc.set_high();
            self.spi.blocking_write(data)?;
            self.spi.flush()?;
        }
        // Dedicated SPI bus: keep CS selected between commands and pixel chunks,
        // matching Waveshare's reference driver for this board.
        Ok(())
    }

    fn window(&mut self, x: u16, y: u16, w: u16, h: u16) -> Result<(), Error> {
        let bounds = |start: u16, len: u16| {
            let [a, b] = start.to_be_bytes();
            let [c, d] = (start + len - 1).to_be_bytes();
            [a, b, c, d]
        };
        self.command(0x2a, &bounds(x, w))?;
        self.command(0x2b, &bounds(y, h))?;
        self.command(0x2c, &[])
    }

    async fn line(&mut self, y: u16, band: &Band) -> Result<(), Error> {
        update(|d| d.stage = "drawing row");
        self.window(LEFT as u16, y, WIDTH as u16, HEIGHT as u16)?;
        self.cs.set_low();
        self.dc.set_high();
        let result = self.write(&band.pixels).await;
        if result.is_ok() {
            update(|d| d.rows += 1);
        }
        result
    }

    async fn test_pattern(&mut self) -> Result<(), Error> {
        update(|d| d.stage = "color test");
        let mut pixels = [0; 240 * 8 * 2];
        for (stripe, color) in [0xf800u16, 0x07e0, 0x001f].into_iter().enumerate() {
            for pixel in pixels.chunks_exact_mut(2) {
                pixel.copy_from_slice(&color.to_be_bytes());
            }
            self.window(0, stripe as u16 * 80, 240, 80)?;
            self.cs.set_low();
            self.dc.set_high();
            for _ in 0..10 {
                self.write(&pixels).await?;
                Timer::after_millis(1).await;
            }
        }
        update(|d| d.stage = "color test complete");
        Ok(())
    }
}

pub async fn run(mut display: Display, mut backlight: Output<'static>) {
    let mut band = Band {
        pixels: [0; WIDTH * HEIGHT * 2],
    };
    let mut view = SCREEN.wait().await;
    loop {
        if crate::power::DISPLAY.requested() {
            display.standby(&mut backlight).await;
        }
        if display.init().await.is_err() {
            Timer::after_millis(500).await;
            continue;
        }
        backlight.set_high();
        let mut previous: Option<[Line; ROW_COUNT]> = None;
        let mut showing_test = false;
        loop {
            if crate::power::DISPLAY.requested() {
                display.standby(&mut backlight).await;
                break;
            }
            if !showing_test {
                let lines = rows(&view);
                let mut failed = false;
                for (i, line) in lines.iter().enumerate() {
                    if previous.as_ref().is_some_and(|p| p[i] == *line) {
                        continue;
                    }
                    draw_line(&mut band, line, i);
                    if display.line(row_y(i) as u16, &band).await.is_err() {
                        failed = true;
                        break;
                    }
                }
                if failed {
                    break;
                }
                previous = Some(lines);
                update(|d| d.stage = "waiting for update");
            }
            match select3(
                SCREEN.wait(),
                REQUESTS.receive(),
                crate::power::DISPLAY.wait_request(),
            )
            .await
            {
                Either3::First(next) => view = next,
                Either3::Third(()) => {
                    display.standby(&mut backlight).await;
                    break;
                }
                Either3::Second(request) => match request {
                    Request::Reset => break,
                    Request::Redraw => {
                        showing_test = false;
                        previous = None;
                    }
                    Request::Speed(hz) => {
                        display.spi.set_frequency(hz);
                        update(|d| d.hz = hz);
                        showing_test = false;
                        previous = None;
                    }
                    Request::Test(blocking) => {
                        update(|d| d.blocking = blocking);
                        if display.test_pattern().await.is_err() {
                            break;
                        }
                        showing_test = true;
                    }
                },
            }
        }
    }
}

// Waveshare touch-board demo, c/lib/LCD/LCD_1in28.c.
// https://github.com/waveshareteam/RP2040-Touch-LCD-1.28
const INIT: &[(u8, &[u8])] = &[
    (0xef, &[]),
    (0xeb, &[0x14]),
    (0xfe, &[]),
    (0xef, &[]),
    (0xeb, &[0x14]),
    (0x84, &[0x40]),
    (0x85, &[0xff]),
    (0x86, &[0xff]),
    (0x87, &[0xff]),
    (0x88, &[0x0a]),
    (0x89, &[0x21]),
    (0x8a, &[0x00]),
    (0x8b, &[0x80]),
    (0x8c, &[0x01]),
    (0x8d, &[0x01]),
    (0x8e, &[0xff]),
    (0x8f, &[0xff]),
    (0xb6, &[0x00, 0x20]),
    (0x36, &[0x08]),
    (0x3a, &[0x05]),
    (0x90, &[0x08, 0x08, 0x08, 0x08]),
    (0xbd, &[0x06]),
    (0xbc, &[0x00]),
    (0xff, &[0x60, 0x01, 0x04]),
    (0xc3, &[0x13]),
    (0xc4, &[0x13]),
    (0xc9, &[0x22]),
    (0xbe, &[0x11]),
    (0xe1, &[0x10, 0x0e]),
    (0xdf, &[0x21, 0x0c, 0x02]),
    (0xf0, &[0x45, 0x09, 0x08, 0x08, 0x26, 0x2a]),
    (0xf1, &[0x43, 0x70, 0x72, 0x36, 0x37, 0x6f]),
    (0xf2, &[0x45, 0x09, 0x08, 0x08, 0x26, 0x2a]),
    (0xf3, &[0x43, 0x70, 0x72, 0x36, 0x37, 0x6f]),
    (0xed, &[0x1b, 0x0b]),
    (0xae, &[0x77]),
    (0xcd, &[0x63]),
    (
        0x70,
        &[0x07, 0x07, 0x04, 0x0e, 0x0f, 0x09, 0x07, 0x08, 0x03],
    ),
    (0xe8, &[0x34]),
    (
        0x62,
        &[
            0x18, 0x0d, 0x71, 0xed, 0x70, 0x70, 0x18, 0x0f, 0x71, 0xef, 0x70, 0x70,
        ],
    ),
    (
        0x63,
        &[
            0x18, 0x11, 0x71, 0xf1, 0x70, 0x70, 0x18, 0x13, 0x71, 0xf3, 0x70, 0x70,
        ],
    ),
    (0x64, &[0x28, 0x29, 0xf1, 0x01, 0xf1, 0x00, 0x07]),
    (
        0x66,
        &[0x3c, 0x00, 0xcd, 0x67, 0x45, 0x45, 0x10, 0x00, 0x00, 0x00],
    ),
    (
        0x67,
        &[0x00, 0x3c, 0x00, 0x00, 0x00, 0x01, 0x54, 0x10, 0x32, 0x98],
    ),
    (0x74, &[0x10, 0x85, 0x80, 0x00, 0x00, 0x4e, 0x00]),
    (0x98, &[0x3e, 0x07]),
    (0x35, &[]), // Tearing effect on, matching the original driver
    (0x21, &[]), // Inversion on
];
