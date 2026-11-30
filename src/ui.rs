//! Shared perimeter menus and hit testing for the device and browser.
use crate::{display::View, memory::Message, morse::Mode, protocol::Command};
use heapless::String;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Home,
    Speed,
    Spacing,
    Operate,
    Memories,
    Settings,
    Edit,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Ui {
    pub page: Page,
    pub draft: String<48>,
    pub notice: String<64>,
    pub group: Option<usize>,
    pub bank: usize,
    pub editing_slot: usize,
}

impl Ui {
    pub fn new() -> Self {
        Self {
            page: Page::Home,
            draft: String::new(),
            notice: String::new(),
            group: None,
            bank: 0,
            editing_slot: 0,
        }
    }
    pub fn feedback(&mut self, text: &str) {
        self.notice.clear();
        let _ = self.notice.push_str(text);
    }
    pub fn saved(&mut self) {
        self.page = Page::Memories;
        self.feedback("Memory saved");
    }
}

// Label positions, clockwise from twelve o'clock. Touch targets are radial slices.
pub const BUTTONS: [(i32, i32); 8] = [
    (91, 8),
    (154, 39),
    (178, 101),
    (154, 163),
    (91, 200),
    (32, 163),
    (4, 101),
    (32, 39),
];
pub const BUTTON_W: i32 = 54;
pub const BUTTON_H: i32 = 30;
const CHARACTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789 .,?/=+-@";

pub fn hit(x: u16, y: u16) -> Option<usize> {
    if x >= 240 || y >= 240 {
        return None;
    }
    let (x, y) = (i32::from(x), i32::from(y));
    if (2 * x - 239).pow(2) + (2 * y - 239).pow(2) >= 240 * 240 {
        return None;
    }
    let (dx, dy) = (2 * x - 239, 2 * y - 239);
    if dx * dx + dy * dy < 136 * 136 {
        return None;
    }
    let (ax, ay) = (dx.abs(), dy.abs());
    Some(if ax * 1000 < ay * 414 {
        if dy < 0 { 0 } else { 4 }
    } else if ay * 1000 < ax * 414 {
        if dx > 0 { 2 } else { 6 }
    } else {
        match (dx > 0, dy > 0) {
            (true, false) => 1,
            (true, true) => 3,
            (false, true) => 5,
            (false, false) => 7,
        }
    })
}

pub fn labels(view: &View) -> [String<9>; 8] {
    let mut result = core::array::from_fn(|_| String::new());
    let text = match view.ui.page {
        Page::Home => [
            "STOP", "SPEED", "MEMORY", "SETUP", "OPERATE", "PLAY", "TX", "HID",
        ],
        Page::Speed => ["HOME", "+1", "+5", "SPACING", "STOP", "20 WPM", "-5", "-1"],
        Page::Spacing => ["SPEED", "+1", "+5", "MATCH", "STOP", "10 WPM", "-5", "-1"],
        Page::Operate => ["HOME", "+3", "M1", "M2", "STOP", "M3", "-3", "TX"],
        Page::Memories => [
            "HOME", "NEXT", "EDIT", "PLAY", "STOP", "PREV", "TX", "SETUP",
        ],
        Page::Settings => [
            "HOME", "MODE A", "MODE B", "HID", "STOP", "CLEAR", "TX OFF", "TX ON",
        ],
        Page::Edit => {
            if view.ui.group.is_some() {
                ["BACK", "", "", "", "", "", "", "SAVE"]
            } else {
                ["CANCEL", "", "", "", "", "MORE", "DELETE", "SAVE"]
            }
        }
    };
    for (s, t) in result.iter_mut().zip(text) {
        let _ = s.push_str(t);
    }
    if view.ui.page == Page::Edit {
        if let Some(group) = view.ui.group {
            for i in 0..6 {
                if let Some(&ch) = CHARACTERS.get(group * 6 + i) {
                    let _ = result[i + 1].push_str(if ch == b' ' {
                        "SPACE"
                    } else {
                        core::str::from_utf8(core::slice::from_ref(&ch)).unwrap()
                    });
                }
            }
        } else {
            for i in 0..4 {
                let start = view.ui.bank * 24 + i * 6;
                if start < CHARACTERS.len() {
                    let _ = result[i + 1].push_str(
                        core::str::from_utf8(&CHARACTERS[start..(start + 6).min(CHARACTERS.len())])
                            .unwrap(),
                    );
                }
            }
        }
    }
    result
}

