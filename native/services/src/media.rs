use super::*;
use windows::{
    core::{IInspectable, Result},
    Foundation::{EventHandler, TypedEventHandler},
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as Properties,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Storage::Streams::{DataReader, IRandomAccessStreamReference},
    System::Power::{BatteryStatus, PowerManager},
};

mod playback;
pub use playback::track_change_frames;
use playback::{Playback, Track};

#[derive(Clone)]
struct Facts {
    id: String,
    status: Status,
    weight: u8,
}
impl Facts {
    fn read(s: &Session) -> Result<Self> {
        let p = s.GetPlaybackInfo()?;
        let c = p.Controls()?;
        Ok(Self {
            id: s.SourceAppUserModelId()?.to_string(),
            status: p.PlaybackStatus()?,
            weight: 4 * c.IsPlaybackPositionEnabled()? as u8
                + 2 * c.IsNextEnabled()? as u8
                + c.IsPauseEnabled()? as u8,
        })
    }
}
fn choose(items: &[Facts], current: &str, last: &str) -> Option<usize> {
    items
        .iter()
        .enumerate()
        .max_by_key(|(i, f)| {
            let rank = match f.status {
                Status::Playing => 30 + u8::from(f.id == current),
                Status::Stopped | Status::Closed => u8::from(f.id == current),
                _ if f.id == last && !last.is_empty() => 20,
                _ => 10 + f.weight,
            };
            (rank, std::cmp::Reverse(*i))
        })
        .map(|(i, _)| i)
}
fn timeline(start: f64, end: f64, pos: f64, age: f64, playing: bool) -> (f32, f32) {
    let len = (end - start).max(0.);
    let mut p = (pos - start
        + if playing && (0.0..3600.).contains(&age) {
            age
        } else {
            0.
        })
    .max(0.);
    if len > 0. {
        p = p.min(len)
    }
    (p as f32, len as f32)
}
pub fn mediatest() -> bool {
    let player = |id: &str, status| Facts {
        id: id.to_owned(),
        status,
        weight: 7,
    };
    let clip = |id: &str, status| Facts {
        id: id.to_owned(),
        status,
        weight: 0,
    };
    let (p, a, s) = (Status::Playing, Status::Paused, Status::Stopped);
    let cases = [
        (vec![clip("t", s), player("c", a)], "t", "c", 1),
        (vec![clip("t", s), player("c", a)], "t", "", 1),
        (vec![clip("t", p), player("c", a)], "t", "c", 0),
        (vec![clip("t", a), player("c", a)], "t", "c", 1),
        (vec![clip("t", a), player("c", a)], "c", "t", 0),
        (vec![clip("t", p), player("c", p)], "c", "t", 1),
        (vec![clip("t", s), player("c", s)], "c", "t", 1),
        (vec![clip("t", a)], "t", "t", 0),
        (vec![clip("t", a), player("c", p)], "t", "t", 1),
        (vec![clip("t", s), clip("d", s), player("c", a)], "d", "", 2),
    ];
    let positions = [
        (0., 97.8, 0.37, 8.8, true, 9.17),
        (0., 100., 30., 60., false, 30.),
        (0., 200., 42., 0., true, 42.),
        (0., 0., 0., 13431627323., true, 0.),
        (0., 100., 95., 30., true, 100.),
        (60., 160., 75., 0., true, 15.),
        (0., 100., 10., -5., true, 10.),
    ];
    playback::switch_test()
        && choose(&[], "", "").is_none()
        && cases.iter().all(|(f, c, l, n)| choose(f, c, l) == Some(*n))
        && positions
            .into_iter()
            .all(|(a, b, c, d, e, t)| (timeline(a, b, c, d, e).0 - t).abs() < 0.05)
}
#[test]
fn policy_and_time() {
    assert!(mediatest())
}

