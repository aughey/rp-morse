use crate::morse::Mode;
use crate::ui::{self, Page};
use core::{convert::Infallible, fmt::Write as _};
use embedded_graphics::{
    mono_font::{MonoFont, MonoTextStyle, ascii::FONT_6X10},
    pixelcolor::{Rgb565, raw::ToBytes},
    prelude::*,
    text::{Alignment, Baseline, Text, TextStyleBuilder},
};
use heapless::String;

pub const WIDTH: usize = 240;
pub const HEIGHT: usize = 24;
pub const PANEL_SIZE: usize = 240;
pub const ROW_COUNT: usize = 10;
pub const LEFT: usize = (PANEL_SIZE - WIDTH) / 2;
pub const TOP: usize = 0;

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
    pub ui: crate::ui::Ui,
    pub memories: crate::memory::Slots,
    pub wpm: u8,
    pub spacing_wpm: u8,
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
            ui: crate::ui::Ui::new(),
            memories: [crate::memory::Message::EMPTY; crate::memory::SLOTS],
            wpm: 20,
            spacing_wpm: 20,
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

    pub fn set_speed(&mut self, wpm: u8) {
        self.spacing_wpm = if self.spacing_wpm == self.wpm {
            wpm
        } else {
            self.spacing_wpm.min(wpm)
        };
        self.wpm = wpm;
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

#[derive(PartialEq, Eq)]
pub struct Line {
    pub text: String<32>,
    pub color: Rgb565,
    pub buttons: [String<9>; 8],
}

impl Line {
    fn new(text: core::fmt::Arguments<'_>, color: Rgb565) -> Self {
        let mut formatted = String::new();
        let _ = formatted.write_fmt(text);
        Self {
            text: formatted,
            color,
            buttons: core::array::from_fn(|_| String::new()),
        }
    }
}

pub fn rows(view: &View) -> [Line; ROW_COUNT] {
    let mut lines = core::array::from_fn(|_| Line::new(format_args!(""), WHITE));
    let title = match view.ui.page {
        Page::Home => "RP MORSE",
        Page::Speed => "SPEED",
        Page::Spacing => "SPACING",
        Page::Operate => "OPERATE",
        Page::Memories => "MEMORIES",
        Page::Settings => "SETTINGS",
        Page::Edit => "EDIT MEMORY",
    };
    lines[3] = Line::new(format_args!("{}", title), GREEN);
    if view.ui.page == Page::Memories {
        lines[3] = Line::new(
            format_args!(
                "M{} TX {} {}",
                view.slot + 1,
                if view.armed { "ON" } else { "OFF" },
                if view.playing { "PLAY" } else { "" }
            ),
            if view.armed { RED } else { GREEN },
        );
    } else if view.ui.page == Page::Edit {
        lines[3] = Line::new(
            format_args!(
                "M{} EDIT {}/48",
                view.ui.editing_slot + 1,
                view.ui.draft.len()
            ),
            GREEN,
        );
    } else if view.ui.page == Page::Home && (view.mark || view.playing || view.physical != 0) {
        lines[3] = Line::new(
            format_args!(
                "{} PADDLE {}{}",
                if view.playing {
                    "PLAY"
                } else if view.mark {
                    "KEY"
                } else {
                    "UP"
                },
                if view.physical & 1 != 0 { "." } else { "" },
                if view.physical & 2 != 0 { "-" } else { "" }
            ),
            AMBER,
        );
    }
    lines[4] = Line::new(
        format_args!(
            "C{} S{} {} M{}",
            view.wpm,
            view.spacing_wpm,
            if view.mode == Mode::A { "A" } else { "B" },
            view.slot + 1
        ),
        WHITE,
    );
    lines[5] = Line::new(
        format_args!(
            "TX {} HID {}",
            if view.armed { "ON" } else { "OFF" },
            if view.hid { "ON" } else { "OFF" }
        ),
        if view.armed { RED } else { MUTED },
    );
    lines[6] = Line::new(
        format_args!(
            "{} {}",
            if view.playing {
                "PLAY"
            } else if view.mark {
                "KEY"
            } else {
                ""
            },
            view.pending
        ),
        AMBER,
    );
    let text = if view.ui.page == Page::Edit {
        view.ui.draft.as_str()
    } else if view.ui.page == Page::Memories {
        view.memories[view.slot].text()
    } else {
        view.decoded.as_str()
    };
    // Three centered, 16-character lines leave the perimeter clear.
    if matches!(view.ui.page, Page::Edit | Page::Memories) {
        for i in 0..3 {
            let start = (i * 16).min(text.len());
            let end = (start + 16).min(text.len());
            lines[4 + i] = Line::new(format_args!("{}", &text[start..end]), WHITE);
        }
        if text.is_empty() {
            lines[4] = Line::new(format_args!("(empty M{})", view.slot + 1), MUTED);
        }
    } else if !view.pending.is_empty() {
        lines[6] = Line::new(format_args!("{}", view.pending), AMBER);
    } else if !text.is_empty() {
        lines[6] = Line::new(
            format_args!("{}", &text[text.len().saturating_sub(16)..]),
            GREEN,
        );
    }
    if !view.ui.notice.is_empty() {
        // Notices replace center content, with enough room for controller errors.
        for i in 0..3 {
            let start = (i * 16).min(view.ui.notice.len());
            let end = (start + 16).min(view.ui.notice.len());
            lines[4 + i] = Line::new(format_args!("{}", &view.ui.notice[start..end]), AMBER);
        }
    }
    let labels = ui::labels(view);
    for (i, line) in lines.iter_mut().enumerate() {
        for (b, &(_, y)) in ui::BUTTONS.iter().enumerate() {
            if y < (row_y(i) + HEIGHT) as i32 && y + ui::BUTTON_H > row_y(i) as i32 {
                line.buttons[b] = labels[b].clone();
            }
        }
    }
    lines
}

pub fn draw_line(band: &mut Band, line: &Line, i: usize) {
    band.pixels.fill(0);
    // Draw the actual touch annulus, including angular and inner boundaries.
    for (n, pixel) in band.pixels.chunks_exact_mut(2).enumerate() {
        let x = (n % WIDTH) as u16;
        let y = (row_y(i) + n / WIDTH) as u16;
        if let Some(sector) = ui::hit(x, y) {
            let border = ui::hit(x.saturating_sub(1), y) != Some(sector)
                || ui::hit(x, y.saturating_sub(1)) != Some(sector);
            pixel
                .copy_from_slice(&if border { MUTED } else { Rgb565::new(2, 12, 8) }.to_be_bytes());
        }
    }
    let font: &MonoFont<'_> = &FONT_6X10;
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
    for (b, label) in line.buttons.iter().enumerate() {
        if label.is_empty() {
            continue;
        }
        let (x, y) = ui::BUTTONS[b];
        let local_y = y - row_y(i) as i32;
        let _ = Text::with_text_style(
            label,
            Point::new(x + ui::BUTTON_W / 2, local_y + 10),
            MonoTextStyle::new(font, if label == "STOP" { RED } else { GREEN }),
            text_style,
        )
        .draw(band);
    }
    // Match the physical circular aperture in both the firmware and simulator.
    for (n, pixel) in band.pixels.chunks_exact_mut(2).enumerate() {
        let x = (LEFT + n % WIDTH) as i32 * 2 - (PANEL_SIZE as i32 - 1);
        let y = (row_y(i) + n / WIDTH) as i32 * 2 - (PANEL_SIZE as i32 - 1);
        if x * x + y * y >= (PANEL_SIZE as i32).pow(2) {
            pixel.fill(0);
        }
    }
}
