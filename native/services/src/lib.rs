//! Фоновые службы. Вызовы Windows, чтение файлов и HTTP выполняются вне отрисовки.
mod events;
mod load;
mod media;
mod notifications;
mod online;
mod system;
pub use media::{mediatest, track_change_frames};
pub use notifications::{request_notifications, restore_notifications};
use serde_json::Value;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

#[derive(Debug)]
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

#[derive(Clone, Default, Debug, PartialEq)]
pub struct HourWx {
    pub time: String,
    pub temp: i32,
    pub code: i32,
    pub precip: f32,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct DayWx {
    pub name: String,
    pub min: i32,
    pub max: i32,
    pub code: i32,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Wx {
    pub code: i32,
    pub is_day: bool,
    pub feels: i32,
    pub wind: f32,
    pub wind_dir: f32,
    pub humidity: f32,
    pub dew: i32,
    pub pressure_mmhg: f32,
    pub pressure_trend: i8,
    pub uv: f32,
    pub uv_tomorrow: f32,
    pub sunrise: String,
    pub sunset: String,
    pub sun_progress: f32,
    pub precip_day: f32,
    pub hourly: Vec<HourWx>,
    pub daily: Vec<DayWx>,
    pub hint: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum KeyChange {
    Language { code: String, name: String },
    Caps(bool),
}

#[derive(Clone, Default)]
pub struct State {
    pub title: String,
    pub artist: String,
    pub city: String,
    pub weather: String,
    pub vpn_info: String,
    pub chip: String,
    pub keyboard: Option<(Instant, KeyChange)>,
    pub caps_on: bool,
    pub playing: bool,
    pub can_seek: bool,
    pub charging: bool,
    pub dark: bool,
    pub vpn: bool,
    pub muted: bool,
    pub mic_muted: bool,
    pub battery: Option<u8>,
    pub wifi: Option<bool>,
    pub bluetooth: Option<bool>,
    pub volume: f32,
    pub volume_feedback: Option<Instant>,
    pub duration: f32,
    pub art: Option<Arc<Image>>,
    pub bt: Vec<String>,
    pub outputs: Vec<String>,
    pub inputs: Vec<String>,
    pub hours: Vec<String>,
    pub days: Vec<String>,
    pub temp: String,
    pub cpu: f32,
    pub ram: f32,
    pub wx: Option<Wx>,
    base: f32,
    stamp: Option<Instant>,
    start: i64,
    lines: Arc<Vec<(f32, String)>>,
    chips: BTreeMap<u8, String>,
}
impl State {
    pub fn position(&self) -> f32 {
        let elapsed = if self.playing {
            self.stamp
                .map(|t| t.elapsed().as_secs_f32())
                .unwrap_or_default()
        } else {
            0.
        };
        let p = (self.base + elapsed).max(0.);
        if self.duration > 0. {
            p.min(self.duration)
        } else {
            p
        }
    }
    pub fn lyric(&self) -> Option<(&str, f32, f32)> {
        let t = self.position() + 0.25;
        let n = self
            .lines
            .partition_point(|(at, _)| *at <= t)
            .checked_sub(1)?;
        let (at, text) = &self.lines[n];
        if text.is_empty() {
            return None;
        }
        let end = self.lines.get(n + 1).map(|p| p.0).unwrap_or(*at + 5.);
        Some((text, t - *at, (end - *at).clamp(0.8, 20.)))
    }

    /// Also schedule blank lines. They clear the previous caption even if
    /// the song has no running equalizer or moving progress bar.
    pub fn next_lyric(&self) -> Option<Instant> {
        if !self.playing {
            return None;
        }
        let stamp = self.stamp?;
        let t = self.position() + 0.25;
        let i = self.lines.partition_point(|(at, _)| *at <= t);
        let next = self.lines.get(i)?.0 - 0.25;
        if self.duration > 0. && next > self.duration {
            return None;
        }
        stamp.checked_add(Duration::try_from_secs_f32(next - self.base).ok()?)
    }
}

#[test]
fn lyric_deadline_clears_text_without_continuous_redraws() {
    let start = Instant::now();
    let mut media = State {
        playing: true,
        base: 10.,
        stamp: Some(start),
        lines: Arc::new(vec![(9., "Слова".into()), (16.25, String::new())]),
        ..Default::default()
    };
    assert_eq!(media.next_lyric(), Some(start + Duration::from_secs(6)));
    media.playing = false;
    assert!(media.next_lyric().is_none());
    media.playing = true;
    media.base = 17.;
    assert!(media.lyric().is_none() && media.next_lyric().is_none());
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum CardKind {
    #[default]
    Info,
    Vpn(bool),
    Message,
    Weather,
    Timer,
    Reminder,
    Download,
    Capture,
}

#[derive(Clone, Default)]
pub struct Card {
    pub kind: CardKind,
    pub title: String,
    pub subtitle: String,
    pub image: Option<Arc<Image>>,
    pub seconds: f32,
    pub file: Option<std::path::PathBuf>,
    pub click: Option<String>,
    pub buttons: Vec<(String, String)>,
}

struct Shared {
    settings: Mutex<Value>,
    state: Mutex<State>,
    cards: Mutex<VecDeque<Card>>,
    wake: Box<dyn Fn() + Send + Sync>,
    quit: AtomicBool,
    // true — баннеры возвращены для выхода, больше их не прятать.
    banners: Mutex<bool>,
}
type Hub = Arc<Shared>;
impl Shared {
    fn enabled(&self, k: &str) -> bool {
        self.settings.lock().unwrap()[k].as_bool().unwrap_or(true)
    }
    fn cfg(&self) -> Value {
        self.settings.lock().unwrap().clone()
    }
    fn stopped(&self) -> bool {
        self.quit.load(Ordering::Acquire)
    }
    fn notify(&self) {
        if !self.stopped() {
            (self.wake)()
        }
    }
    fn update(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.state.lock().unwrap());
        self.notify()
    }
    fn chip(&self, priority: u8, text: impl Into<String>) {
        let text = text.into();
        let mut state = self.state.lock().unwrap();
        if state.chips.get(&priority).map(String::as_str).unwrap_or("") == text {
            return;
        }
        if text.is_empty() {
            state.chips.remove(&priority);
        } else {
            state.chips.insert(priority, text);
        }
        state.chip = state
            .chips
            .values()
            .rev()
            .take(2)
            .cloned()
            .collect::<Vec<_>>()
            .join("  ");
        drop(state);
        self.notify()
    }
    fn post(&self, c: Card) {
        let mut queue = self.cards.lock().unwrap();
        if queue.len() >= 12 {
            queue.pop_front();
        }
        queue.push_back(c);
        drop(queue);
        self.notify()
    }
    fn card(&self, t: &str, s: &str, d: f32) {
        self.post(Card {
            title: t.into(),
            subtitle: s.into(),
            seconds: d,
            ..Default::default()
        })
    }
}
enum Cmd {
    Action(&'static str, f32),
    Refresh,
    Data,
    Media(Box<media::Reply>),
    Stop,
}
type Tx = Sender<Cmd>;
type Rx = Receiver<Cmd>;
pub struct Services {
    hub: Hub,
    media: Tx,
    controls: Tx,
    // Bluetooth, радио и VPN: долгие вызовы не должны задерживать громкость.
    radio: Tx,
    weather: Tx,
    other: Vec<Tx>,
    banners: Option<std::thread::JoinHandle<()>>,
}
fn worker(
    h: &Hub,
    name: &str,
    f: impl FnOnce(Hub, Rx, Tx) + Send + 'static,
) -> (Tx, std::thread::JoinHandle<()>) {
    let (tx, rx) = mpsc::channel();
    let self_tx = tx.clone();
    let hub = h.clone();
    let handle = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let init = unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_ok();
            f(hub, rx, self_tx);
            if init {
                unsafe { RoUninitialize() }
            }
        })
        .expect("Не удалось создать поток службы");
    (tx, handle)
}
impl Services {
    pub fn start(settings: Value, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let hub = Arc::new(Shared {
            settings: Mutex::new(settings),
            state: Mutex::default(),
            cards: Mutex::default(),
            wake: Box::new(wake),
            quit: AtomicBool::new(false),
            banners: Mutex::new(false),
        });
        let lyrics = worker(&hub, "lyrics", online::lyrics).0;
        let l = lyrics.clone();
        let media = worker(&hub, "media", move |h, r, t| media::run(h, r, t, l)).0;
        let controls = worker(&hub, "controls", system::controls).0;
        let radio = worker(&hub, "radio", system::radio).0;
        let weather = worker(&hub, "weather", online::weather).0;
        let (notify, banners) = worker(&hub, "notifications", notifications::run);
        let other = vec![
            lyrics,
            notify,
            worker(&hub, "vpn", system::vpn).0,
            worker(&hub, "events", events::run).0,
            worker(&hub, "obs", events::obs).0,
            worker(&hub, "load", load::run).0,
        ];
        Self {
            hub,
            media,
            controls,
            radio,
            weather,
            other,
            banners: Some(banners),
        }
    }
    pub fn configure(&self, settings: Value) {
        let mut prev = self.hub.settings.lock().unwrap();
        if *prev == settings {
            return;
        }
        let weather = ["weatherCity", "fahrenheit", "rainWarning", "weatherInPill"]
            .iter()
            .any(|k| prev[*k] != settings[*k]);
        let devices = ["volumeDevice", "micDevice"]
            .iter()
            .any(|k| prev[*k] != settings[*k]);
        *prev = settings;
        drop(prev);
        if weather {
            let _ = self.weather.send(Cmd::Refresh);
        }
        if devices {
            let _ = self.controls.send(Cmd::Refresh);
        }
        for t in &self.other {
            let _ = t.send(Cmd::Refresh);
        }
    }
    pub fn action(&self, name: &str, amount: f32) {
        if !amount.is_finite() {
            return;
        }
        let (target, k) = match name {
            "play" => (&self.media, "play"),
            "next" => (&self.media, "next"),
            "prev" => (&self.media, "prev"),
            "seek" => (&self.media, "seek"),
            "weather" => (&self.weather, "weather"),
            "volume" => (&self.controls, "volume"),
            "wheel" => (&self.controls, "wheel"),
            "mic" => (&self.controls, "mic"),
            "mute" => (&self.controls, "mute"),
            "wifi" => (&self.radio, "wifi"),
            "bluetooth" => (&self.radio, "bluetooth"),
            "theme" => (&self.controls, "theme"),
            "vpn" => (&self.radio, "vpn"),
            "lock" => (&self.controls, "lock"),
            "sleep" => (&self.controls, "sleep"),
            "restart" => (&self.controls, "restart"),
            "shutdown" => (&self.controls, "shutdown"),
            "controls" => {
                let _ = self.radio.send(Cmd::Action("controls", amount));
                (&self.controls, "controls")
            }
            _ => return,
        };
        let _ = target.send(Cmd::Action(k, amount));
    }
    /// Перечитывает тему, громкость, микрофон и радио; не блокирует.
    pub fn refresh_system(&self) {
        for t in [&self.controls, &self.radio] {
            let _ = t.send(Cmd::Action("sync", 0.));
        }
    }
    /// Возвращает баннеры из вызывающего потока; после этого они больше не скрываются.
    pub fn restore_banners_now(&self) {
        notifications::restore_banners(&self.hub);
    }
    pub fn snapshot(&self) -> State {
        self.hub.state.lock().unwrap().clone()
    }
    pub fn pop_card(&self) -> Option<Card> {
        self.hub.cards.lock().unwrap().pop_front()
    }
}
impl Drop for Services {
    fn drop(&mut self) {
        self.hub.quit.store(true, Ordering::Release);
        for t in self
            .other
            .iter()
            .chain([&self.media, &self.controls, &self.radio, &self.weather])
        {
            let _ = t.send(Cmd::Stop);
        }
        // Системный вызов службы уведомлений может задержаться при завершении Windows.
        if let Some(t) = self.banners.take() {
            for _ in 0..50 {
                if t.is_finished() {
                    let _ = t.join();
                    return;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            self.restore_banners_now();
        }
    }
}
