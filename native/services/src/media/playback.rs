//! A transient GSMTC gap is not a request to show the clock.
use super::{Duration, Instant, State, Status};

#[derive(Default, Debug)]
pub(super) struct Track {
    pub source: String,
    pub title: String,
    pub artist: String,
    pub status: Status,
    pub can_seek: bool,
    pub time: Option<(i64, f32, f32)>,
}

#[derive(Default)]
pub(super) struct Playback {
    pub source: String,
    pub revision: u64,
    missing_until: Option<Instant>,
    skip_until: Option<Instant>,
    pause_until: Option<Instant>,
    toggle_until: Option<Instant>,
    pub retry_at: Option<Instant>,
    retry: usize,
}

const GAP: Duration = Duration::from_millis(1800);
const SKIP: Duration = Duration::from_millis(2600);

impl Playback {
    pub fn action(&mut self, name: &str, now: Instant) {
        match name {
            "next" | "prev" => {
                self.skip_until = Some(now + SKIP);
                if self.missing_until.is_some() {
                    self.missing_until = self.skip_until;
                }
                self.toggle_until = None;
                self.pause_until = None;
            }
            "play" => {
                self.toggle_until = Some(now + Duration::from_millis(900));
                self.skip_until = None;
                self.pause_until = None;
            }
            _ => return,
        }
        self.retry = 0;
        self.retry_at = Some(now + Duration::from_millis(32));
    }

    fn schedule(&mut self, now: Instant, until: Instant) {
        let intervals = [32, 54, 90, 150, 220];
        if self.retry_at.is_none_or(|t| t <= now) {
            self.retry_at = Some((now + Duration::from_millis(intervals[self.retry])).min(until));
            self.retry = (self.retry + 1).min(intervals.len() - 1);
        }
    }

    /// Only media fields change. Weather, device state and volume can keep
    /// updating even when the provider temporarily disappears.
    pub fn apply(&mut self, state: &mut State, sample: Option<Track>, now: Instant) -> bool {
        let sample = sample.filter(|t| {
            // A partial response with the previous artist but no title would
            // switch Wide and Mini to the clock even if playback stays active.
            matches!(t.status, Status::Playing | Status::Paused)
                && (!t.title.trim().is_empty()
                    || (state.title.is_empty()
                        && (!t.artist.trim().is_empty() || t.status == Status::Playing)))
        });
        let Some(t) = sample else {
            let until = *self
                .missing_until
                .get_or_insert_with(|| (now + GAP).max(self.skip_until.unwrap_or(now)));
            if now < until {
                self.schedule(now, until);
                return false;
            }
            self.retry_at = None;
            if self.source.is_empty() {
                return false;
            }
            self.source.clear();
            self.revision += 1;
            self.skip_until = None;
            self.pause_until = None;
            self.toggle_until = None;
            state.playing = false;
            state.can_seek = false;
            state.title.clear();
            state.artist.clear();
            state.lines = Default::default();
            state.art = None;
            state.duration = 0.;
            state.base = 0.;
            state.stamp = None;
            state.start = 0;
            return true;
        };
        let same_source = self.source == t.source;
        let changed = !same_source || state.title != t.title || state.artist != t.artist;
        let mut playing = t.status == Status::Playing;
        let skip = self.skip_until.filter(|until| *until > now);
        // Another paused browser tab must not win while the music app reopens.
        if !same_source && !self.source.is_empty() && !playing && (state.playing || skip.is_some())
        {
            let until = *self.missing_until.get_or_insert(now + GAP);
            if now < until {
                self.schedule(now, until);
                return false;
            }
        }
        self.missing_until = None;
        let mut wait = None;
        if !playing && state.playing && same_source && !self.toggle_until.is_some_and(|u| now < u) {
            // Some players publish B as Paused before publishing Playing.
            // Let the new text through immediately without collapsing the pill.
            let until = *self
                .pause_until
                .get_or_insert_with(|| skip.unwrap_or(now + Duration::from_millis(360)));
            if now < until {
                playing = true;
                wait = Some(until);
            }
        } else {
            self.pause_until = None;
        }
        if changed || skip.is_none() {
            self.skip_until = None;
        } else {
            wait = skip;
        }
        if self.toggle_until.is_some_and(|u| now < u) && playing == state.playing {
            wait = self.toggle_until;
        } else {
            self.toggle_until = None;
        }
        if let Some(until) = wait {
            self.schedule(now, until);
            if !changed && playing == state.playing {
                return false;
            }
        } else {
            self.retry = 0;
            self.retry_at = None;
        }
        if changed {
            self.source = t.source;
            self.revision += 1;
            state.title = t.title;
            state.artist = t.artist;
            state.lines = Default::default();
            if !same_source {
                state.art = None;
            }
        }
        if let Some((start, position, duration)) = t.time.filter(|(_, _, d)| *d > 0.) {
            state.start = start;
            state.base = position;
            state.duration = duration;
            state.stamp = Some(now);
        } else if changed || state.playing != playing {
            state.base = if changed { 0. } else { state.position() };
            if !same_source {
                state.start = 0;
                state.duration = 0.;
            }
            state.stamp = Some(now);
        }
        state.can_seek = t.can_seek && state.duration > 0.;
        state.playing = playing;
        true
    }
}

fn song(title: &str, status: Status) -> Track {
    Track {
        source: "test".into(),
        title: title.into(),
        artist: if title.is_empty() {
            ""
        } else {
            "Тихий океан"
        }
        .into(),
        status,
        time: Some((0, 0., 180.)),
        can_seek: true,
    }
}

