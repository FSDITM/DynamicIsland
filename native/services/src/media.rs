use super::*;
use windows::{
    core::{IInspectable, Result},
    Foundation::{EventHandler, TypedEventHandler},
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Storage::Streams::{DataReader, IRandomAccessStreamReference},
    System::Power::{BatteryStatus, PowerManager},
};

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
    choose(&[], "", "").is_none()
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
            s.MediaPropertiesChanged(&handler!(tx, Cmd::Data)).ok(),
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
        let mut player = Player::default();
        let mut cmd = Cmd::Refresh;
        let mut retries = 0;
        'events: while !h.stopped() {
            // Накопившиеся события сводим к одному refresh, команды выполняем все.
            let batch: Vec<Cmd> = std::iter::once(cmd)
                .chain(rx.try_iter().take(256))
                .collect();
            if batch.iter().any(|c| matches!(c, Cmd::Stop)) {
                break;
            }
            if batch.iter().any(|c| matches!(c, Cmd::Refresh)) {
                if let Ok(list) = m.GetSessions() {
                    player.subscribed = list
                        .into_iter()
                        .map(|s| Subscription::new(s, &tx))
                        .collect()
                }
            }
            for cmd in batch {
                match cmd {
                    Cmd::Stop => break 'events,
                    Cmd::Action("power", _) => power(&h),
                    Cmd::Action(name, v) => {
                        if let Some(s) = &player.selected {
                            let (start, dur) = {
                                let st = h.state.lock().unwrap();
                                (st.start, st.duration)
                            };
                            // Starting a transport command is enough. Waiting for
                            // the WinRT operation here stalls this worker while a
                            // player changes tracks, so the subsequent media event
                            // cannot refresh the island promptly.
                            let _ = match name {
                                "next" => s.TrySkipNextAsync().map(|_| ()),
                                "prev" => s.TrySkipPreviousAsync().map(|_| ()),
                                "seek" => s
                                    .TryChangePlaybackPositionAsync(start.saturating_add(
                                        (v.clamp(0., 1.) as f64 * dur as f64 * 1e7) as i64,
                                    ))
                                    .map(|_| ()),
                                _ => s.TryTogglePlayPauseAsync().map(|_| ()),
                            };
                        }
                    }
                    _ => (),
                }
            }
            let wait = if player.refresh(&h, &m, &lyrics).is_err() {
                retries = u32::saturating_add(retries, 1);
                (retries <= 3).then(|| Duration::from_millis(450 << (retries - 1)))
            } else {
                retries = 0;
                player
                    .retry_art
                    .then(|| player.art_at.saturating_duration_since(Instant::now()))
            };
            cmd = match wait {
                Some(wait) => rx.recv_timeout(wait).unwrap_or(Cmd::Data),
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
struct Player {
    subscribed: Vec<Subscription>,
    selected: Option<Session>,
    last: String,
    track: (String, String, String),
    retry_art: bool,
    attempts: u8,
    // Срок следующей попытки: события плеера попытки не расходуют.
    art_at: Instant,
    previous_art: Option<Arc<Image>>,
}
impl Default for Player {
    fn default() -> Self {
        Self {
            subscribed: Vec::new(),
            selected: None,
            last: String::new(),
            track: Default::default(),
            retry_art: false,
            attempts: 0,
            art_at: Instant::now(),
            previous_art: None,
        }
    }
}
impl Player {
    fn refresh(&mut self, h: &Shared, m: &Manager, lyrics: &Tx) -> Result<()> {
        let current = m
            .GetCurrentSession()
            .and_then(|s| s.SourceAppUserModelId())
            .unwrap_or_default()
            .to_string();
        let facts = self
            .subscribed
            .iter()
            .map(|s| {
                Facts::read(&s.session).unwrap_or_else(|_| Facts {
                    id: String::new(),
                    status: Status::Closed,
                    weight: 0,
                })
            })
            .collect::<Vec<_>>();
        let Some(i) = choose(&facts, &current, &self.last) else {
            self.selected = None;
            self.track = Default::default();
            self.retry_art = false;
            h.update(|s| {
                s.title.clear();
                s.artist.clear();
                s.playing = false;
                s.can_seek = false;
                s.art = None;
                s.lines = Default::default();
                s.base = 0.;
                s.duration = 0.;
            });
            return Ok(());
        };
        let f = &facts[i];
        let session = &self.subscribed[i].session;
        self.selected = None;
        let playing = f.status == Status::Playing;
        if playing {
            self.last = f.id.clone();
        }
        let props = session.TryGetMediaPropertiesAsync()?.join()?;
        let title = props.Title()?.to_string();
        let artist = props.Artist()?.to_string();
        let track = (f.id.clone(), title, artist);
        let changed = self.track != track;
        if changed {
            self.track = track;
            self.attempts = 0;
            self.retry_art = true;
            self.art_at = Instant::now();
        }
        let mut start = 0;
        let (position, duration) = if let Ok(t) = session.GetTimelineProperties() {
            start = t.StartTime()?.Duration;
            let now = chrono::Utc::now().timestamp_millis() as f64 / 1000. + 11644473600.;
            let age = now - t.LastUpdatedTime()?.UniversalTime as f64 / 1e7;
            timeline(
                start as f64 / 1e7,
                t.EndTime()?.Duration as f64 / 1e7,
                t.Position()?.Duration as f64 / 1e7,
                age,
                playing,
            )
        } else {
            (0., 0.)
        };
        self.selected = Some(session.clone());
        let resumed = playing && !h.state.lock().unwrap().playing;
        let mut old_duration = 0.;
        h.update(|s| {
            old_duration = s.duration;
            if changed {
                s.title = self.track.1.clone();
                s.artist = self.track.2.clone();
                if let Some(art) = s.art.take() {
                    self.previous_art = Some(art);
                }
                s.lines = Default::default()
            }
            s.start = start;
            s.duration = duration;
            s.base = position;
            s.stamp = Some(Instant::now());
            s.playing = playing;
            s.can_seek = f.weight >= 4;
        });
        let new_duration = duration as u32 > 0 && duration as u32 != old_duration as u32;
        if playing && (resumed || changed || new_duration) {
            let _ = lyrics.send(Cmd::Data);
        }
        if self.retry_art && Instant::now() >= self.art_at {
            const DELAYS: [u64; 6] = [450, 900, 1800, 3500, 6000, 6000];
            self.art_at =
                Instant::now() + Duration::from_millis(DELAYS[usize::from(self.attempts.min(5))]);
            self.attempts += 1;
            let art = props.Thumbnail().ok().and_then(read_image);
            let stale = art.as_ref().is_some_and(|im| {
                self.previous_art
                    .as_ref()
                    .is_some_and(|old| old.bgra == im.bgra)
            });
            self.retry_art = (art.is_none() || stale) && self.attempts < 6;
            // Картинку прошлого трека не берём сразу; у альбома она общая, поэтому
            // со второй попытки показываем, но продолжаем ждать новую.
            if art.is_some() && (!stale || self.attempts > 1) {
                h.update(|s| s.art = art);
            }
        }
        Ok(())
    }
}
