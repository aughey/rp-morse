use embedded_graphics::{pixelcolor::Rgb565, prelude::*};
use rp_morse::{
    display::{Band, HEIGHT, LEFT, PANEL_SIZE, View, WIDTH, draw_line, row_y, rows},
    memory::{Message, SLOTS},
    morse::{Decoder, Edge, Keyer, Mode, Playback, dit_micros, spacing_micros},
    protocol::Command,
    ui,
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
            let spacing = if self.playback.is_some() {
                spacing_micros(self.view.wpm, self.view.spacing_wpm)
            } else {
                unit
            };
            let edge = if let Some(player) = self.playback.as_mut() {
                let edge = player.tick_with_spacing(self.now, unit, spacing);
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
                if self
                    .decoder
                    .edge_with_spacing(self.now, &edge, unit, spacing)
                {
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
        self.view.set_speed(wpm);
        self.view.mode = if mode_a { Mode::A } else { Mode::B };
        Ok(())
    }

    pub fn configure_spacing(&mut self, wpm: u8) -> Result<(), JsValue> {
        if !(5..=self.view.wpm).contains(&wpm) {
            return Err(JsValue::from_str(
                "Spacing must be 5 WPM up to character speed",
            ));
        }
        if !self.idle() {
            return Err(JsValue::from_str("Release paddles and wait"));
        }
        self.view.spacing_wpm = wpm;
        Ok(())
    }

    pub fn spacing_speed(&self) -> u8 {
        self.view.spacing_wpm
    }

    pub fn store(&mut self, slot: usize, text: &str) -> Result<String, JsValue> {
        if slot >= SLOTS {
            return Err(JsValue::from_str("Invalid memory slot"));
        }
        if !self.idle() || self.view.armed {
            return Err(JsValue::from_str("Stop keying before editing memories"));
        }
        let message = Message::from_text(text).ok_or_else(|| {
            JsValue::from_str("Use up to 48 Morse characters: letters, digits, . , ? / = + - @")
        })?;
        self.view.memories[slot] = message;
        self.view.slot = slot;
        Ok(message.text().to_owned())
    }

    pub fn play(&mut self, slot: usize) -> Result<(), JsValue> {
        if slot >= SLOTS || self.view.memories[slot] == Message::EMPTY {
            return Err(JsValue::from_str("Save a message in this slot first"));
        }
        if !self.idle() {
            return Err(JsValue::from_str(
                "Release paddles and wait for the character to finish",
            ));
        }
        self.view.slot = slot;
        self.playback = Some(Playback::new(self.view.memories[slot], self.now));
        self.view.playing = true;
        Ok(())
    }

    pub fn stop(&mut self) {
        self.view.armed = false;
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

    /// A single contact on the round display, in native 240 x 240 coordinates.
    pub fn touch(&mut self, x: u16, y: u16) {
        let Some(command) = ui::tap(&mut self.view, x, y) else {
            return;
        };
        let idle = self.idle();
        let result = match command {
            Command::Stop => {
                self.stop();
                ""
            }
            Command::Speed(wpm) if idle => {
                self.view.set_speed(wpm);
                ""
            }
            Command::Spacing(wpm) if idle && wpm <= self.view.wpm => {
                self.view.spacing_wpm = wpm;
                ""
            }
            Command::Mode(mode) if idle => {
                self.view.mode = mode;
                ""
            }
            Command::Tx(false) => {
                self.view.armed = false;
                ""
            }
            Command::Tx(true) if idle && !self.inhibit => {
                self.view.armed = true;
                ""
            }
            Command::Hid(enabled) => {
                self.view.hid = enabled;
                ""
            }
            Command::Clear if idle => {
                self.view.decoded.clear();
                self.decoder = Decoder::default();
                ""
            }
            Command::Play(slot) if idle => {
                if self.view.memories[slot] == Message::EMPTY {
                    "ERR empty memory"
                } else {
                    self.view.slot = slot;
                    self.playback = Some(Playback::new(self.view.memories[slot], self.now));
                    self.view.playing = true;
                    ""
                }
            }
            Command::Store(slot, message) if idle && !self.view.armed => {
                self.view.memories[slot] = message;
                self.view.slot = slot;
                self.view.ui.saved();
                return;
            }
            Command::Store(..) => "Stop; TX off to save",
            _ => "Release paddles; wait",
        };
        self.view.ui.feedback(result);
    }

    pub fn memory(&self, slot: usize) -> String {
        self.view
            .memories
            .get(slot)
            .map_or("", Message::text)
            .to_owned()
    }
    pub fn speed(&self) -> u8 {
        self.view.wpm
    }
    pub fn mode_a(&self) -> bool {
        self.view.mode == Mode::A
    }
    pub fn selected_slot(&self) -> usize {
        self.view.slot
    }
    pub fn notice(&self) -> String {
        self.view.ui.notice.as_str().to_owned()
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

    fn touch_button(sim: &mut Simulator, button: usize) {
        let (x, y) = ui::BUTTONS[button];
        sim.touch((x + ui::BUTTON_W / 2) as u16, (y + ui::BUTTON_H / 2) as u16);
    }
    #[test]
    fn operate_plays_three_independent_memories_with_farnsworth() {
        let mut sim = Simulator::new();
        for (slot, text) in ["EE E", "TT T", "AA A"].iter().enumerate() {
            sim.store(slot, text).unwrap();
        }
        sim.configure_spacing(5).unwrap();
        touch_button(&mut sim, 4);
        touch_button(&mut sim, 1);
        assert_eq!(sim.speed(), 23);
        assert_eq!(sim.spacing_speed(), 5);
        touch_button(&mut sim, 6);
        assert_eq!(sim.speed(), 20);
        for (button, slot, text) in [(2, 0, "EE E"), (3, 1, "TT T"), (5, 2, "AA A")] {
            touch_button(&mut sim, button);
            assert_eq!(sim.selected_slot(), slot);
            for _ in 0..12 {
                sim.advance(1000, 0);
            }
            assert!(sim.decoded().ends_with(text));
            assert!(!sim.view.playing);
            touch_button(&mut sim, 4);
            assert!(!sim.mark());
            sim.advance(1, 0);
        }
    }

    #[test]
    fn touch_create_save_send_stop_and_configure() {
        let mut sim = Simulator::new();
        touch_button(&mut sim, 2); // Memories
        touch_button(&mut sim, 2); // Edit
        touch_button(&mut sim, 1); // ABCDEF
        touch_button(&mut sim, 5); // E
        touch_button(&mut sim, 7); // Save
        assert_eq!(sim.memory(0), "E");
        assert_eq!(sim.view.ui.page, ui::Page::Memories);
        touch_button(&mut sim, 6); // Arm
        assert!(sim.view.armed);
        touch_button(&mut sim, 3); // Send
        sim.advance(1, 0);
        assert!(sim.mark());
        touch_button(&mut sim, 4); // Stop
        assert!(!sim.mark());
        assert!(!sim.view.armed);
        sim.advance(500, 0);
        touch_button(&mut sim, 0); // Home
        touch_button(&mut sim, 1); // Speed
        touch_button(&mut sim, 2); // +5
        assert_eq!(sim.speed(), 25);
        touch_button(&mut sim, 0);
        touch_button(&mut sim, 3); // Setup
        touch_button(&mut sim, 1);
        assert!(sim.mode_a());
        touch_button(&mut sim, 3);
        assert!(sim.view.hid);
    }
    #[test]
    fn touch_cannot_change_timing_or_arm_mid_character() {
        let mut sim = Simulator::new();
        touch_button(&mut sim, 1); // Speed
        sim.advance(1, 1);
        touch_button(&mut sim, 2);
        assert_eq!(sim.speed(), 20);
        assert!(!sim.notice().is_empty());
        touch_button(&mut sim, 0);
        touch_button(&mut sim, 6);
        assert!(!sim.view.armed);
        sim.advance(600, 0);
        touch_button(&mut sim, 6);
        assert!(sim.view.armed);
    }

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
