//! When the helper has stopped being useful.

use std::time::{Duration, Instant};

/// How long to stay with no program connected, and with programs connected but
/// silent. `None` means never leave.
#[derive(Debug, Clone, Copy)]
pub struct Waits {
    pub unused: Option<Duration>,
    pub silent: Option<Duration>,
}

impl Default for Waits {
    fn default() -> Self {
        Self { unused: Some(Duration::from_secs(120)), silent: Some(Duration::from_secs(600)) }
    }
}

#[derive(Debug)]
pub struct Lifetime {
    waits: Waits,
    programs: u32,
    jobs: u32,
    quiet_since: Instant,
}

impl Lifetime {
    pub fn new(waits: Waits, now: Instant) -> Self {
        Self { waits, programs: 0, jobs: 0, quiet_since: now }
    }

    pub fn connected(&mut self, now: Instant) {
        self.programs += 1;
        self.quiet_since = now;
    }

    pub fn disconnected(&mut self, now: Instant) {
        self.programs = self.programs.saturating_sub(1);
        self.quiet_since = now;
    }

    /// The user changed the settings; time already quiet counts.
    pub fn set_waits(&mut self, waits: Waits) {
        self.waits = waits;
    }

    /// Speech, the settings window or a download started; `idle` ends it.
    pub fn busy(&mut self) {
        self.jobs += 1;
    }

    pub fn idle(&mut self, now: Instant) {
        self.jobs = self.jobs.saturating_sub(1);
        self.quiet_since = now;
    }

    pub fn should_exit(&self, now: Instant) -> bool {
        let wait = if self.programs == 0 { self.waits.unused } else { self.waits.silent };
        self.jobs == 0 && wait.is_some_and(|w| now.saturating_duration_since(self.quiet_since) >= w)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(start: Instant, secs: u64) -> Instant {
        start + Duration::from_secs(secs)
    }

    #[test]
    fn nothing_connected_exits_after_two_minutes() {
        let t = Instant::now();
        let l = Lifetime::new(Waits::default(), t);
        assert!(!l.should_exit(at(t, 119)));
        assert!(l.should_exit(at(t, 120)));
    }

    #[test]
    fn connected_and_silent_exits_after_ten_minutes() {
        let t = Instant::now();
        let mut l = Lifetime::new(Waits::default(), t);
        l.connected(t);
        assert!(!l.should_exit(at(t, 599)));
        assert!(l.should_exit(at(t, 600)));
    }

    #[test]
    fn busy_never_exits_and_nests() {
        let t = Instant::now();
        let mut l = Lifetime::new(Waits::default(), t);
        l.busy();
        l.busy();
        l.idle(at(t, 1));
        assert!(!l.should_exit(at(t, 100_000)));
        l.idle(at(t, 1000));
        assert!(!l.should_exit(at(t, 1119)));
        assert!(l.should_exit(at(t, 1120)));
    }

    #[test]
    fn last_disconnect_restarts_the_wait() {
        let t = Instant::now();
        let mut l = Lifetime::new(Waits::default(), t);
        l.connected(t);
        l.disconnected(at(t, 500));
        assert!(!l.should_exit(at(t, 619)));
        assert!(l.should_exit(at(t, 620)));
    }

    #[test]
    fn with_one_program_still_connected_the_silent_rule_applies() {
        let t = Instant::now();
        let mut l = Lifetime::new(Waits::default(), t);
        l.connected(t);
        l.connected(t);
        l.disconnected(at(t, 10));
        assert!(!l.should_exit(at(t, 200)));
        assert!(l.should_exit(at(t, 610)));
    }

    #[test]
    fn shorter_waits_apply_at_once() {
        let t = Instant::now();
        let mut l = Lifetime::new(Waits::default(), t);
        assert!(!l.should_exit(at(t, 60)));
        l.set_waits(Waits { unused: Some(Duration::from_secs(30)), silent: None });
        assert!(l.should_exit(at(t, 60)));
    }

    #[test]
    fn never_means_never() {
        let t = Instant::now();
        let mut l = Lifetime::new(Waits { unused: None, silent: None }, t);
        assert!(!l.should_exit(at(t, 1_000_000)));
        l.connected(t);
        assert!(!l.should_exit(at(t, 1_000_000)));
    }
}
