//! Fixed deadlines for the island renderer. Input can wake the thread at any
//! time, but several mouse messages within one frame only cause one redraw.
use std::time::{Duration, Instant};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_FAILED},
        System::Threading::{
            CreateWaitableTimerExW, SetWaitableTimer, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
            TIMER_ALL_ACCESS,
        },
        UI::WindowsAndMessaging::{MsgWaitForMultipleObjectsEx, MWMO_INPUTAVAILABLE, QS_ALLINPUT},
    },
};

pub fn rate(setting: &str, monitor: u32) -> u32 {
    match setting {
        "60" => 60,
        "Auto" if monitor > 1 => monitor.clamp(24, 240),
        "Auto" => 60,
        _ => 120,
    }
}

fn period(hz: u32) -> Duration {
    Duration::from_nanos((1_000_000_000 + hz as u64 / 2) / hz as u64)
}

pub struct Clock {
    due: Instant,
    last: Option<Instant>,
    period: Duration,
}

impl Clock {
    pub fn new(now: Instant, hz: u32) -> Self {
        Self {
            due: now,
            last: None,
            period: period(hz),
        }
    }

    pub fn set_rate(&mut self, now: Instant, hz: u32) {
        let updated = period(hz);
        if self.period != updated {
            self.period = updated;
            self.due = now;
        }
    }

    pub fn due(&self, now: Instant) -> bool {
        now >= self.due
    }

    pub fn deadline(&self) -> Instant {
        self.due
    }

    /// Keep a stable grid even when the OS wakes us a fraction of a millisecond
    /// late. After a stall, discard missed slots rather than replaying them.
    pub fn begin(&mut self, now: Instant, moving: bool) -> f32 {
        let dt = match self.last {
            Some(last) if moving => now.saturating_duration_since(last),
            _ => self.period,
        };
        let late = now.saturating_duration_since(self.due);
        if self.last.is_none() || late >= self.period.mul_f32(0.75) {
            self.due = now + self.period;
        } else {
            self.due += self.period;
        }
        self.last = Some(now);
        dt.as_secs_f32()
    }
}

/// Count intervals within an animation, excluding the idle time before
/// the pointer arrived. Static screens keep the last useful reading.
#[derive(Default)]
pub struct Metrics {
    first: Option<Instant>,
    intervals: u32,
}

impl Metrics {
    pub fn sample(&mut self, now: Instant, continuing: bool) -> Option<f32> {
        let Some(first) = self.first else {
            self.first = continuing.then_some(now);
            return None;
        };
        let elapsed = now.saturating_duration_since(first);
        self.intervals += 1;
        if continuing && elapsed < Duration::from_millis(500) {
            return None;
        }
        let n = std::mem::take(&mut self.intervals);
        self.first = continuing.then_some(now);
        (n >= 5 && !elapsed.is_zero()).then(|| n as f32 / elapsed.as_secs_f32())
    }
}

#[test]
fn fps_meter_ignores_idle_time_and_does_not_create_frames() {
    let mut meter = Metrics::default();
    let start = Instant::now();
    assert_eq!(meter.sample(start, false), None);
    for i in 0..=36 {
        let time = start + Duration::from_secs(80) + period(120) * i;
        let measured = meter.sample(time, i < 36);
        if i < 36 {
            assert!(measured.is_none());
        } else {
            assert!((measured.unwrap() - 120.).abs() < 0.01);
        }
    }
    assert!(meter.first.is_none());
}

/// One auto-reset timer per UI thread. Only short deadlines arm the high
/// resolution timer. No polling loop or global timeBeginPeriod request.
pub struct Waiter {
    timer: Option<HANDLE>,
    armed: Option<Instant>,
}

impl Waiter {
    pub fn new() -> Self {
        let timer = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
            .or_else(|_| CreateWaitableTimerExW(None, PCWSTR::null(), 0, TIMER_ALL_ACCESS.0))
            .ok()
        };
        Self { timer, armed: None }
    }

    pub fn wait(&mut self, deadline: Instant) {
        let delta = deadline.saturating_duration_since(Instant::now());
        if delta.is_zero() {
            return;
        }
        let timeout = delta.as_micros().div_ceil(1000).min(330) as u32;
        unsafe {
            if let Some(h) = self.timer.filter(|_| delta <= Duration::from_millis(32)) {
                let relative = -(delta.as_nanos().div_ceil(100) as i64);
                if self.armed == Some(deadline)
                    || SetWaitableTimer(h, &relative, 0, None, None, false).is_ok()
                {
                    self.armed = Some(deadline);
                    let event = MsgWaitForMultipleObjectsEx(
                        Some(std::slice::from_ref(&h)),
                        timeout + 8,
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    );
                    // A queued message leaves the same deadline armed. Resuming
                    // the wait must not shift it forward on every mouse move.
                    if event.0 != 1 {
                        self.armed = None;
                    }
                    if event != WAIT_FAILED {
                        return;
                    }
                }
            }
            MsgWaitForMultipleObjectsEx(None, timeout, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }
}

impl Drop for Waiter {
    fn drop(&mut self) {
        if let Some(h) = self.timer.take() {
            unsafe {
                let _ = CloseHandle(h);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn auto_uses_the_selected_monitor_and_explicit_rates_override_it() {
        assert_eq!(rate("Auto", 0), 60);
        assert_eq!(rate("Auto", 60), 60);
        assert_eq!(rate("Auto", 144), 144);
        assert_eq!(rate("Auto", u32::MAX), 240);
        assert_eq!(rate("120", 60), 120);
        assert_eq!(rate("60", 144), 60);
        assert_eq!(rate("", 60), 120);
        assert_eq!(crate::config::defaults()["frameRate"], "120");
    }
    #[test]
    fn jitter_never_accumulates_and_mouse_input_cannot_overschedule() {
        let origin = Instant::now();
        for hz in [60, 120, 144, 240] {
            let mut clock = Clock::new(origin, hz);
            for n in 0..hz {
                let now = origin + period(hz) * n + Duration::from_micros((n % 5) as u64 * 190);
                assert!(clock.due(now));
                clock.begin(now, n != 0);
                assert!(!clock.due(now + Duration::from_millis(3)));
            }
            assert!(
                clock
                    .deadline()
                    .duration_since(origin)
                    .abs_diff(Duration::from_secs(1))
                    < Duration::from_micros(1)
            );
        }
    }
    #[test]
    fn wake_after_a_pause_discards_backlog_and_respects_new_refresh() {
        let origin = Instant::now();
        let mut clock = Clock::new(origin, 60);
        clock.begin(origin, false);
        let after_pause = origin + Duration::from_secs(30);
        clock.set_rate(after_pause, 120);
        assert!(clock.due(after_pause));
        assert!((clock.begin(after_pause, false) - 1. / 120.).abs() < 1e-6);
        assert_eq!(clock.deadline(), after_pause + period(120));
        let late = after_pause + Duration::from_millis(50);
        assert!((clock.begin(late, true) - 0.05).abs() < 1e-6);
        assert_eq!(clock.deadline(), late + period(120));
    }
}