pub(super) fn decode(bytes: &[u8]) -> Option<Arc<Image>> {
    if bytes.len() > 8 * 1024 * 1024 {
        return None;
    }
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut lim = image::Limits::default();
    lim.max_image_width = Some(4096);
    lim.max_image_height = Some(4096);
    lim.max_alloc = Some(64 * 1024 * 1024);
    reader.limits(lim);
    let mut im = reader.decode().ok()?;
    if im.width() > 384 || im.height() > 384 {
        im = im.thumbnail(384, 384)
    }
    let (width, height) = (im.width(), im.height());
    let mut bgra = im.into_rgba8().into_raw();
    for px in bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
        let alpha = px[3] as u16;
        for ch in &mut px[..3] {
            *ch = ((*ch as u16 * alpha + 127) / 255) as u8;
        }
    }
    Some(Arc::new(Image {
        width,
        height,
        bgra,
    }))
}
pub(super) fn read_image(reference: IRandomAccessStreamReference) -> Option<Arc<Image>> {
    let s = reference.OpenReadAsync().ok()?.join().ok()?;
    let len = s.Size().ok()?;
    if !(32..=8 * 1024 * 1024).contains(&len) {
        return None;
    }
    let r = DataReader::CreateDataReader(&s.GetInputStreamAt(0).ok()?).ok()?;
    if r.LoadAsync(len as u32).ok()?.join().ok()? != len as u32 {
        return None;
    }
    let mut bytes = vec![0; len as usize];
    r.ReadBytes(&mut bytes).ok()?;
    decode(&bytes)
}
struct Subscription {
    session: Session,
    tokens: [Option<i64>; 3],
}
macro_rules! handler {
    ($tx:expr,$cmd:expr) => {{
        let tx = $tx.clone();
        TypedEventHandler::new(move |_, _| {
            let _ = tx.send($cmd);
            Ok(())
        })
    }};
}
impl Subscription {
    fn new(s: Session, tx: &Tx) -> Self {
        let tokens = [
            s.PlaybackInfoChanged(&handler!(tx, Cmd::Data)).ok(),
            s.TimelinePropertiesChanged(&handler!(tx, Cmd::Data)).ok(),
            s.MediaPropertiesChanged(&handler!(tx, Cmd::Action("metadata", 0.)))
                .ok(),
        ];
        Self { session: s, tokens }
    }
}
impl Drop for Subscription {
    fn drop(&mut self) {
        let s = &self.session;
        if let Some(t) = self.tokens[0] {
            let _ = s.RemovePlaybackInfoChanged(t);
        }
        if let Some(t) = self.tokens[1] {
            let _ = s.RemoveTimelinePropertiesChanged(t);
        }
        if let Some(t) = self.tokens[2] {
            let _ = s.RemoveMediaPropertiesChanged(t);
        }
    }
}
fn power(h: &Shared) {
    let status = PowerManager::BatteryStatus().unwrap_or(BatteryStatus::NotPresent);
    let battery = PowerManager::RemainingChargePercent()
        .ok()
        .filter(|n| status != BatteryStatus::NotPresent && (0..=100).contains(n))
        .map(|n| n as u8);
    h.update(|s| {
        s.battery = battery;
        s.charging = status == BatteryStatus::Charging;
    });
}
pub(super) fn run(h: Hub, rx: Rx, tx: Tx, lyrics: Tx) {
    let power_tx = tx.clone();
    let power_cb = EventHandler::<IInspectable>::new(move |_, _| {
        let _ = power_tx.send(Cmd::Action("power", 0.));
        Ok(())
    });
    let b = PowerManager::BatteryStatusChanged(&power_cb);
    let c = PowerManager::RemainingChargePercentChanged(&power_cb);
    let d = PowerManager::PowerSupplyStatusChanged(&power_cb);
    power(&h);
    let manager = Manager::RequestAsync().and_then(|op| op.join());
    if let Ok(m) = manager {
        let cur = m.CurrentSessionChanged(&handler!(tx, Cmd::Refresh));
        let sessions = m.SessionsChanged(&handler!(tx, Cmd::Refresh));
        let mut player = Player::new(tx.clone(), lyrics);
        let mut cmd = Cmd::Refresh;
        'events: while !h.stopped() {
            let mut refresh = false;
            let mut data = false;
            let mut metadata = false;
            let mut replies = Vec::new();
            for c in std::iter::once(cmd).chain(rx.try_iter().take(256)) {
                match c {
                    Cmd::Stop => break 'events,
                    Cmd::Refresh => refresh = true,
                    Cmd::Data => data = true,
                    Cmd::Media(reply) => replies.push(*reply),
                    Cmd::Action("power", _) => power(&h),
                    Cmd::Action("metadata", _) => metadata = true,
                    Cmd::Action(name, v) => {
                        player.command(&h, name, v);
                        data = true;
                    }
                }
            }
            let now = Instant::now();
            let due = player.deadline().is_some_and(|at| at <= now);
            if refresh || metadata {
                player.invalidate();
            }
            for reply in replies {
                player.receive(&h, reply, now);
            }
            if player.timeout.is_some_and(|at| at <= now) {
                player.invalidate();
                player.publish(&h, None, now);
            }
            if player.cover.clear_at.is_some_and(|at| at <= now) {
                player.cover.clear_at = None;
                h.update(|s| s.art = None);
            }
            if refresh || data || metadata || due {
                player.request(
                    &h,
                    &m,
                    refresh || player.playback.retry_at.is_some_and(|at| at <= now),
                    metadata,
                );
            }
            cmd = match player.deadline() {
                Some(at) => rx
                    .recv_timeout(at.saturating_duration_since(Instant::now()))
                    .unwrap_or(Cmd::Data),
                None => rx.recv().unwrap_or(Cmd::Stop),
            };
        }
        if let Ok(t) = cur {
            let _ = m.RemoveCurrentSessionChanged(t);
        }
        if let Ok(t) = sessions {
            let _ = m.RemoveSessionsChanged(t);
        }
    } else {
        while let Ok(cmd) = rx.recv() {
            match cmd {
                Cmd::Stop => break,
                Cmd::Action("power", _) => power(&h),
                _ => (),
            }
        }
    }
    if let Ok(t) = b {
        let _ = PowerManager::RemoveBatteryStatusChanged(t);
    }
    if let Ok(t) = c {
        let _ = PowerManager::RemoveRemainingChargePercentChanged(t);
    }
    if let Ok(t) = d {
        let _ = PowerManager::RemovePowerSupplyStatusChanged(t);
    }
}

