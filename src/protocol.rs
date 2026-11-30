use crate::{
    memory::{Message, SLOTS},
    morse::{BOTH, DAH, DIT, Mode},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Status,
    Speed(u8),
    Spacing(u8),
    Mode(Mode),
    Virtual(u8, u16),
    Tx(bool),
    Hid(bool),
    Memory(usize),
    Store(usize, Message),
    Play(usize),
    Stop,
    Clear,
}

pub fn parse(line: &str) -> Option<Command> {
    let (verb, args) = split_head(line);
    Some(match verb {
        "status" if args.is_empty() => Command::Status,
        "speed" => Command::Speed(args.parse().ok().filter(|wpm| (5..=60).contains(wpm))?),
        "spacing" => Command::Spacing(args.parse().ok().filter(|wpm| (5..=60).contains(wpm))?),
        "mode" if args.eq_ignore_ascii_case("a") => Command::Mode(Mode::A),
        "mode" if args.eq_ignore_ascii_case("b") => Command::Mode(Mode::B),
        "dit" | "dah" | "squeeze" => {
            let (mask, default) = match verb {
                "dit" => (DIT, 30),
                "dah" => (DAH, 30),
                _ => (BOTH, 350),
            };
            let ms = if args.is_empty() {
                default
            } else {
                args.parse().ok().filter(|ms| (1..=3000).contains(ms))?
            };
            Command::Virtual(mask, ms)
        }
        "release" if args.is_empty() => Command::Virtual(0, 0),
        "tx" => Command::Tx(parse_switch(args)?),
        "hid" => Command::Hid(parse_switch(args)?),
        "memory" => Command::Memory(parse_slot(args)?),
        "play" => Command::Play(parse_slot(args)?),
        "store" => {
            let (slot, text) = split_head(args);
            Command::Store(parse_slot(slot)?, Message::from_text(text)?)
        }
        "stop" if args.is_empty() => Command::Stop,
        "clear" if args.is_empty() => Command::Clear,
        _ => return None,
    })
}

fn split_head(text: &str) -> (&str, &str) {
    text.split_once(char::is_whitespace)
        .map_or((text, ""), |(head, tail)| (head, tail.trim()))
}

fn parse_slot(value: &str) -> Option<usize> {
    let slot = value
        .parse()
        .ok()
        .filter(|slot| (1..=SLOTS).contains(slot))?;
    Some(slot - 1)
}

fn parse_switch(value: &str) -> Option<bool> {
    match value {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    }
}

pub fn usage(ch: u8) -> Option<(u8, u8)> {
    // The host interprets the usages with its active keyboard layout.
    const SHIFT: u8 = 0x02;
    Some(match ch {
        b'A'..=b'Z' => (SHIFT, 0x04 + ch - b'A'),
        b'1'..=b'9' => (0, 0x1e + ch - b'1'),
        b'0' => (0, 0x27),
        b' ' => (0, 0x2c),
        b'-' => (0, 0x2d),
        b'=' => (0, 0x2e),
        b'+' => (SHIFT, 0x2e),
        b',' => (0, 0x36),
        b'.' => (0, 0x37),
        b'/' => (0, 0x38),
        b'?' => (SHIFT, 0x38),
        b'@' => (SHIFT, 0x1f),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_virtual_paddles_and_rejects_unbounded_holds() {
        assert_eq!(parse("dit"), Some(Command::Virtual(DIT, 30)));
        assert_eq!(parse("squeeze 120"), Some(Command::Virtual(BOTH, 120)));
        assert_eq!(parse("release"), Some(Command::Virtual(0, 0)));
        assert_eq!(parse("dah 3001"), None);
        assert_eq!(parse("speed 0"), None);
        assert_eq!(parse("spacing 10"), Some(Command::Spacing(10)));
        assert_eq!(parse("spacing 4"), None);
        assert_eq!(parse("spacing 61"), None);
    }

    #[test]
    fn parses_memories_and_checks_slot_bounds() {
        assert_eq!(parse("play 0"), None);
        assert_eq!(parse("play 5"), None);
        assert_eq!(parse("play 4"), Some(Command::Play(3)));
        assert_eq!(
            parse("store 2 cq n9iox"),
            Some(Command::Store(1, Message::from_text("CQ N9IOX").unwrap()))
        );
        assert_eq!(parse("store 2"), Some(Command::Store(1, Message::EMPTY)));
    }

    #[test]
    fn every_decodable_character_has_a_keyboard_usage() {
        use crate::morse::pattern;
        for ch in b'!'..=b'Z' {
            assert_eq!(
                pattern(ch).is_some(),
                usage(ch).is_some(),
                "{}",
                char::from(ch)
            );
        }
        assert_eq!(usage(b'N'), Some((2, 0x11)));
        assert_eq!(usage(b'?'), Some((2, 0x38)));
        assert_eq!(usage(b' '), Some((0, 0x2c)));
    }
}
