use core::fmt::Write as _;

use embassy_rp::{
    flash::{Blocking, Flash},
    gpio::{DormantWakeConfig, Input, Output},
    peripherals::FLASH,
    watchdog::Watchdog,
};
use embassy_sync::{
    blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel, signal::Signal,
};
use embassy_time::{Duration, Instant, Ticker, Timer};
use heapless::String;
use rp_morse::{
    memory::{Message, PAGE, SLOTS, Slots, decode_page, encode_page, sequence_is_newer},
    morse::{DAH, DIT, Decoder, Edge, Keyer, Playback, dit_micros, spacing_micros},
    protocol::Command,
    standby::{IdleTimeout, ReleaseGate},
};

type Local = CriticalSectionRawMutex;
type Reply = String<128>;
pub static COMMANDS: Channel<Local, Command, 1> = Channel::new();
pub static TOUCH: Channel<Local, (u16, u16), 4> = Channel::new();
pub static REPLIES: Signal<Local, Reply> = Signal::new();
pub static SCREEN: Signal<Local, View> = Signal::new();
pub static KEYBOARD: Channel<Local, Keystroke, 16> = Channel::new();

const FLASH_SIZE: usize = 2 * 1024 * 1024;
const SECTOR: u32 = 4096;
const STORAGE: u32 = FLASH_SIZE as u32 - 2 * SECTOR;
type BoardFlash = Flash<'static, FLASH, Blocking, FLASH_SIZE>;

#[repr(align(4))]
struct AlignedPage([u8; PAGE]);

#[derive(Clone, Copy)]
pub struct Keystroke {
    pub byte: u8,
    pub expires: Instant,
}

pub use rp_morse::display::View;

fn emit(view: &mut View, byte: u8) {
    if view.decoded.len() == 32 {
        let mut tail = String::new();
        let _ = tail.push_str(&view.decoded[1..]);
        view.decoded = tail;
    }
    let _ = view.decoded.push(char::from(byte));
    if view.hid {
        let _ = KEYBOARD.try_send(Keystroke {
            byte,
            expires: Instant::now() + Duration::from_millis(250),
        });
    }
}

struct Memories {
    slots: Slots,
    active: Option<(u32, u32)>,
}

impl Memories {
    fn load(flash: &mut BoardFlash) -> Self {
        let mut memories = Self {
            slots: [Message::EMPTY; SLOTS],
            active: None,
        };
        for offset in [STORAGE, STORAGE + SECTOR] {
            let mut page = AlignedPage([0; PAGE]);
            if flash.blocking_read(offset, &mut page.0).is_ok()
                && let Some((sequence, slots)) = decode_page(&page.0)
                && memories
                    .active
                    .is_none_or(|(_, current)| sequence_is_newer(sequence, current))
            {
                memories.slots = slots;
                memories.active = Some((offset, sequence));
            }
        }
        memories
    }

    fn save(&mut self, flash: &mut BoardFlash, slot: usize, message: Message) -> bool {
        if self.slots[slot] == message {
            return true;
        }
        let mut slots = self.slots;
        slots[slot] = message;
        let (offset, sequence) = match self.active {
            Some((STORAGE, seq)) => (STORAGE + SECTOR, seq.wrapping_add(1)),
            Some((_, seq)) => (STORAGE, seq.wrapping_add(1)),
            None => (STORAGE, 0),
        };
        let page = AlignedPage(encode_page(sequence, &slots));
        let mut check = AlignedPage([0; PAGE]);
        if flash.blocking_erase(offset, offset + SECTOR).is_err()
            || flash.blocking_write(offset, &page.0).is_err()
            || flash.blocking_read(offset, &mut check.0).is_err()
            || page.0 != check.0
        {
            return false;
        }
        self.slots = slots;
        self.active = Some((offset, sequence));
        true
    }
}

struct Debounce {
    candidate: bool,
    stable: bool,
    since: u64,
}

impl Debounce {
    const fn new() -> Self {
        Self {
            candidate: false,
            stable: false,
            since: 0,
        }
    }

    fn sample(&mut self, now: u64, down: bool, hold: u64) -> bool {
        if self.candidate != down {
            self.candidate = down;
            self.since = now;
        } else if now - self.since >= hold {
            self.stable = down;
        }
        self.stable
    }
}

