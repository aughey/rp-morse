//! PIO0 SM0 + DMA_CH1 I²S controller for the Pimoroni Pico Audio Pack.

use core::{cell::Cell, mem};
use embassy_rp::{
    Peri, dma,
    gpio::Level,
    peripherals::{DMA_CH1, PIN_18, PIN_27, PIN_28, PIO0},
    pio::{Config, Direction, FifoJoin, Pio, ShiftConfig, ShiftDirection},
    pio_programs::clock_divider::calculate_pio_clock_divider,
};
use embassy_sync::blocking_mutex::{Mutex, raw::CriticalSectionRawMutex};
use rp_morse::sidetone::{SAMPLE_RATE, Sidetone};

static MARK: Mutex<CriticalSectionRawMutex, Cell<bool>> = Mutex::new(Cell::new(false));

pub fn set_mark(mark: bool) {
    MARK.lock(|state| state.set(mark));
}

#[embassy_executor::task]
pub async fn run(
    pio: Peri<'static, PIO0>,
    dma: Peri<'static, DMA_CH1>,
    data: Peri<'static, PIN_18>,
    bck: Peri<'static, PIN_27>,
    lrck: Peri<'static, PIN_28>,
) {
    let Pio {
        mut common,
        mut sm0,
        ..
    } = Pio::new(pio, crate::AudioIrqs);
    let data = common.make_pio_pin(data);
    let bck = common.make_pio_pin(bck);
    let lrck = common.make_pio_pin(lrck);
    // Side bit 0 = BCK, bit 1 = LRCK; clock pins must be consecutive.
    // Two instructions per bit, 16 bits/channel, 64 cycles/stereo frame.
    // LRCK changes during the preceding channel's LSB, one bit before MSB:
    // this is standard I²S rather than left-justified PCM.
    let program = pio::pio_asm!(
        ".side_set 2",
        ".wrap_target",
        "    set x, 14          side 0b01",
        "left:",
        "    out pins, 1       side 0b00",
        "    jmp x-- left      side 0b01",
        "    out pins, 1       side 0b10",
        "    set x, 14         side 0b11",
        "right:",
        "    out pins, 1       side 0b10",
        "    jmp x-- right     side 0b11",
        "    out pins, 1       side 0b00",
        ".wrap",
    );
    let loaded = common.load_program(&program.program);
    let mut config = Config::default();
    config.use_program(&loaded, &[&bck, &lrck]);
    config.set_out_pins(&[&data]);
    config.clock_divider = calculate_pio_clock_divider(SAMPLE_RATE * 64);
    config.shift_out = ShiftConfig {
        threshold: 32,
        direction: ShiftDirection::Left,
        auto_fill: true,
    };
    config.fifo_join = FifoJoin::TxOnly; // Eight stereo frames of FIFO reserve.
    sm0.set_config(&config);
    sm0.set_pins(Level::Low, &[&data, &bck, &lrck]);
    sm0.set_pin_dirs(Direction::Out, &[&data, &bck, &lrck]);
    let mut dma = dma::Channel::new(dma, crate::Irqs);
    let mut tone = Sidetone::default();
    // Two 2 ms buffers live in the task's static storage, not on the heap.
    let mut front = [0u32; 96];
    let mut back = [0u32; 96];
    // Prime the FIFO before enabling the clock. Initial frames are silence.
    for _ in 0..8 {
        sm0.tx().push(0);
    }
    sm0.set_enable(true);
    loop {
        // dma_push starts immediately, so synthesis overlaps transmission.
        let transfer = sm0.tx().dma_push(&mut dma, &front, false);
        tone.fill(MARK.lock(Cell::get), &mut back);
        transfer.await;
        mem::swap(&mut front, &mut back);
        if crate::power::AUDIO.requested() {
            // The DMA transfer is complete; no refill can race clock shutdown.
            sm0.set_enable(false);
            sm0.set_pins(Level::Low, &[&data, &bck, &lrck]);
            crate::power::AUDIO.park().await;
            tone = Sidetone::default();
            front.fill(0);
            back.fill(0);
            sm0.set_enable(true);
        }
        // No delay here: queue the next DMA before the FIFO reserve drains.
        // Silence is streamed between marks so the DAC keeps its clock lock.
    }
}