pub(super) enum Reply {
    Properties(u64, Session, Option<Properties>),
    Art(u64, Option<Arc<Image>>),
}

struct CoverJob {
    revision: u64,
    props: Properties,
}

#[derive(Default)]
struct Cover {
    pending: bool,
    retry_at: Option<Instant>,
    clear_at: Option<Instant>,
    attempts: usize,
}

fn artwork_worker(tx: Tx) -> Sender<CoverJob> {
    let (send, jobs) = mpsc::channel::<CoverJob>();
    std::thread::Builder::new()
        .name("media-art".into())
        .spawn(move || {
            let init = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
            while let Ok(job) = jobs.recv() {
                // Skip superseded covers after a burst of next/previous commands.
                let latest = jobs.try_iter().last().unwrap_or(job);
                let image = latest.props.Thumbnail().ok().and_then(read_image);
                if tx
                    .send(Cmd::Media(Box::new(Reply::Art(latest.revision, image))))
                    .is_err()
                {
                    break;
                }
            }
            if init {
                unsafe { RoUninitialize() }
            }
        })
        .expect("Не удалось создать поток обложек");
    send
}

struct Player {
    subscribed: Vec<Subscription>,
    selected: Option<Session>,
    playback: Playback,
    tx: Tx,
    lyrics: Tx,
    covers: Sender<CoverJob>,
    cover: Cover,
    request_id: u64,
    timeout: Option<Instant>,
    queued: bool,
    // Clicks in the small gap when the app recreates its GSMTC session.
    deferred: VecDeque<(&'static str, Instant)>,
    last: String,
}

impl Player {
    fn new(tx: Tx, lyrics: Tx) -> Self {
        Self {
            subscribed: Vec::new(),
            selected: None,
            playback: Playback::default(),
            covers: artwork_worker(tx.clone()),
            cover: Cover::default(),
            tx,
            lyrics,
            request_id: 0,
            timeout: None,
            queued: false,
            deferred: VecDeque::new(),
            last: String::new(),
        }
    }

    fn deadline(&self) -> Option<Instant> {
        let read = self.timeout.or_else(|| {
            [self.playback.retry_at, self.cover.retry_at]
                .into_iter()
                .flatten()
                .min()
        });
        [read, self.cover.clear_at].into_iter().flatten().min()
    }