pub async fn run(
    mut dit: Input<'static>,
    mut dah: Input<'static>,
    button: Option<Input<'static>>,
    mut key: Output<'static>,
    mut flash: BoardFlash,
    mut watchdog: Watchdog,
) {
    let mut memories = Memories::load(&mut flash);
    let mut view = View::new();
    view.memories = memories.slots;
    let mut previous = None;
    let mut keyer = Keyer::new();
    let mut decoder = Decoder::default();
    let mut virtual_until = 0;
    let mut playing = None;
    let mut inhibit_until_release = false;
    let mut handoff = None;
    let (mut dit_filter, mut dah_filter, mut button_filter) =
        (Debounce::new(), Debounce::new(), Debounce::new());
    let mut button_pressed = None;
    let mut ticker = Ticker::every(Duration::from_millis(1));
    let watchdog_timeout = Duration::from_millis(800);
    watchdog.start(watchdog_timeout);
    let mut idle_timeout = IdleTimeout::new(Instant::now().as_micros());

    loop {
        ticker.next().await;
        watchdog.feed(watchdog_timeout);
        let now = Instant::now().as_micros();
        view.physical = u8::from(dit_filter.sample(now, dit.is_low(), 2_000)) * DIT
            | u8::from(dah_filter.sample(now, dah.is_low(), 2_000)) * DAH;
        if now >= virtual_until {
            view.virtual_paddle = 0;
        }

        let mut start = None;
        let mut stop = false;
        let idle = keyer.idle()
            && playing.is_none()
            && view.physical == 0
            && view.virtual_paddle == 0
            && !view.mark
            && handoff.is_none();
        // Keep touch responses separate from USB replies; a touch must never
        // satisfy a serial client's pending command.
        let touch = TOUCH.try_receive().ok();
        let touch_command = touch.and_then(|(x, y)| rp_morse::ui::tap(&mut view, x, y));
        let serial_command = if touch.is_none() {
            COMMANDS.try_receive().ok()
        } else {
            None
        };
        if let Some(command) = touch_command.or(serial_command) {
            let mut reply = Reply::new();
            let result = match command {
                Command::Status => {
                    let _ = write!(
                        reply,
                        "C{} S{} WPM Iambic {:?}, TX {}, HID {}, M{}{}",
                        view.wpm,
                        view.spacing_wpm,
                        view.mode,
                        on_off(view.armed),
                        on_off(view.hid),
                        view.slot + 1,
                        if playing.is_some() { " playing" } else { "" }
                    );
                    ""
                }
                Command::Speed(wpm) if idle && !decoder.in_character() => {
                    view.set_speed(wpm);
                    "OK"
                }
                Command::Spacing(wpm) if idle && !decoder.in_character() => {
                    if wpm > view.wpm {
                        "ERR spacing exceeds character speed"
                    } else {
                        view.spacing_wpm = wpm;
                        "OK"
                    }
                }
                Command::Mode(mode) if idle && !decoder.in_character() => {
                    view.mode = mode;
                    "OK"
                }
                Command::Virtual(mask, millis) if !view.armed => {
                    view.virtual_paddle = mask;
                    virtual_until = now + u64::from(millis) * 1_000;
                    "OK"
                }
                Command::Virtual(..) => "ERR turn TX off for virtual paddles",
                Command::Tx(true) if idle && !inhibit_until_release => {
                    view.armed = true;
                    "OK"
                }
                Command::Tx(false) => {
                    view.armed = false;
                    key.set_low();
                    "OK"
                }
                Command::Hid(enabled) => {
                    view.hid = enabled;
                    if !enabled {
                        while KEYBOARD.try_receive().is_ok() {}
                    }
                    "OK"
                }
                Command::Memory(slot) => {
                    let message = memories.slots[slot].text();
                    let _ = write!(
                        reply,
                        "M{} {}",
                        slot + 1,
                        if message.is_empty() {
                            "(empty)"
                        } else {
                            message
                        }
                    );
                    ""
                }
                Command::Store(slot, message) if idle && !view.armed => {
                    if memories.save(&mut flash, slot, message) {
                        view.memories = memories.slots;
                        "OK saved"
                    } else {
                        "ERR flash write"
                    }
                }
                Command::Store(..) => "ERR release paddles, stop playback and turn TX off",
                Command::Play(slot) if idle && !decoder.in_character() => {
                    if memories.slots[slot] == Message::EMPTY {
                        "ERR empty memory"
                    } else {
                        start = Some(slot);
                        "OK"
                    }
                }
                Command::Stop => {
                    stop = true;
                    view.armed = false;
                    view.virtual_paddle = 0;
                    "OK stopped; TX off"
                }
                Command::Clear if idle => {
                    view.decoded.clear();
                    decoder = Decoder::default();
                    "OK"
                }
                _ => "ERR keyer busy",
            };
            let _ = reply.push_str(result);
            if touch_command.is_some() {
                if matches!(command, Command::Store(..)) && result == "OK saved" {
                    view.slot = view.ui.editing_slot;
                    view.ui.saved();
                } else if result.starts_with("ERR") {
                    view.ui.feedback(match result {
                        "ERR keyer busy" => "Release paddles; wait",
                        "ERR release paddles, stop playback and turn TX off" => {
                            "Stop; TX off to save"
                        }
                        _ => result,
                    });
                }
            } else {
                REPLIES.signal(reply);
            }
        }

        if button_filter.sample(now, button.as_ref().is_some_and(Input::is_low), 12_000) {
            button_pressed.get_or_insert(now);
        } else if let Some(pressed) = button_pressed.take() {
            if now - pressed >= 600_000 {
                if playing.is_none() {
                    view.slot = (view.slot + 1) % SLOTS;
                }
            } else if playing.is_some() {
                stop = true;
            } else if idle && !decoder.in_character() && memories.slots[view.slot] != Message::EMPTY
            {
                start = Some(view.slot);
            }
        }

        let paddles = view.physical | view.virtual_paddle;
        let unit = dit_micros(view.wpm);
        let interrupted = paddles != 0 && playing.is_some();
        if stop || interrupted {
            playing = None;
            keyer = Keyer::new();
            decoder = Decoder::default();
            view.mark = false;
            key.set_low();
            inhibit_until_release = stop;
            handoff = (!stop).then_some((now + unit, paddles));
        }
        if paddles == 0 {
            inhibit_until_release = false;
        }
        // Decode the final letter of any previous activity before starting a message.
        if let Some(ch) = decoder.tick(now) {
            emit(&mut view, ch);
        }
        if let Some(slot) = start.filter(|_| !stop) {
            view.slot = slot;
            playing = Some(Playback::new(memories.slots[slot], now));
        }

        let edge = if let Some(player) = playing.as_mut() {
            let edge =
                player.tick_with_spacing(now, unit, spacing_micros(view.wpm, view.spacing_wpm));
            if player.done() {
                playing = None;
            }
            edge
        } else if inhibit_until_release {
            None
        } else if let Some((resume_at, queued)) = handoff {
            if now < resume_at {
                None
            } else {
                handoff = None;
                keyer.tick(now, paddles | queued, unit, view.mode)
            }
        } else {
            keyer.tick(now, paddles, unit, view.mode)
        };
        let spacing = if playing.is_some() || view.playing {
            spacing_micros(view.wpm, view.spacing_wpm)
        } else {
            unit
        };
        if let Some(edge) = edge {
            view.mark = matches!(edge, Edge::Down(_));
            if decoder.edge_with_spacing(now, &edge, unit, spacing) {
                emit(&mut view, b' ');
            }
        }
        #[cfg(feature = "pico-audio")]
        crate::audio::set_mark(view.mark);
        if view.armed && view.mark {
            key.set_high();
        } else {
            key.set_low();
        }

        view.playing = playing.is_some();
        view.pending.clear();
        let _ = view
            .pending
            .push_str(core::str::from_utf8(decoder.pending()).unwrap());
        if previous.as_ref() != Some(&view) {
            SCREEN.signal(view.clone());
            previous = Some(view.clone());
        }

        let activity = crate::power::take_activity();
        let busy = activity
            || touch.is_some()
            || touch_command.is_some()
            || serial_command.is_some()
            || dit.is_low()
            || dah.is_low()
            || button.as_ref().is_some_and(Input::is_low)
            || !keyer.idle()
            || playing.is_some()
            || view.physical != 0
            || view.virtual_paddle != 0
            || view.mark
            || handoff.is_some()
            || decoder.in_character();
        if idle_timeout.update(now, busy) {
            view.armed = false;
            view.hid = false;
            key.set_low();
            #[cfg(feature = "pico-audio")]
            crate::audio::set_mark(false);
            SCREEN.signal(view.clone());
            crate::power::request_sleep();
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut cancelled = false;
            while !crate::power::all_ready() && Instant::now() < deadline {
                if dit.is_low()
                    || dah.is_low()
                    || button.as_ref().is_some_and(Input::is_low)
                    || crate::power::take_activity()
                    || !COMMANDS.is_empty()
                    || !TOUCH.is_empty()
                {
                    cancelled = true;
                    break;
                }
                watchdog.feed(watchdog_timeout);
                Timer::after_millis(1).await;
            }
            if crate::power::all_ready() && !cancelled {
                let wake = DormantWakeConfig {
                    level_low: true,
                    ..Default::default()
                };
                // Level detection handles a closure during preparation without
                // losing its edge. Keep both guards alive for the entire sleep.
                let _dit_wake = dit.dormant_wake(wake);
                let _dah_wake = dah.dormant_wake(wake);
                watchdog.stop();
                // No interrupt may observe partially restored system clocks.
                cortex_m::interrupt::free(|_| embassy_rp::clocks::dormant_sleep());
                watchdog.start(watchdog_timeout);
            }
            // A failed preparation resumes all tasks instead of sleeping with
            // an active peripheral. Successful wake also comes through here.
            crate::power::resume();
            while COMMANDS.try_receive().is_ok() {}
            while TOUCH.try_receive().is_ok() {}
            while KEYBOARD.try_receive().is_ok() {}
            REPLIES.reset();
            let mut release = ReleaseGate::default();
            while !release.released(Instant::now().as_micros(), dit.is_low() || dah.is_low()) {
                watchdog.feed(watchdog_timeout);
                Timer::after_millis(1).await;
            }
            dit_filter = Debounce::new();
            dah_filter = Debounce::new();
            button_filter = Debounce::new();
            button_pressed = None;
            keyer = Keyer::new();
            decoder = Decoder::default();
            view.physical = 0;
            view.virtual_paddle = 0;
            view.pending.clear();
            previous = None;
            idle_timeout = IdleTimeout::new(Instant::now().as_micros());
            ticker = Ticker::every(Duration::from_millis(1));
        }
    }
}

fn on_off(state: bool) -> &'static str {
    if state { "on" } else { "off" }
}
