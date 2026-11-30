#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Element {
    Dit,
    Dah,
}

impl Element {
    pub fn units(self) -> u64 {
        match self {
            Self::Dit => 1,
            Self::Dah => 3,
        }
    }

    fn opposite(self) -> Self {
        match self {
            Self::Dit => Self::Dah,
            Self::Dah => Self::Dit,
        }
    }

    fn bit(self) -> u8 {
        match self {
            Self::Dit => 1,
            Self::Dah => 2,
        }
    }

    pub fn symbol(self) -> u8 {
        match self {
            Self::Dit => b'.',
            Self::Dah => b'-',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    A,
    B,
}

pub const DIT: u8 = 1;
pub const DAH: u8 = 2;
pub const BOTH: u8 = DIT | DAH;

pub const fn dit_micros(wpm: u8) -> u64 {
    1_200_000 / wpm as u64
}

/// PARIS has 31 character units and 19 spacing units (ARRL Farnsworth timing).
pub fn spacing_micros(character_wpm: u8, spacing_wpm: u8) -> u64 {
    let c = u64::from(character_wpm.clamp(5, 60));
    let s = u64::from(spacing_wpm.clamp(5, character_wpm.clamp(5, 60)));
    (60_000_000 * c - 37_200_000 * s) / (19 * s * c)
}

enum Phase {
    Idle,
    Mark(u64),
    Gap(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Down(Element),
    Up,
}

pub struct Keyer {
    phase: Phase,
    last: Element,
    latched: u8,
    squeeze: bool,
    extra: bool,
    previous: u8,
}

impl Keyer {
    pub const fn new() -> Self {
        Self {
            phase: Phase::Idle,
            last: Element::Dah,
            latched: 0,
            squeeze: false,
            extra: false,
            previous: 0,
        }
    }

    pub fn idle(&self) -> bool {
        matches!(self.phase, Phase::Idle)
    }

    pub fn tick(&mut self, now: u64, paddles: u8, unit: u64, mode: Mode) -> Option<Edge> {
        if !self.idle() {
            if paddles == BOTH {
                self.squeeze = true;
                self.extra = false;
            } else if paddles == 0 && self.squeeze {
                self.extra = mode == Mode::B;
                self.squeeze = false;
            } else if !self.squeeze {
                self.latched |= (paddles & !self.previous) & self.last.opposite().bit();
            }
        }
        self.previous = paddles;
        match self.phase {
            Phase::Mark(end) if now >= end => {
                self.phase = Phase::Gap(now + unit);
                return Some(Edge::Up);
            }
            Phase::Mark(_) => return None,
            Phase::Gap(end) if now < end => return None,
            _ => {}
        }
        let available = paddles
            | self.latched
            | if self.extra {
                self.last.opposite().bit()
            } else {
                0
            };
        let element = match available {
            DIT => Element::Dit,
            DAH => Element::Dah,
            BOTH if self.idle() => Element::Dit,
            BOTH => self.last.opposite(),
            _ => {
                self.phase = Phase::Idle;
                return None;
            }
        };
        self.latched &= !element.bit();
        self.extra = false;
        self.squeeze = paddles == BOTH || (self.squeeze && paddles != 0);
        self.last = element;
        self.phase = Phase::Mark(now + element.units() * unit);
        Some(Edge::Down(element))
    }
}

impl Default for Keyer {
    fn default() -> Self {
        Self::new()
    }
}

const ALPHABET: &[(u8, &[u8])] = &[
    (b'A', b".-"),
    (b'B', b"-..."),
    (b'C', b"-.-."),
    (b'D', b"-.."),
    (b'E', b"."),
    (b'F', b"..-."),
    (b'G', b"--."),
    (b'H', b"...."),
    (b'I', b".."),
    (b'J', b".---"),
    (b'K', b"-.-"),
    (b'L', b".-.."),
    (b'M', b"--"),
    (b'N', b"-."),
    (b'O', b"---"),
    (b'P', b".--."),
    (b'Q', b"--.-"),
    (b'R', b".-."),
    (b'S', b"..."),
    (b'T', b"-"),
    (b'U', b"..-"),
    (b'V', b"...-"),
    (b'W', b".--"),
    (b'X', b"-..-"),
    (b'Y', b"-.--"),
    (b'Z', b"--.."),
    (b'0', b"-----"),
    (b'1', b".----"),
    (b'2', b"..---"),
    (b'3', b"...--"),
    (b'4', b"....-"),
    (b'5', b"....."),
    (b'6', b"-...."),
    (b'7', b"--..."),
    (b'8', b"---.."),
    (b'9', b"----."),
    (b'.', b".-.-.-"),
    (b',', b"--..--"),
    (b'?', b"..--.."),
    (b'/', b"-..-."),
    (b'=', b"-...-"),
    (b'+', b".-.-."),
    (b'-', b"-....-"),
    (b'@', b".--.-."),
];

pub fn pattern(byte: u8) -> Option<&'static [u8]> {
    ALPHABET
        .iter()
        .find(|(ch, _)| *ch == byte.to_ascii_uppercase())
        .map(|(_, code)| *code)
}

pub fn decode(symbols: &[u8]) -> u8 {
    ALPHABET
        .iter()
        .find(|(_, code)| *code == symbols)
        .map_or(b'?', |(ch, _)| *ch)
}

#[derive(Default)]
pub struct Decoder {
    symbols: [u8; 6],
    length: usize,
    mark_end: Option<u64>,
    unit: u64,
    word_unit: u64,
}

impl Decoder {
    pub fn in_character(&self) -> bool {
        self.length != 0
    }

    pub fn pending(&self) -> &'_ [u8] {
        &self.symbols[..self.length.min(self.symbols.len())]
    }

    pub fn tick(&mut self, now: u64) -> Option<u8> {
        if self.length == 0 || now < self.mark_end? + 3 * self.unit {
            return None;
        }
        let ch = if self.length <= self.symbols.len() {
            decode(self.pending())
        } else {
            b'?'
        };
        self.length = 0;
        Some(ch)
    }

    // Call tick first so a new edge at the exact character boundary can never join
    // the previous letter. Insert a space only when another word actually starts.
    pub fn edge(&mut self, now: u64, edge: &Edge, unit: u64) -> bool {
        self.edge_with_spacing(now, edge, unit, unit)
    }

    pub fn edge_with_spacing(&mut self, now: u64, edge: &Edge, unit: u64, spacing: u64) -> bool {
        match edge {
            Edge::Up => {
                self.mark_end = Some(now);
                false
            }
            Edge::Down(element) => {
                let word_gap = self
                    .mark_end
                    .take()
                    .is_some_and(|end| now >= end + 7 * self.word_unit);
                self.unit = unit;
                self.word_unit = spacing;
                if let Some(symbol) = self.symbols.get_mut(self.length) {
                    *symbol = element.symbol();
                }
                self.length = (self.length + 1).min(self.symbols.len() + 1);
                word_gap
            }
        }
    }
}

pub struct Playback {
    message: crate::memory::Message,
    position: usize,
    symbols: &'static [u8],
    phase: Phase,
}

impl Playback {
    pub fn new(message: crate::memory::Message, now: u64) -> Self {
        Self {
            message,
            position: 0,
            symbols: &[],
            phase: Phase::Gap(now),
        }
    }