    fn invalidate(&mut self) {
        self.request_id += 1;
        self.timeout = None;
        self.queued = false;
    }

    fn command(&mut self, h: &Shared, name: &'static str, amount: f32) {
        let now = Instant::now();
        self.invalidate();
        self.playback.action(name, now);
        let sent = self
            .selected
            .as_ref()
            .is_some_and(|s| self.send(h, s, name, amount));
        if !sent && matches!(name, "next" | "prev") && !self.playback.source.is_empty() {
            self.deferred
                .push_back((name, now + Duration::from_millis(900)));
        }
    }

    fn send(&self, h: &Shared, s: &Session, name: &'static str, amount: f32) -> bool {
        let op =
            match name {
                "next" => s.TrySkipNextAsync(),
                "prev" => s.TrySkipPreviousAsync(),
                "seek" => {
                    let (start, duration) = {
                        let state = h.state.lock().unwrap();
                        (state.start, state.duration)
                    };
                    s.TryChangePlaybackPositionAsync(start.saturating_add(
                        (amount.clamp(0., 1.) as f64 * duration as f64 * 1e7) as i64,
                    ))
                }
                _ => s.TryTogglePlayPauseAsync(),
            };
        let Ok(op) = op else {
            return false;
        };
        let tx = self.tx.clone();
        let _ = op.when(move |_| {
            let _ = tx.send(Cmd::Data);
        });
        true
    }

    fn scan(&mut self, manager: &Manager) -> Result<()> {
        let sessions = manager.GetSessions()?;
        let mut old = std::mem::take(&mut self.subscribed);
        self.subscribed = sessions
            .into_iter()
            .map(|session| {
                if let Some(i) = old.iter().position(|s| s.session == session) {
                    old.swap_remove(i)
                } else {
                    Subscription::new(session, &self.tx)
                }
            })
            .collect();
        Ok(())
    }

    fn request(&mut self, h: &Shared, m: &Manager, scan: bool, metadata: bool) {
        if self.timeout.is_some() {
            self.queued = true;
            return;
        }
        let now = Instant::now();
        if scan && self.scan(m).is_err() {
            self.selected = None;
            self.publish(h, None, now);
            return;
        }
        let current = m
            .GetCurrentSession()
            .and_then(|s| s.SourceAppUserModelId())
            .unwrap_or_default()
            .to_string();
        let facts: Vec<_> = self
            .subscribed
            .iter()
            .map(|s| {
                Facts::read(&s.session).unwrap_or_else(|_| Facts {
                    id: String::new(),
                    status: Status::Closed,
                    weight: 0,
                })
            })
            .collect();
        let Some(i) = choose(&facts, &current, &self.last) else {
            self.selected = None;
            self.publish(h, None, now);
            return;
        };
        let session = self.subscribed[i].session.clone();
        if matches!(
            facts[i].status,
            Status::Closed | Status::Stopped | Status::Changing | Status::Opened
        ) {
            self.selected = None;
            self.publish(h, None, now);
            return;
        }
        if facts[i].id == self.playback.source {
            self.selected = Some(session.clone());
            while let Some(&(name, expires)) = self.deferred.front() {
                if now < expires && !self.send(h, &session, name, 0.) {
                    break;
                }
                self.deferred.pop_front();
            }
        } else {
            self.selected = None;
        }
        self.request_id += 1;
        let id = self.request_id;
        self.timeout = Some(now + Duration::from_millis(650));
        if metadata && !self.cover.pending {
            self.cover.retry_at = Some(now);
            self.cover.attempts = 0;
        }
        let tx = self.tx.clone();
        let started = session.TryGetMediaPropertiesAsync().and_then(|op| {
            op.when(move |result| {
                let _ = tx.send(Cmd::Media(Box::new(Reply::Properties(
                    id,
                    session,
                    result.ok(),
                ))));
            })
        });
        if started.is_err() {
            self.invalidate();
            self.publish(h, None, now);
        }
    }

