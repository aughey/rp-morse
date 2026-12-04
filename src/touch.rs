//! CST816S touch controller on the Waveshare touch board.
use crate::controller::TOUCH;
use embassy_rp::{
    gpio::Output,
    i2c::{Async, I2c},
    peripherals::I2C1,
};
use embassy_time::{Duration, Timer, with_timeout};

const ADDRESS: u16 = 0x15;

pub async fn run(mut bus: I2c<'static, I2C1, Async>, mut reset: Output<'static>) {
    loop {
        if crate::power::TOUCH.requested() {
            // No I2C transfer is in flight. Hold reset throughout standby;
            // the normal initialization below restores polling after wake.
            reset.set_low();
            crate::power::TOUCH.park().await;
        }
        reset.set_low();
        Timer::after_millis(10).await;
        reset.set_high();
        Timer::after_millis(100).await;
        // Disable automatic sleep so coordinates can be polled without losing
        // the first press. Async I2C and bounded waits keep key timing responsive.
        if !matches!(
            with_timeout(
                Duration::from_millis(20),
                bus.write_async(ADDRESS, [0xfe, 0x01])
            )
            .await,
            Ok(Ok(()))
        ) {
            Timer::after_millis(1000).await;
            continue;
        }
        let mut configured = true;
        for registers in [[0xfa, 0x41], [0xed, 0x01], [0xee, 0x01]] {
            configured &= matches!(
                with_timeout(
                    Duration::from_millis(20),
                    bus.write_async(ADDRESS, registers)
                )
                .await,
                Ok(Ok(()))
            );
        }
        if !configured {
            continue;
        }
        let mut down = false;
        let mut errors = 0;
        loop {
            if crate::power::TOUCH.requested() {
                break;
            }
            Timer::after_millis(15).await;
            let mut data = [0; 6];
            match with_timeout(
                Duration::from_millis(20),
                bus.write_read_async(ADDRESS, [0x01], &mut data),
            )
            .await
            {
                Ok(Ok(())) => {
                    errors = 0;
                    let touching = data[1] & 0x0f != 0;
                    if touching {
                        crate::power::note_activity();
                    }
                    let x = (u16::from(data[2] & 0x0f) << 8) | u16::from(data[3]);
                    let y = (u16::from(data[4] & 0x0f) << 8) | u16::from(data[5]);
                    // One action per contact. Holding or dragging never repeats
                    // a toggle, sends another message, or crosses into a submenu.
                    if touching && !down && x < 240 && y < 240 {
                        let _ = TOUCH.try_send((x, y));
                    }
                    down = touching;
                }
                _ => {
                    errors += 1;
                    if errors >= 5 {
                        break;
                    }
                }
            }
        }
    }
}
