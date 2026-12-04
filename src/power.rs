//! Cooperative peripheral shutdown before stopping the RP2040 clocks.
use core::cell::Cell;
use embassy_sync::{
    blocking_mutex::{Mutex, raw::CriticalSectionRawMutex},
    signal::Signal,
};

pub struct Participant {
    request: Signal<CriticalSectionRawMutex, ()>,
    resume: Signal<CriticalSectionRawMutex, ()>,
    ready: Mutex<CriticalSectionRawMutex, Cell<bool>>,
}

impl Participant {
    const fn new() -> Self {
        Self {
            request: Signal::new(),
            resume: Signal::new(),
            ready: Mutex::new(Cell::new(false)),
        }
    }

    pub fn requested(&self) -> bool {
        self.request.signaled()
    }

    pub async fn wait_request(&self) {
        self.request.wait().await;
    }

    /// Call only after peripheral activity and DMA have stopped.
    pub async fn park(&self) {
        self.request.reset();
        self.ready.lock(|ready| ready.set(true));
        self.resume.wait().await;
        self.ready.lock(|ready| ready.set(false));
    }
}

pub static DISPLAY: Participant = Participant::new();
pub static TOUCH: Participant = Participant::new();
pub static USB: Participant = Participant::new();
static ACTIVITY: Mutex<CriticalSectionRawMutex, Cell<bool>> = Mutex::new(Cell::new(false));

pub fn note_activity() {
    ACTIVITY.lock(|activity| activity.set(true));
}

pub fn take_activity() -> bool {
    ACTIVITY.lock(|activity| activity.replace(false))
}
#[cfg(feature = "pico-audio")]
pub static AUDIO: Participant = Participant::new();

#[cfg(feature = "pico-audio")]
static PARTICIPANTS: &[&Participant] = &[&DISPLAY, &TOUCH, &USB, &AUDIO];
#[cfg(not(feature = "pico-audio"))]
static PARTICIPANTS: &[&Participant] = &[&DISPLAY, &TOUCH, &USB];

pub fn request_sleep() {
    for participant in PARTICIPANTS {
        participant.resume.reset();
        participant.request.signal(());
    }
}

pub fn all_ready() -> bool {
    PARTICIPANTS.iter().all(|p| p.ready.lock(Cell::get))
}

/// Also used to abort preparation if a task cannot quiesce in time.
pub fn resume() {
    for participant in PARTICIPANTS {
        participant.request.reset();
        participant.resume.signal(());
    }
}
