use embedded_graphics::{pixelcolor::Rgb565, prelude::*};
use rp_morse::{
    display::{Band, HEIGHT, LEFT, PANEL_SIZE, View, WIDTH, draw_line, row_y, rows},
    memory::{Message, SLOTS},
    morse::{Decoder, Edge, Keyer, Mode, Playback, dit_micros},
};
use wasm_bindgen::prelude::*;

/// Browser adapter. Timing, iambic behavior, decoding, playback and pixels come
/// from the same Rust modules used by the RP2040 firmware.
#[wasm_bindgen]
pub struct Simulator {
    view: View,
    keyer: Keyer,
    decoder: Decoder,
    playback: Option<Playback>,
    memories: [Message; SLOTS],
    now: u64,
    inhibit: bool,
}

#[wasm_bindgen]
impl Simulator {
    #[wasm_bindgen(constructor)]
    pub fn new() -> Self {
        Self {
            view: View::new(),
            keyer: Keyer::new(),
            decoder: Decoder::default(),
            playback: None,
            memories: [Message::EMPTY; SLOTS],
            now: 0,
            inhibit: false,
        }
    }

    /// Advance a deterministic 1 ms clock, independent of animation frame rate.
    pub fn advance(&mut self, milliseconds: u32, paddles: u8) {
        for _ in 0..milliseconds.min(1000) {
            self.now += 1000;
            self.view.virtual_paddle = paddles & 3;
            if paddles == 0 {
                self.inhibit = false;
            }
            if paddles != 0 && self.playback.is_some() {
                self.stop();
            }
            let unit = dit_micros(self.view.wpm);
            if let Some(byte) = self.decoder.tick(self.now) {
                self.emit(byte);
            }
            let edge = if let Some(player) = self.playback.as_mut() {
                let edge = player.tick(self.now, unit);
                if player.done() {
                    self.playback = None;
                }
                edge
            } else if self.inhibit {
                None
            } else {
                self.keyer.tick(self.now, paddles & 3, unit, self.view.mode)
            };
            if let Some(edge) = edge {
                self.view.mark = matches!(edge, Edge::Down(_));
                if self.decoder.edge(self.now, &edge, unit) {
                    self.emit(b' ');
                }
            }
        }
        self.view.playing = self.playback.is_some();
        self.view.pending.clear();
        let _ = self
            .view
            .pending
            .push_str(core::str::from_utf8(self.decoder.pending()).unwrap());
    }

    pub fn configure(&mut self, wpm: u8, mode_a: bool) -> Result<(), JsValue> {
        if !(5..=60).contains(&wpm) {
            return Err(JsValue::from_str("Speed must be 5–60 WPM"));
        }
        if !self.idle() {
            return Err(JsValue::from_str(
                "Release paddles and wait for the character to finish",
            ));
        }
        self.view.wpm = wpm;
        self.view.mode = if mode_a { Mode::A } else { Mode::B };
        Ok(())
    }

    pub fn store(&mut self, slot: usize, text: &str) -> Result<String, JsValue> {
        if slot >= SLOTS {
            return Err(JsValue::from_str("Invalid memory slot"));
        }
        if !self.idle() {
            return Err(JsValue::from_str("Stop keying before editing memories"));
        }
        let message = Message::from_text(text).ok_or_else(|| {
            JsValue::from_str("Use up to 48 Morse characters: letters, digits, . , ? / = + - @")
        })?;
        self.memories[slot] = message;
        self.view.slot = slot;
        Ok(message.text().to_owned())
    }

    pub fn play(&mut self, slot: usize) -> Result<(), JsValue> {
        if slot >= SLOTS || self.memories[slot] == Message::EMPTY {
            return Err(JsValue::from_str("Save a message in this slot first"));
        }
        if !self.idle() {
            return Err(JsValue::from_str(
                "Release paddles and wait for the character to finish",
            ));
        }
        self.view.slot = slot;
        self.playback = Some(Playback::new(self.memories[slot], self.now));
        Ok(())
    }

    pub fn stop(&mut self) {
        self.playback = None;
        self.keyer = Keyer::new();
        self.decoder = Decoder::default();
        self.view.mark = false;
        self.view.playing = false;
        self.view.virtual_paddle = 0;
        self.view.pending.clear();
        self.inhibit = true;
    }

    pub fn clear(&mut self) {
        self.stop();
        self.view.decoded.clear();
    }
    pub fn mark(&self) -> bool {
        self.view.mark
    }
    pub fn decoded(&self) -> String {
        self.view.decoded.as_str().to_owned()
    }
    pub fn pending(&self) -> String {
        self.view.pending.as_str().to_owned()
    }

    pub fn pixels(&self) -> Vec<u8> {
        let mut pixels = vec![0; PANEL_SIZE * PANEL_SIZE * 4];
        for pixel in pixels.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
        let mut band = Band {
            pixels: [0; WIDTH * HEIGHT * 2],
        };
        for (i, line) in rows(&self.view).iter().enumerate() {
            draw_line(&mut band, line, i);
            for (n, raw) in band.pixels.chunks_exact(2).enumerate() {
                let value = u16::from_be_bytes([raw[0], raw[1]]);
                let color = Rgb565::new(
                    ((value >> 11) & 31) as u8,
                    ((value >> 5) & 63) as u8,
                    (value & 31) as u8,
                );
                let offset = ((row_y(i) + n / WIDTH) * PANEL_SIZE + LEFT + n % WIDTH) * 4;
                pixels[offset..offset + 3].copy_from_slice(&[
                    (u16::from(color.r()) * 255 / 31) as u8,
                    (u16::from(color.g()) * 255 / 63) as u8,
                    (u16::from(color.b()) * 255 / 31) as u8,
                ]);
            }
        }
        pixels
    }
}

impl Simulator {
    fn idle(&self) -> bool {
        self.keyer.idle()
            && self.playback.is_none()
            && !self.decoder.in_character()
            && self.view.virtual_paddle == 0
            && !self.view.mark
    }
    fn emit(&mut self, byte: u8) {
        if self.view.decoded.len() == 32 {
            self.view.decoded.remove(0);
        }
        let _ = self.view.decoded.push(char::from(byte));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paddles_decode_and_squeeze_modes_differ() {
        for (mode_a, expected) in [(true, "E"), (false, "A")] {
            let mut sim = Simulator::new();
            sim.configure(20, mode_a).unwrap();
            sim.advance(30, 3);
            sim.advance(600, 0);
            assert_eq!(sim.decoded(), expected);
            assert!(!sim.mark());
        }
    }

    #[test]
    fn memory_playback_decodes_and_stop_releases_key() {
        let mut sim = Simulator::new();
        sim.store(0, "et a").unwrap();
        sim.play(0).unwrap();
        for _ in 0..4 {
            sim.advance(1000, 0);
        }
        assert_eq!(sim.decoded(), "ET A");
        sim.advance(1, 1);
        assert!(sim.mark());
        sim.stop();
        sim.advance(300, 1);
        assert!(!sim.mark());
        sim.advance(1, 0);
        sim.advance(1, 2);
        assert!(sim.mark());
    }
}
