//! Timing policy shared with host tests; all times are in microseconds.
pub const IDLE_TIMEOUT: u64 = 5 * 60 * 1_000_000;
const RELEASE_TIME: u64 = 20_000;

pub struct IdleTimeout {
    last_activity: u64,
}

impl IdleTimeout {
    pub fn new(now: u64) -> Self {
        Self { last_activity: now }
    }

    pub fn update(&mut self, now: u64, busy: bool) -> bool {
        if busy {
            self.last_activity = now;
        }
        now.saturating_sub(self.last_activity) >= IDLE_TIMEOUT
    }
}

#[derive(Default)]
pub struct ReleaseGate {
    since: Option<u64>,
}

impl ReleaseGate {
    /// Both raw contacts must stay released; a bounce restarts the interval.
    pub fn released(&mut self, now: u64, either_down: bool) -> bool {
        if either_down {
            self.since = None;
            false
        } else {
            let since = *self.since.get_or_insert(now);
            now.saturating_sub(since) >= RELEASE_TIME
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sleeps_only_after_a_full_idle_interval() {
        let mut idle = IdleTimeout::new(10);
        assert!(!idle.update(IDLE_TIMEOUT + 9, false));
        assert!(idle.update(IDLE_TIMEOUT + 10, false));
        // Input, sending, or a command at the deadline takes precedence.
        assert!(!idle.update(IDLE_TIMEOUT + 10, true));
        assert!(!idle.update(2 * IDLE_TIMEOUT + 9, false));
        assert!(idle.update(2 * IDLE_TIMEOUT + 10, false));
    }

    #[test]
    fn held_or_bouncing_wake_contact_cannot_send() {
        let mut gate = ReleaseGate::default();
        assert!(!gate.released(0, true));
        assert!(!gate.released(1_000_000, true));
        assert!(!gate.released(1_001_000, false));
        assert!(!gate.released(1_020_999, false));
        assert!(!gate.released(1_021_000, true));
        assert!(!gate.released(1_022_000, false));
        assert!(!gate.released(1_041_999, false));
        assert!(gate.released(1_042_000, false));
    }
}