    fn receive(&mut self, h: &Shared, reply: Reply, now: Instant) {
        match reply {
            Reply::Properties(id, session, props)
                if id == self.request_id && self.timeout.is_some() =>
            {
                self.timeout = None;
                if std::mem::take(&mut self.queued) {
                    let _ = self.tx.send(Cmd::Data);
                }
                let track = props.as_ref().and_then(|p| track_info(&session, p).ok());
                let same = track
                    .as_ref()
                    .is_some_and(|t| t.source == self.playback.source);
                if !self.publish(h, track, now) || self.playback.source.is_empty() {
                    return;
                }
                if !same {
                    self.deferred.clear();
                }
                self.selected = Some(session);
                if let Some(props) = props {
                    if !self.cover.pending && self.cover.retry_at.is_some_and(|at| now >= at) {
                        let revision = self.playback.revision;
                        self.cover.retry_at = None;
                        self.cover.pending = self.covers.send(CoverJob { revision, props }).is_ok();
                    }
                }
            }
            Reply::Art(revision, image) if revision == self.playback.revision => {
                self.cover.pending = false;
                let old = h.state.lock().unwrap().art.clone();
                let same = image.as_ref().zip(old.as_ref()).is_some_and(|(a, b)| {
                    a.width == b.width && a.height == b.height && a.bgra == b.bgra
                });
                let missing = image.is_none();
                if !missing {
                    self.cover.clear_at = None;
                    if !same {
                        h.update(|s| s.art = image);
                    }
                }
                let delays = [55, 125, 250, 500, 1000];
                if (missing || same) && self.cover.attempts < delays.len() {
                    self.cover.retry_at =
                        Some(now + Duration::from_millis(delays[self.cover.attempts]));
                    self.cover.attempts += 1;
                }
            }
            _ => {}
        }
    }