    pub fn done(&self) -> bool {
        self.position == self.message.bytes().len()
            && self.symbols.is_empty()
            && !matches!(self.phase, Phase::Mark(_))
    }

    pub fn tick(&mut self, now: u64, unit: u64) -> Option<Edge> {
        self.tick_with_spacing(now, unit, unit)
    }

    pub fn tick_with_spacing(&mut self, now: u64, unit: u64, spacing: u64) -> Option<Edge> {
        match self.phase {
            Phase::Mark(end) if now >= end => {
                let gap = if !self.symbols.is_empty() {
                    unit
                } else if self.message.bytes().get(self.position) == Some(&b' ') {
                    7 * spacing
                } else {
                    3 * spacing
                };
                self.phase = Phase::Gap(now + gap);
                return Some(Edge::Up);
            }
            Phase::Gap(end) if now >= end => {}
            _ => return None,
        }
        if self.symbols.is_empty() {
            let mut next = self.message.bytes().get(self.position);
            if next == Some(&b' ') {
                self.position += 1;
                next = self.message.bytes().get(self.position);
            }
            let Some(&byte) = next else {
                return None;
            };
            self.symbols = pattern(byte).unwrap();
            self.position += 1;
        }
        let element = if self.symbols[0] == b'.' {
            Element::Dit
        } else {
            Element::Dah
        };
        self.symbols = &self.symbols[1..];
        self.phase = Phase::Mark(now + element.units() * unit);
        Some(Edge::Down(element))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn farnsworth_preserves_marks_and_element_gaps_and_decodes_words() {
        let unit = dit_micros(20);
        let spacing = spacing_micros(20, 5);
        assert_eq!(unit, 60_000);
        assert_eq!(spacing, 533_684);
        assert_eq!(spacing_micros(20, 20), unit);
        let mut playback = Playback::new(crate::memory::Message::from_text("IE E").unwrap(), 0);
        let mut decoder = Decoder::default();
        let mut text = std::vec::Vec::new();
        let mut edges = std::vec::Vec::new();
        for now in (0..8_000_000).step_by(1_000) {
            if let Some(ch) = decoder.tick(now) {
                text.push(ch);
            }
            if let Some(edge) = playback.tick_with_spacing(now, unit, spacing) {
                if decoder.edge_with_spacing(now, &edge, unit, spacing) {
                    text.push(b' ');
                }
                edges.push((now, edge));
            }
        }
        assert_eq!(text, b"IE E");
        assert_eq!(
            edges.iter().map(|e| e.0).collect::<std::vec::Vec<_>>(),
            [
                0, 60_000, 120_000, 180_000, 1_782_000, 1_842_000, 5_578_000, 5_638_000
            ]
        );
        assert!(playback.done());
        for c in 5..=60 {
            for s in 5..=c {
                let spacing = spacing_micros(c, s);
                // A PARIS word must take 60/s seconds (integer rounding < 50 us).
                let total = 31 * dit_micros(c) + 19 * spacing;
                assert!(total.abs_diff(60_000_000 / u64::from(s)) < 50);
            }
        }
    }

    #[test]
    fn squeeze_release_distinguishes_a_and_b() {
        for mode in [Mode::A, Mode::B] {
            let mut keyer = Keyer::new();
            assert_eq!(
                keyer.tick(0, BOTH, 60, mode),
                Some(Edge::Down(Element::Dit))
            );
            assert_eq!(keyer.tick(30, 0, 60, mode), None);
            assert_eq!(keyer.tick(60, 0, 60, mode), Some(Edge::Up));
            assert_eq!(keyer.tick(119, 0, 60, mode), None);
            assert_eq!(
                keyer.tick(120, 0, 60, mode),
                (mode == Mode::B).then_some(Edge::Down(Element::Dah))
            );
            assert_eq!(
                keyer.tick(300, 0, 60, mode),
                (mode == Mode::B).then_some(Edge::Up)
            );
            assert_eq!(keyer.tick(360, 0, 60, mode), None);
        }
    }

    #[test]
    fn alternate_while_squeezed_and_latch_a_short_opposite_tap() {
        let mut keyer = Keyer::new();
        assert_eq!(
            keyer.tick(0, DIT, 60, Mode::A),
            Some(Edge::Down(Element::Dit))
        );
        keyer.tick(15, DAH, 60, Mode::A);
        keyer.tick(20, 0, 60, Mode::A);
        assert_eq!(keyer.tick(60, 0, 60, Mode::A), Some(Edge::Up));
        assert_eq!(
            keyer.tick(120, 0, 60, Mode::A),
            Some(Edge::Down(Element::Dah))
        );
        assert_eq!(keyer.tick(300, BOTH, 60, Mode::A), Some(Edge::Up));
        assert_eq!(
            keyer.tick(360, BOTH, 60, Mode::A),
            Some(Edge::Down(Element::Dit))
        );
    }

    #[test]
    fn playback_round_trips_through_decoder_and_uses_standard_spacing() {
        let mut playback = Playback::new(crate::memory::Message::from_text("ET A").unwrap(), 0);
        let mut decoder = Decoder::default();
        let mut edges = std::vec::Vec::new();
        let mut text = std::vec::Vec::new();
        for now in 0..130 {
            if let Some(ch) = decoder.tick(now) {
                text.push(ch);
            }
            if let Some(edge) = playback.tick(now, 5) {
                if decoder.edge(now, &edge, 5) {
                    text.push(b' ');
                }
                edges.push((now, edge));
            }
        }
        assert!(playback.done());
        assert_eq!(text, b"ET A");
        assert_eq!(
            edges,
            [
                (0, Edge::Down(Element::Dit)),
                (5, Edge::Up),
                (20, Edge::Down(Element::Dah)),
                (35, Edge::Up),
                (70, Edge::Down(Element::Dit)),
                (75, Edge::Up),
                (80, Edge::Down(Element::Dah)),
                (95, Edge::Up),
            ]
        );
    }
}
