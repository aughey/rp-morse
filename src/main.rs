#![cfg_attr(target_os = "none", no_std)]
#![cfg_attr(target_os = "none", no_main)]

#[cfg(target_os = "none")]
mod controller;
#[cfg(target_os = "none")]
mod screen;
#[cfg(target_os = "none")]
mod touch;
#[cfg(target_os = "none")]
mod usb;

#[cfg(not(target_os = "none"))]
fn main() {
    eprintln!("Build the RP2040 firmware with cargo firmware");
}

#[cfg(target_os = "none")]
use embassy_futures::join::{join, join3};
#[cfg(target_os = "none")]
use embassy_rp::gpio::{Input, Level, Output, Pull};
#[cfg(target_os = "none")]
use embassy_rp::{bind_interrupts, dma, i2c, peripherals, spi, usb as rp_usb};

#[cfg(target_os = "none")]
bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => rp_usb::InterruptHandler<peripherals::USB>;
    DMA_IRQ_0 => dma::InterruptHandler<peripherals::DMA_CH0>;
    I2C1_IRQ => i2c::InterruptHandler<peripherals::I2C1>;
});

#[cfg(target_os = "none")]
#[embassy_executor::main]
async fn main(_spawner: embassy_executor::Spawner) {
    let p = embassy_rp::init(Default::default());
    let key = Output::new(p.PIN_26, Level::Low);
    let dit = Input::new(p.PIN_16, Pull::Up);
    let dah = Input::new(p.PIN_17, Pull::Up);
    let memory_button = Input::new(p.PIN_27, Pull::Up);
    let flash = embassy_rp::flash::Flash::new_blocking(p.FLASH);

    let mut spi_config = spi::Config::default();
    spi_config.frequency = 16_000_000;
    // Touch board: GP12 is LCD MISO and GP13 is reset. We only write to the LCD.
    let _lcd_miso = Input::new(p.PIN_12, Pull::None);
    let spi = spi::Spi::new_txonly(p.SPI1, p.PIN_10, p.PIN_11, p.DMA_CH0, Irqs, spi_config);
    let display = screen::Display::new(
        spi,
        Output::new(p.PIN_8, Level::Low),
        Output::new(p.PIN_9, Level::High),
        Output::new(p.PIN_13, Level::High),
    );
    let _backlight = Output::new(p.PIN_25, Level::High);
    let touch_bus = i2c::I2c::new_async(p.I2C1, p.PIN_7, p.PIN_6, Irqs, i2c::Config::default());
    let touch_reset = Output::new(p.PIN_22, Level::High);

    let watchdog = embassy_rp::watchdog::Watchdog::new(p.WATCHDOG);
    let driver = rp_usb::Driver::new(p.USB, Irqs);
    join3(
        controller::run(dit, dah, memory_button, key, flash, watchdog),
        join(screen::run(display), touch::run(touch_bus, touch_reset)),
        usb::run(driver),
    )
    .await;
}

#[cfg(target_os = "none")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo<'_>) -> ! {
    cortex_m::peripheral::SCB::sys_reset()
}