/// Navigation is local; state-changing commands use the controller's normal guards.
pub fn tap(view: &mut View, x: u16, y: u16) -> Option<Command> {
    let b = hit(x, y)?;
    view.ui.notice.clear();
    let command = match view.ui.page {
        Page::Home => match b {
            0 => Some(Command::Stop),
            1 => {
                view.ui.page = Page::Speed;
                None
            }
            2 => {
                view.ui.page = Page::Memories;
                None
            }
            3 => {
                view.ui.page = Page::Settings;
                None
            }
            4 => {
                view.ui.page = Page::Operate;
                None
            }
            5 => Some(Command::Play(view.slot)),
            6 => Some(Command::Tx(!view.armed)),
            _ => Some(Command::Hid(!view.hid)),
        },
        Page::Speed => match b {
            0 => {
                view.ui.page = Page::Home;
                None
            }
            4 => Some(Command::Stop),
            3 => {
                view.ui.page = Page::Spacing;
                None
            }
            _ => Some(Command::Speed(match b {
                1 => view.wpm.saturating_add(1).min(60),
                2 => view.wpm.saturating_add(5).min(60),
                3 => 25,
                5 => 20,
                6 => view.wpm.saturating_sub(5).max(5),
                _ => view.wpm.saturating_sub(1).max(5),
            })),
        },
        Page::Spacing => match b {
            0 => {
                view.ui.page = Page::Speed;
                None
            }
            4 => Some(Command::Stop),
            _ => Some(Command::Spacing(match b {
                1 => view.spacing_wpm.saturating_add(1).min(view.wpm),
                2 => view.spacing_wpm.saturating_add(5).min(view.wpm),
                3 => view.wpm,
                5 => 10.min(view.wpm),
                6 => view.spacing_wpm.saturating_sub(5).max(5),
                _ => view.spacing_wpm.saturating_sub(1).max(5),
            })),
        },
        Page::Operate => match b {
            0 => {
                view.ui.page = Page::Home;
                None
            }
            1 => Some(Command::Speed(view.wpm.saturating_add(3).min(60))),
            2 => Some(Command::Play(0)),
            3 => Some(Command::Play(1)),
            4 => Some(Command::Stop),
            5 => Some(Command::Play(2)),
            6 => Some(Command::Speed(view.wpm.saturating_sub(3).max(5))),
            _ => Some(Command::Tx(!view.armed)),
        },
        Page::Memories => match b {
            0 => {
                view.ui.page = Page::Home;
                None
            }
            1 | 5 => {
                view.slot = (view.slot + if b == 1 { 1 } else { 3 }) % 4;
                None
            }
            2 => {
                if view.armed
                    || view.playing
                    || view.mark
                    || view.physical != 0
                    || view.virtual_paddle != 0
                {
                    view.ui.feedback("Stop; TX off to edit");
                } else {
                    view.ui.draft.clear();
                    let _ = view.ui.draft.push_str(view.memories[view.slot].text());
                    view.ui.page = Page::Edit;
                    view.ui.editing_slot = view.slot;
                    view.ui.group = None;
                    view.ui.bank = 0;
                }
                None
            }
            3 => Some(Command::Play(view.slot)),
            4 => Some(Command::Stop),
            6 => Some(Command::Tx(!view.armed)),
            _ => {
                view.ui.page = Page::Settings;
                None
            }
        },
        Page::Settings => match b {
            0 => {
                view.ui.page = Page::Home;
                None
            }
            1 => Some(Command::Mode(Mode::A)),
            2 => Some(Command::Mode(Mode::B)),
            3 => Some(Command::Hid(!view.hid)),
            4 => Some(Command::Stop),
            5 => Some(Command::Clear),
            6 => Some(Command::Tx(false)),
            _ => Some(Command::Tx(true)),
        },
        Page::Edit => {
            if b == 7 {
                return Some(Command::Store(
                    view.ui.editing_slot,
                    Message::from_text(&view.ui.draft).unwrap(),
                ));
            }
            if let Some(group) = view.ui.group {
                if b == 0 {
                    view.ui.group = None;
                } else if let Some(&ch) = CHARACTERS.get(group * 6 + b - 1) {
                    if view.ui.draft.push(char::from(ch)).is_err() {
                        view.ui.feedback("Memory full (48)");
                    }
                    view.ui.group = None;
                }
            } else {
                match b {
                    0 => view.ui.page = Page::Memories,
                    1..=4 => {
                        let group = view.ui.bank * 4 + b - 1;
                        if group * 6 < CHARACTERS.len() {
                            view.ui.group = Some(group);
                        }
                    }
                    5 => view.ui.bank = 1 - view.ui.bank,
                    6 => {
                        view.ui.draft.pop();
                    }
                    _ => {}
                }
            }
            None
        }
    };
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    fn press(view: &mut View, button: usize) -> Option<Command> {
        let (x, y) = BUTTONS[button];
        tap(view, (x + BUTTON_W / 2) as u16, (y + BUTTON_H / 2) as u16)
    }
    fn enter_editor(view: &mut View) {
        press(view, 2);
        press(view, 2);
    }
    fn type_char(view: &mut View, ch: u8) {
        let index = CHARACTERS.iter().position(|&c| c == ch).unwrap();
        if view.ui.bank != index / 24 {
            press(view, 5);
        }
        press(view, index / 6 % 4 + 1);
        press(view, index % 6 + 1);
    }
    #[test]
    fn radial_slices_cover_outer_ring_and_leave_center_clear() {
        assert_eq!(hit(120, 120), None);
        assert_eq!(hit(0, 0), None);
        assert_eq!(hit(240, 120), None);
        // Across the entire ring, every in-aperture point has an action.
        for y in 0..240u16 {
            for x in 0..240u16 {
                let r2 = (2 * i32::from(x) - 239).pow(2) + (2 * i32::from(y) - 239).pow(2);
                assert_eq!(hit(x, y).is_some(), (136 * 136..240 * 240).contains(&r2));
            }
        }
        for (i, &(x, y)) in BUTTONS.iter().enumerate() {
            assert_eq!(hit((x + 27) as u16, (y + 15) as u16), Some(i));
        }
        // Outside the old label rectangles, both edges of the north slice work.
        assert_eq!(hit(88, 20), Some(0));
        assert_eq!(hit(150, 20), Some(0));
        assert_eq!(hit(120, 45), Some(0));
    }
    #[test]
    fn operate_exposes_three_memories_and_three_wpm_steps() {
        let mut view = View::new();
        press(&mut view, 4);
        assert_eq!(view.ui.page, Page::Operate);
        for (button, slot) in [(2, 0), (3, 1), (5, 2)] {
            assert_eq!(press(&mut view, button), Some(Command::Play(slot)));
        }
        assert_eq!(press(&mut view, 1), Some(Command::Speed(23)));
        assert_eq!(press(&mut view, 6), Some(Command::Speed(17)));
        view.wpm = 59;
        assert_eq!(press(&mut view, 1), Some(Command::Speed(60)));
        view.wpm = 6;
        assert_eq!(press(&mut view, 6), Some(Command::Speed(5)));
        assert_eq!(press(&mut view, 4), Some(Command::Stop));
    }
    #[test]
    fn editor_can_enter_every_supported_character_and_cancel_without_saving() {
        let mut view = View::new();
        enter_editor(&mut view);
        for &ch in CHARACTERS {
            type_char(&mut view, ch);
        }
        assert_eq!(view.ui.draft.as_bytes(), CHARACTERS);
        assert_eq!(
            press(&mut view, 7),
            Some(Command::Store(
                0,
                Message::from_text(core::str::from_utf8(CHARACTERS).unwrap()).unwrap()
            ))
        );
        press(&mut view, 0);
        assert_eq!(view.memories[0], Message::EMPTY);
        assert_eq!(view.ui.page, Page::Memories);
    }
    #[test]
    fn edit_limit_delete_erase_and_original_slot_are_preserved() {
        let mut view = View::new();
        view.slot = 2;
        enter_editor(&mut view);
        for _ in 0..49 {
            type_char(&mut view, b'E');
        }
        assert_eq!(view.ui.draft.len(), 48);
        assert!(!view.ui.notice.is_empty());
        view.slot = 3; // An external button changes selection during editing.
        assert!(matches!(press(&mut view, 7), Some(Command::Store(2, _))));
        for _ in 0..48 {
            press(&mut view, 6);
        }
        assert_eq!(press(&mut view, 7), Some(Command::Store(2, Message::EMPTY)));
    }
    #[test]
    fn editor_refuses_armed_or_playing_and_speed_clamps_to_limits() {
        let mut view = View::new();
        view.armed = true;
        enter_editor(&mut view);
        assert_eq!(view.ui.page, Page::Memories);
        view.armed = false;
        view.playing = true;
        press(&mut view, 2);
        assert_eq!(view.ui.page, Page::Memories);
        press(&mut view, 0);
        press(&mut view, 1);
        view.wpm = 60;
        assert_eq!(press(&mut view, 2), Some(Command::Speed(60)));
        view.wpm = 5;
        assert_eq!(press(&mut view, 6), Some(Command::Speed(5)));
    }
}