    fn publish(&mut self, h: &Shared, track: Option<Track>, now: Instant) -> bool {
        let mut state = h.state.lock().unwrap();
        let old_rev = self.playback.revision;
        let resumed = !state.playing;
        let duration = state.duration as u32;
        if !self.playback.apply(&mut state, track, now) {
            // Never keep a past artwork deadline spinning through a GSMTC outage.
            if self.cover.retry_at.is_some_and(|at| at <= now) {
                self.cover.retry_at = self.playback.retry_at;
            }
            return false;
        }
        let changed = self.playback.revision != old_rev;
        if changed {
            self.cover = Cover::default();
            if self.playback.source.is_empty() {
                self.selected = None;
                self.deferred.clear();
                self.last.clear();
            } else {
                self.cover.retry_at = Some(now);
                self.cover.clear_at = state
                    .art
                    .is_some()
                    .then_some(now + Duration::from_millis(700));
            }
        }
        if state.playing {
            self.last.clone_from(&self.playback.source);
            if resumed
                || changed
                || (state.duration as u32 > 0 && state.duration as u32 != duration)
            {
                let _ = self.lyrics.send(Cmd::Data);
            }
        }
        drop(state);
        h.notify();
        true
    }
}

fn track_info(session: &Session, props: &Properties) -> Result<Track> {
    let f = Facts::read(session)?;
    let timing = || -> Result<_> {
        let t = session.GetTimelineProperties()?;
        let start = t.StartTime()?.Duration;
        let now = chrono::Utc::now().timestamp_millis() as f64 / 1000. + 11644473600.;
        let age = now - t.LastUpdatedTime()?.UniversalTime as f64 / 1e7;
        let (position, duration) = timeline(
            start as f64 / 1e7,
            t.EndTime()?.Duration as f64 / 1e7,
            t.Position()?.Duration as f64 / 1e7,
            age,
            f.status == Status::Playing,
        );
        Ok((start, position, duration))
    };
    Ok(Track {
        source: f.id,
        title: props.Title()?.to_string(),
        artist: props.Artist()?.to_string(),
        status: f.status,
        can_seek: f.weight >= 4,
        time: timing().ok(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    mod transport;

    fn hub() -> Shared {
        Shared {
            settings: Mutex::new(serde_json::json!({})),
            state: Mutex::default(),
            cards: Mutex::default(),
            wake: Box::new(|| {}),
            quit: AtomicBool::new(false),
            banners: Mutex::new(false),
        }
    }

    fn track(title: &str) -> Option<Track> {
        Some(Track {
            source: "music".into(),
            title: title.into(),
            artist: "artist".into(),
            status: Status::Playing,
            can_seek: true,
            time: Some((0, 0., 160.)),
        })
    }

    fn art(color: u8) -> Arc<Image> {
        Arc::new(Image {
            width: 1,
            height: 1,
            bgra: vec![0, color, 0, 255],
        })
    }

    #[test]
    fn late_art_cannot_replace_the_latest_cover_even_after_a_b_a() {
        let h = hub();
        let now = Instant::now();
        let mut p = Player::new(mpsc::channel().0, mpsc::channel().0);
        p.publish(&h, track("A"), now);
        let first = p.playback.revision;
        p.receive(&h, Reply::Art(first, Some(art(10))), now);
        p.publish(&h, track("B"), now);
        let second = p.playback.revision;
        assert_eq!(h.state.lock().unwrap().title, "B");
        assert_eq!(h.state.lock().unwrap().art.as_ref().unwrap().bgra[1], 10);
        p.publish(&h, track("A"), now);
        let third = p.playback.revision;
        p.receive(&h, Reply::Art(third, Some(art(30))), now);
        p.receive(&h, Reply::Art(first, Some(art(11))), now);
        p.receive(&h, Reply::Art(second, Some(art(20))), now);
        assert_eq!(h.state.lock().unwrap().art.as_ref().unwrap().bgra[1], 30);
        assert!(p.cover.clear_at.is_none());
        p.publish(&h, None, now);
        p.publish(&h, None, now + Duration::from_secs(3));
        p.receive(&h, Reply::Art(third, Some(art(31))), now);
        assert!(h.state.lock().unwrap().art.is_none());
        assert!(p.deadline().is_none());
    }

    #[test]
    fn commands_while_disconnected_do_not_hold_the_service_or_target_another_app() {
        let h = hub();
        let mut p = Player::new(mpsc::channel().0, mpsc::channel().0);
        p.publish(&h, track("A"), Instant::now());
        p.command(&h, "next", 0.);
        p.command(&h, "prev", 0.);
        assert_eq!(p.deferred.len(), 2);
        let now = Instant::now();
        let mut other = track("other").unwrap();
        other.source = "browser".into();
        other.status = Status::Paused;
        assert!(!p.publish(&h, Some(other), now));
        assert_eq!(h.state.lock().unwrap().title, "A");
        p.publish(&h, None, now + Duration::from_secs(3));
        assert!(p.deferred.is_empty());
    }

    #[test]
    #[ignore = "read-only check requiring an existing Windows music session with a cover"]
    fn current_session_metadata_and_art_recover_after_a_missing_list() {
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { RoUninitialize() }
            }
        }
        unsafe { RoInitialize(RO_INIT_MULTITHREADED).unwrap() };
        let _init = Apartment;
        let h = hub();
        let (tx, rx) = mpsc::channel();
        let mut p = Player::new(tx, mpsc::channel().0);
        let m = Manager::RequestAsync().unwrap().join().unwrap();
        let mut elapsed = Vec::new();
        for round in 0..6 {
            if round > 0 {
                p.subscribed.clear();
                p.request(&h, &m, false, false);
                assert!(!h.state.lock().unwrap().title.is_empty());
                let when = p.deadline().unwrap();
                assert!(when <= Instant::now() + Duration::from_millis(100));
                std::thread::sleep(when.saturating_duration_since(Instant::now()));
            }
            let start = Instant::now();
            p.request(&h, &m, true, true);
            let mut metadata = false;
            loop {
                assert!(
                    start.elapsed() < Duration::from_secs(4),
                    "No cover or metadata"
                );
                if let Cmd::Media(reply) = rx.recv_timeout(Duration::from_secs(4)).unwrap() {
                    let is_properties = matches!(*reply, Reply::Properties(..));
                    p.receive(&h, *reply, Instant::now());
                    if is_properties && p.selected.is_some() && p.playback.retry_at.is_none() {
                        elapsed.push(start.elapsed().as_micros());
                        metadata = true;
                    }
                    if metadata && !p.cover.pending {
                        break;
                    }
                }
            }
            let state = h.state.lock().unwrap();
            assert!(!state.title.trim().is_empty() && state.art.is_some());
        }
        println!("Read-only session list + metadata in microseconds {elapsed:?}");
    }
}