/// Run the same transition code as the live service for the offscreen renderer.
#[doc(hidden)]
pub fn track_change_frames() -> Vec<State> {
    let mut clock = Playback::default();
    let mut state = State::default();
    let start = Instant::now();
    let mut frames = Vec::new();
    for frame in 0..90 {
        let now = start + Duration::from_secs_f64(frame as f64 / 120.);
        if frame == 6 || frame == 56 {
            clock.action(if frame == 6 { "next" } else { "prev" }, now);
        }
        let input = match frame {
            0..=7 | 72.. => Some(song("Северное сияние", Status::Playing)),
            8..=12 => Some(song("Северное сияние", Status::Paused)),
            13..=19 => Some(song("", Status::Changing)),
            20..=30 | 56..=65 => None,
            31..=34 | 66..=71 => Some(song("", Status::Stopped)),
            35..=42 => Some(song("Отлив", Status::Paused)),
            _ => Some(song("Отлив", Status::Playing)),
        };
        clock.apply(&mut state, input, now);
        frames.push(state.clone());
    }
    frames
}

pub(super) fn switch_test() -> bool {
    track_change_frames().iter().enumerate().all(|(i, s)| {
        s.playing
            && s.title
                == if (35..72).contains(&i) {
                    "Отлив"
                } else {
                    "Северное сияние"
                }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn stopped_or_missing_for_real_expires_once_even_under_event_storms() {
        let start = Instant::now();
        let mut p = Playback::default();
        let mut s = State::default();
        s.temp = "+15°".into();
        p.apply(&mut s, Some(song("A", Status::Playing)), start);
        for ms in 0..1800 {
            let time = start + Duration::from_millis(ms);
            assert!(!p.apply(&mut s, None, time));
            assert_eq!(s.title, "A");
            assert!(s.playing && p.retry_at.is_some_and(|at| at > time));
        }
        assert!(p.apply(&mut s, None, start + GAP));
        assert!(s.title.is_empty() && s.artist.is_empty() && !s.playing);
        assert!(s.duration == 0. && s.stamp.is_none() && s.art.is_none());
        assert_eq!(s.temp, "+15°");
        assert!(!p.apply(&mut s, None, start + GAP));
        assert!(p.retry_at.is_none());
    }

    #[test]
    fn artist_only_update_does_not_collapse_wide_or_mini() {
        let now = Instant::now();
        let mut p = Playback::default();
        let mut s = State::default();
        p.apply(&mut s, Some(song("A", Status::Playing)), now);
        let mut partial = song("A", Status::Playing);
        partial.title.clear();
        assert!(!p.apply(&mut s, Some(partial), now));
        assert_eq!(s.title, "A");
        assert!(p.retry_at.is_some());
        p.apply(&mut s, Some(song("B", Status::Playing)), now);
        assert_eq!(s.title, "B");
        assert_eq!(p.retry_at, None);
    }

    #[test]
    fn external_skip_keeps_media_and_accepts_first_valid_new_title() {
        let now = Instant::now();
        let mut p = Playback::default();
        let mut s = State::default();
        p.apply(&mut s, Some(song("A", Status::Playing)), now);
        let art = Arc::new(super::super::Image {
            width: 1,
            height: 1,
            bgra: vec![0, 0, 0, 255],
        });
        s.art = Some(art.clone());
        s.lines = Arc::new(vec![(0., "A".into())]);
        for status in [
            Status::Paused,
            Status::Opened,
            Status::Changing,
            Status::Stopped,
            Status::Playing,
            Status::Closed,
        ] {
            p.apply(&mut s, Some(song("", status)), now);
            assert!(s.playing && s.title == "A" && s.duration > 0.);
            assert!(Arc::ptr_eq(s.art.as_ref().unwrap(), &art));
            assert!(!s.lines.is_empty());
        }
        let then = now + Duration::from_millis(84);
        assert!(p.apply(&mut s, Some(song("B", Status::Playing)), then));
        assert_eq!(s.title, "B");
        assert!(s.lines.is_empty() && p.retry_at.is_none());
        assert!(Arc::ptr_eq(s.art.as_ref().unwrap(), &art));
    }

    #[test]
    fn explicit_pause_is_instant_and_external_pause_settles_without_a_new_event() {
        for from_island in [true, false] {
            let start = Instant::now();
            let mut s = State::default();
            let mut p = Playback::default();
            p.apply(&mut s, Some(song("A", Status::Playing)), start);
            if from_island {
                p.action("play", start);
            }
            p.apply(&mut s, Some(song("A", Status::Paused)), start);
            assert_eq!(s.playing, !from_island);
            while let Some(at) = p.retry_at {
                assert!(at <= start + Duration::from_millis(360));
                p.apply(&mut s, Some(song("A", Status::Paused)), at);
            }
            assert!(!s.playing && s.title == "A");
        }
    }

    #[test]
    fn no_event_after_skip_is_rechecked_and_retry_budget_is_bounded() {
        let start = Instant::now();
        let mut s = State::default();
        let mut p = Playback::default();
        p.apply(&mut s, Some(song("A", Status::Playing)), start);
        p.action("next", start);
        p.apply(&mut s, Some(song("A", Status::Playing)), start);
        assert_eq!(p.retry_at, Some(start + Duration::from_millis(32)));
        let mut scans = 0;
        while let Some(at) = p.retry_at {
            scans += 1;
            assert!(scans < 20);
            p.apply(&mut s, Some(song("A", Status::Playing)), at);
        }
        assert_eq!(s.title, "A");
    }
}
