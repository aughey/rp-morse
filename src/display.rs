use crate::morse::{DAH, DIT, Mode};
use core::{convert::Infallible, fmt::Write as _};
use embedded_graphics::{
    mono_font::{
        MonoFont, MonoTextStyle,
        ascii::{FONT_6X10, FONT_7X13, FONT_10X20},
    },
    pixelcolor::{Rgb565, raw::ToBytes},
    prelude::*,
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};
use heapless::String;

pub const WIDTH: usize = 192;
pub const HEIGHT: usize = 24;
pub const PANEL_SIZE: usize = 240;
pub const ROW_COUNT: usize = 9;
pub const LEFT: usize = (PANEL_SIZE - WIDTH) / 2;
pub const TOP: usize = 12;

pub const fn row_y(index: usize) -> usize {
    TOP + index * HEIGHT
}
const WHITE: Rgb565 = Rgb565::new(31, 63, 31);
const GREEN: Rgb565 = Rgb565::new(8, 61, 19);
const AMBER: Rgb565 = Rgb565::new(31, 47, 7);
const RED: Rgb565 = Rgb565::new(31, 18, 13);
const MUTED: Rgb565 = Rgb565::new(17, 38, 23);

#[derive(Clone, PartialEq, Eq)]
pub struct View {
    pub wpm: u8,
    pub mode: Mode,
    pub physical: u8,
    pub virtual_paddle: u8,
    pub armed: bool,
    pub hid: bool,
    pub mark: bool,
    pub slot: usize,
    pub playing: bool,
    pub pending: String<6>,
    pub decoded: String<32>,
}

impl View {
    pub fn new() -> Self {
        Self {
            wpm: 20,
            mode: Mode::B,
            physical: 0,
            virtual_paddle: 0,
            armed: false,
            hid: false,
            mark: false,
            slot: 0,
            playing: false,
            pending: String::new(),
            decoded: String::new(),
        }
    }
}

pub struct Band {
    pub pixels: [u8; WIDTH * HEIGHT * 2],
}

impl DrawTarget for Band {
    type Color = Rgb565;
    type Error = Infallible;

    fn draw_iter<I>(&mut self, pixels: I) -> Result<(), Infallible>
    where
        I: IntoIterator<Item = Pixel<Rgb565>>,
    {
        for Pixel(Point { x, y }, color) in pixels {
            if (0..WIDTH as i32).contains(&x) && (0..HEIGHT as i32).contains(&y) {
                let offset = (y as usize * WIDTH + x as usize) * 2;
                self.pixels[offset..offset + 2].copy_from_slice(&color.to_be_bytes());
            }
        }
        Ok(())
    }
}

impl OriginDimensions for Band {
    fn size(&self) -> Size {
        Size::new(WIDTH as u32, HEIGHT as u32)
    }
}

pub struct Line {
    pub text: String<32>,
    pub color: Rgb565,
}

impl Line {
    fn new(text: core::fmt::Arguments<'_>, color: Rgb565) -> Self {
        let mut formatted = String::new();
        let _ = formatted.write_fmt(text);
        Self {
            text: formatted,
            color,
        }
    }
}

pub fn rows(view: &View) -> [Line; ROW_COUNT] {
    let physical = contacts(view.physical);
    let simulated = contacts(view.virtual_paddle);
    let split = view.decoded.len().saturating_sub(16);
    let mark = if view.mark { "KEY DOWN" } else { "KEY UP" };
    [
        Line::new(format_args!("RP MORSE"), GREEN),
        Line::new(
            format_args!(
                "{} WPM  IAMBIC {}",
                view.wpm,
                if view.mode == Mode::A { "A" } else { "B" }
            ),
            WHITE,
        ),
        Line::new(
            format_args!(
                "TX {}   HID {}",
                if view.armed { "ARMED" } else { "SAFE" },
                if view.hid { "ON" } else { "OFF" }
            ),
            if view.armed { RED } else { MUTED },
        ),
        Line::new(
            format_args!("PADDLE  {} {}", physical.0, physical.1),
            if view.physical != 0 { GREEN } else { MUTED },
        ),
        Line::new(
            format_args!("VIRTUAL {} {}", simulated.0, simulated.1),
            if view.virtual_paddle != 0 {
                AMBER
            } else {
                MUTED
            },
        ),
        Line::new(
            format_args!(
                "M{} {}  {}",
                view.slot + 1,
                if view.playing { "PLAY" } else { mark },
                view.pending
            ),
            if view.mark || view.playing {
                AMBER
            } else {
                MUTED
            },
        ),
        Line::new(format_args!("{}", &view.decoded[..split]), WHITE),
        Line::new(format_args!("{}", &view.decoded[split..]), GREEN),
        Line::new(format_args!("RP2040 TOUCH 1.28"), MUTED),
    ]
}

fn contacts(mask: u8) -> (&'static str, &'static str) {
    (
        if mask & DIT != 0 { "DIT" } else { "---" },
        if mask & DAH != 0 { "DAH" } else { "---" },
    )
}

pub fn draw_line(band: &mut Band, line: &Line, i: usize) {
    band.pixels.fill(0);
    let font: &MonoFont<'_> = match i {
        0 | 8 => &FONT_6X10,
        1 | 6 | 7 => &FONT_10X20,
        _ => &FONT_7X13,
    };
    let style = MonoTextStyle::new(font, line.color);
    let glyph_y = (HEIGHT as i32 - font.character_size.height as i32) / 2;
    let text_style = TextStyleBuilder::new()
        .alignment(Alignment::Center)
        .baseline(Baseline::Top)
        .build();
    let _ = Text::with_text_style(
        line.text.as_str(),
        Point::new(WIDTH as i32 / 2, glyph_y),
        style,
        text_style,
    )
    .draw(band);
    // Match the physical circular aperture in both the firmware and simulator.
    for (n, pixel) in band.pixels.chunks_exact_mut(2).enumerate() {
        let x = (LEFT + n % WIDTH) as i32 * 2 - (PANEL_SIZE as i32 - 1);
        let y = (row_y(i) + n / WIDTH) as i32 * 2 - (PANEL_SIZE as i32 - 1);
        if x * x + y * y >= (PANEL_SIZE as i32).pow(2) {
            pixel.fill(0);
        }
    }
}
