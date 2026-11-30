//! Allocation-free 600 Hz, 48 kHz stereo PCM source shared with host tests.

pub const SAMPLE_RATE: u32 = 48_000;
const PERIOD: usize = 80;
const RAMP_SAMPLES: i32 = 144; // 3 ms attack/release to reduce key clicks.
// Full-scale quarter sine (0 dBFS peak); no floating point on the RP2040.
const QUARTER: [i32; 21] = [
    0, 2571, 5126, 7649, 10126, 12539, 14876, 17121, 19260, 21280, 23170, 24916, 26509, 27938,
    29196, 30273, 31163, 31862, 32364, 32666, 32767,
];

#[derive(Default)]
pub struct Sidetone {
    phase: usize,
    envelope: i32,
}

impl Sidetone {
    /// Each word contains left in bits 31:16, right in bits 15:0.
    /// Channels are identical signed 16-bit PCM, serialized MSB first.
    pub fn fill(&mut self, mark: bool, frames: &mut [u32]) {
        for frame in frames {
            self.envelope = if mark {
                (self.envelope + 1).min(RAMP_SAMPLES)
            } else {
                (self.envelope - 1).max(0)
            };
            let sine = match self.phase {
                0..=20 => QUARTER[self.phase],
                21..=40 => QUARTER[40 - self.phase],
                41..=60 => -QUARTER[self.phase - 40],
                _ => -QUARTER[80 - self.phase],
            };
            let sample = (sine * self.envelope / RAMP_SAMPLES) as i16;
            *frame = u32::from(sample as u16) * 0x10001;
            self.phase = (self.phase + 1) % PERIOD;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_at_start_and_after_release() {
        let mut tone = Sidetone::default();
        let mut frames = [1; 240];
        tone.fill(false, &mut frames);
        assert!(frames.iter().all(|&s| s == 0));
        tone.fill(true, &mut frames);
        assert!(frames.iter().any(|&s| s != 0));
        tone.fill(false, &mut frames);
        assert!(frames[144..].iter().all(|&s| s == 0));
        tone.fill(false, &mut frames);
        assert!(frames.iter().all(|&s| s == 0));
    }

    #[test]
    fn sine_has_600_hz_period_and_identical_signed_channels() {
        let mut tone = Sidetone::default();
        tone.fill(true, &mut [0; 160]);
        let mut frames = [0; 160];
        tone.fill(true, &mut frames);
        assert_eq!(&frames[..80], &frames[80..]);
        let samples = frames.map(|s| {
            assert_eq!(s >> 16, s & 0xffff);
            (s >> 16) as i16 as i32
        });
        assert_eq!(samples[0], 0);
        assert_eq!(samples[20], 32767);
        assert_eq!(samples[40], 0);
        assert_eq!(samples[60], -32767);
        assert_eq!(samples[..80].iter().sum::<i32>(), 0);
        assert_eq!(SAMPLE_RATE / PERIOD as u32, 600);
    }

    #[test]
    fn ramp_is_continuous_when_rekeyed_mid_release() {
        let mut tone = Sidetone::default();
        tone.fill(true, &mut [0; 72]);
        assert_eq!(tone.envelope, 72);
        tone.fill(false, &mut [0; 24]);
        assert_eq!(tone.envelope, 48);
        tone.fill(true, &mut [0; 24]);
        assert_eq!(tone.envelope, 72);
    }
}
