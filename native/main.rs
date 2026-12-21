#![windows_subsystem = "windows"]
#[cfg(test)]
mod bench;
mod config;
mod gpu;
mod keyboard;
mod liquid;
mod motion;
mod pacing;
mod passive;
mod platform;
mod prefs;
mod preview;
mod ui;
use config::Options;
use di_capture::Capture;
use di_services::{Card, Services, State};
use di_tools::{Event, Tools};
use gpu::{Gpu, Rect};
use motion::{Mode, Motion};
use platform::*;
use prefs::Prefs;
use serde_json::{json, Value};
use std::rc::{Rc, Weak};
use std::{
    collections::VecDeque,
    io::Write,
    sync::mpsc::{self, Receiver},
    time::{Duration as D, Instant},
};
use ui::{Data, View};
use windows::{
    core::*,
    Win32::{
        System::Ole::*,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
};
thread_local! { static SERVICES: std::cell::RefCell<Weak<Services>> = std::cell::RefCell::default(); }
type Res<T> = std::result::Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn main() {
    if let Err(e) = run() {
        eprintln!("{e}");
        if std::env::args_os().len() == 1 {
            if let Ok(path) = config::path() {
                let _ = std::fs::write(path.with_file_name("rust-error.log"), e);
            }
        }
        std::process::exit(1)
    }
}
fn run() -> Res<()> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    // Неизвестный или неполный аргумент никогда не запускает обычный режим.
    let open_settings = match args.as_slice() {
        [m] if m == "--mediatest" => {
            return di_services::mediatest()
                .then_some(())
                .ok_or("Ошибка медиатеста".into())
        }
        [m, path] if m == "--featuretest" => {
            let report = di_tools::featuretest()?;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(path)
                .map_err(err)?;
            f.write_all(report.as_bytes()).map_err(err)?;
            return Ok(());
        }
        [m, path] if m == "--snaptabs" || m == "--snapshot" => {
            return preview::render(std::path::Path::new(path))
        }
        [m] if m == "--restore-notifications" => {
            let mut c = config::load()?;
            di_services::restore_notifications(&mut c)?;
            return config::save(&c).map_err(err);
        }
        [m] if m == "--settings" => true,
        [] => false,
        _ => return Err("Неверные параметры".into()),
    };
    let Some(_guard) = Instance::take().map_err(err)? else {
        return Instance::open_settings().map_err(err);
    };
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        OleInitialize(None).map_err(err)?;
        let result = App::new().and_then(|mut app| {
            if open_settings {
                app.dispatch("settings");
            }
            app.run()
        });
        OleUninitialize();
        result
    }
}

struct App {
    capture: Capture,
    services: Rc<Services>,
    tools: Tools,
    prefs: Option<Prefs>,
    unavailable_keys: Vec<usize>,
    gpu: Option<Gpu>,
    passive: passive::Passive,
    window: Window,
    cfg: Value,
    stage: Stage,
    state: State,
    events: Receiver<Event>,
    view: View,
    motion: Motion,
    watch: Watch,
    mode: Mode,
    rect: Rect,
    dirty: bool,
    hidden: bool,
    hover: Option<Instant>,
    peek: Instant,
    until: Instant,
    queue: VecDeque<(Card, bool)>,
    slide: Option<(Rect, String)>,
    quit: bool,
    /// Нажатие на файл полки: (команда, x, y). Сдвиг — перетаскивание, отпускание — открыть.
    press: Option<(String, f32, f32)>,
    /// Когда свернулись: вкладка живёт ещё 6 секунд.
    collapsed: Option<Instant>,
    /// Повтор пересоздания графики после сбоя.
    retry: Instant,
    /// Автоскрытие: курсор упёрся в край с этого момента.
    edge_since: Option<Instant>,
    edge_open: bool,
    edge_seen: Instant,
}
impl App {
    fn new() -> Res<Self> {
        let mut cfg = config::load()?;
        if cfg["bannerBackup"]
            .as_object()
            .is_some_and(|v| !v.is_empty())
        {
            di_services::restore_notifications(&mut cfg)?;
            config::save(&cfg).map_err(err)?
        }
        let mut window = Window::new().map_err(err)?;
        let hwnd = window.hwnd;
        let addr = hwnd.0 as isize;
        let stage = Stage::new(&cfg).map_err(err)?;
        let gpu = Gpu::new(
            hwnd,
            stage.width,
            stage.height,
            stage.scale,
            cfg.str("fontFamily"),
        )
        .map_err(err)?;
        window.place(&stage, &cfg).map_err(err)?;
        let motion = Motion::start(&cfg);
        let rect = stage.rect(cfg.n("restWidth"), cfg.n("restHeight"), cfg.n("topOffset"));
        let (unavailable_keys, bad) = register(hwnd, &cfg);
        let capture = Capture::new(addr, &cfg);
        if cfg.on("showNotifications") {
            di_services::request_notifications()
        }
        let services = Rc::new(Services::start(cfg.clone(), move || post(addr)));
        let (tx, events) = mpsc::channel();
        let tools = Tools::new(move |e| {
            if tx.send(e).is_ok() {
                post(addr)
            }
        });
        let mut app = Self {
            capture,
            services,
            tools,
            prefs: None,
            unavailable_keys,
            gpu: Some(gpu),
            passive: passive::Passive::default(),
            window,
            cfg,
            stage,
            state: State::default(),
            events,
            view: View::default(),
            motion,
            watch: Watch::default(),
            mode: Mode::Rest,
            rect,
            dirty: true,
            hidden: false,
            hover: None,
            peek: Instant::now(),
            until: Instant::now(),
            queue: VecDeque::new(),
            slide: None,
            quit: false,
            press: None,
            collapsed: None,
            retry: Instant::now(),
            edge_since: None,
            edge_open: false,
            edge_seen: Instant::now(),
        };
        if !bad.is_empty() {
            app.toast(format!("Заняты клавиши: {}", bad.join(", ")))
        }
        app.update();
        Ok(app)
    }
    /// Чёлка прилегает к выбранному краю экрана.
    fn notch_style(&self) -> bool {
        self.cfg.str("islandStyle") == "Liquid"
    }
    fn toast(&mut self, title: String) {
        self.enqueue(
            Card {
                title,
                seconds: 3.,
                ..Default::default()
            },
            false,
        )
    }
    fn enqueue(&mut self, card: Card, alarm: bool) {
        if self.queue.len() >= 12 {
            if let Some(i) = self.queue.iter().position(|(_, alarm)| !alarm) {
                self.queue.remove(i);
            }
        }
        if alarm {
            self.queue.push_front((card, true))
        } else {
            self.queue.push_back((card, false))
        }
        self.dirty = true
    }
    fn cards(&mut self, now: Instant) {
        if self.view.card.is_some() && now >= self.until {
            self.view.take_card();
            self.view.alarm = false;
            self.dirty = true
        }
        let volume = self
            .state
            .volume_feedback
            .is_some_and(|t| now < t + D::from_millis(1100));
        if self.view.card.is_none()
            && !volume
            && !self.hidden
            && !self.watch.hides_island(&self.cfg)
        {
            if let Some((card, alarm)) = self.queue.pop_front() {
                self.until = now + D::from_secs_f32(card.seconds.clamp(1., 60.));
                self.view.card = Some(card);
                self.view.alarm = alarm;
                self.dirty = true
            }
        }
    }
    fn update(&mut self) {
        let s = self.services.snapshot();
        if s.playing
            && !self.state.title.is_empty()
            && s.title != self.state.title
            && self.cfg.on("peekOnTrackChange")
            && self.hover.is_none()
        {
            self.peek = Instant::now() + D::from_secs_f32(self.cfg.n("peekSeconds"));
            self.view.tab = 0
        }
        if s.volume_feedback != self.state.volume_feedback {
            if let Some(card) = self.view.take_card() {
                self.queue.push_front((card, self.view.alarm));
                self.view.alarm = false;
            }
        }
        self.state = s;
        self.tools
            .set_light(ui::light_theme(&self.cfg, self.state.dark));
        while let Some(c) = self.services.pop_card() {
            self.enqueue(c, false)
        }
        while let Ok(event) = self.events.try_recv() {
            match event {
                Event::Changed => {
                    self.view.notes = self.tools.notes();
                    self.view.reminders = self.tools.reminders();
                }
                Event::Toast(t) => self.toast(t),
                Event::Alarm {
                    title,
                    subtitle,
                    timer,
                } => {
                    std::thread::spawn(|| unsafe {
                        #[link(name = "user32")]
                        extern "system" {
                            fn MessageBeep(kind: u32) -> i32;
                        }
                        MessageBeep(0x40);
                    });
                    self.enqueue(
                        Card {
                            kind: if timer {
                                di_services::CardKind::Timer
                            } else {
                                di_services::CardKind::Reminder
                            },
                            title,
                            subtitle,
                            seconds: 20.,
                            buttons: if timer {
                                vec![("Ещё 5 мин".into(), "timer:5".into())]
                            } else {
                                vec![]
                            },
                            ..Default::default()
                        },
                        !timer,
                    )
                }
                Event::Copy(t) => {
                    if let Err(e) = self.capture.copy_text(&t) {
                        self.toast(e)
                    }
                }
                Event::Paste(id) => {
                    if let Err(e) = self.capture.paste(id, false) {
                        self.toast(e)
                    }
                }
                Event::Action(id) => self.dispatch(&id),
                Event::City(s) => {
                    let mut cfg = self.cfg.clone();
                    cfg["weatherCity"] = json!(s);
                    if let Err(e) = self.change(cfg) {
                        self.toast(e)
                    }
                }
            }
        }
        self.dirty = true
    }
    fn rebuild(&mut self, cfg: &Value) -> Res<()> {
        self.passive = passive::Passive::default();
        let s = Stage::new(cfg).map_err(err)?;
        // На окно может быть только одна цель: старую освобождаем до новой.
        self.gpu = None;
        let gpu = Gpu::new(
            self.window.hwnd,
            s.width,
            s.height,
            s.scale,
            cfg.str("fontFamily"),
        )
        .map_err(err)?;
        self.window.place(&s, cfg).map_err(err)?;
        self.gpu = Some(gpu);
        self.stage = s;
        self.watch = Watch::default();
        self.dirty = true;
        Ok(())
    }
    fn change(&mut self, cfg: Value) -> Res<()> {
        if cfg == self.cfg {
            return Ok(());
        }
        let startup = cfg["runOnStartup"] != self.cfg["runOnStartup"];
        if startup {
            config::startup(cfg.on("runOnStartup")).map_err(err)?
        }
        if let Err(e) = config::save(&cfg) {
            if startup {
                let _ = config::startup(self.cfg.on("runOnStartup"));
            }
            return Err(err(e));
        }
        if cfg.on("showNotifications") && !self.cfg.on("showNotifications") {
            di_services::request_notifications()
        }
        if KEYS.iter().any(|k| cfg[*k] != self.cfg[*k])
            || cfg["volumeKeys"] != self.cfg["volumeKeys"]
        {
            let (unavailable, bad) = register(self.window.hwnd, &cfg);
            self.unavailable_keys = unavailable;
            if !bad.is_empty() {
                self.toast(format!("Заняты клавиши: {}", bad.join(", ")))
            }
        }
        if [
            "monitorIndex",
            "anchor",
            "islandScale",
            "panelWidth",
            "panelHeight",
            "restWidth",
            "restHeight",
            "expandedWidth",
            "expandedHeight",
            "notchWidth",
            "topOffset",
            "horizontalOffset",
            "fontFamily",
            "islandInCapture",
        ]
        .iter()
        .any(|k| cfg[*k] != self.cfg[*k])
        {
            if let Err(e) = self.rebuild(&cfg) {
                self.retry = Instant::now() + D::from_secs(2);
                self.toast(e);
            }
        }
        self.services.configure(cfg.clone());
        self.capture.update(&cfg);
        self.cfg = cfg;
        self.tools
            .set_light(ui::light_theme(&self.cfg, self.state.dark));
        if let Some(prefs) = &mut self.prefs {
            prefs.redraw();
        }
        self.watch = Watch::default();
        self.dirty = true;
        Ok(())
    }
    fn tab(&mut self, i: usize) {
        self.view.tab = i;
        self.view.scroll = 0;
        // Напоминание не стирается переключением вкладки, а возвращается в очередь.
        if let Some(card) = self.view.take_card() {
            if self.view.alarm {
                self.queue.push_front((card, true))
            }
        }
        self.view.alarm = false;
        self.view.text.clear();
        self.view.undo = None;
        self.view.qr = None;
        self.hidden = false;
        self.peek = Instant::now() + D::from_secs(2);
        match i {
            2 => self.capture.shelf_prune(),
            3 => self.view.text = self.capture.text().unwrap_or_default(),
            4 => {
                self.view.notes = self.tools.notes();
                self.view.reminders = self.tools.reminders()
            }
            5 => self.services.action("controls", 0.),
            _ => {}
        }
    }
    fn dispatch(&mut self, op: &str) {
        self.dirty = true;
        if let Err(e) = self.action(op) {
            self.toast(e)
        }
    }
    fn action(&mut self, op: &str) -> Res<()> {
        let (name, arg) = op.split_once(':').unwrap_or((op, ""));
        let index = arg.parse::<usize>().unwrap_or(usize::MAX);
        let id = arg.parse::<u64>().unwrap_or(u64::MAX);
        match name {
            "quit" => {
                if self.tools.close_editors() {
                    self.quit = true
                } else {
                    self.toast("Не удалось сохранить заметку".into())
                }
            }
            "hide" => self.hidden = !self.hidden,
            "startup" => {
                let mut cfg = self.cfg.clone();
                cfg["runOnStartup"] = json!(!cfg.on("runOnStartup"));
                self.change(cfg)?
            }
            "settings" | "city" | "apps" => {
                self.services.action("controls", 0.);
                if !self.prefs.as_ref().is_some_and(Prefs::visible) {
                    self.prefs = Some(Prefs::open(&self.cfg, self.state.dark).map_err(err)?)
                } else if let Some(prefs) = &mut self.prefs {
                    prefs.activate();
                }
                if let Some(p) = &mut self.prefs {
                    match name {
                        "city" => p.city(),
                        "apps" => p.app_picker(&self.cfg),
                        _ => (),
                    }
                }
            }
            "command" | "remind" | "timer" if index == usize::MAX || index == 0 => {
                let prefill = match name {
                    "remind" => "напомни ",
                    "timer" => "таймер ",
                    _ => "",
                };
                self.tools.command(
                    prefill,
                    &self.cfg,
                    self.capture
                        .clips()
                        .iter()
                        .map(|c| (c.id, c.full_text()))
                        .collect(),
                );
            }
            "timer" => {
                if self
                    .view
                    .card
                    .as_ref()
                    .is_some_and(|c| c.kind == di_services::CardKind::Timer)
                {
                    self.view.take_card();
                }
                self.tools.start_timer(index as u32)
            }
            "stop" => self.tools.stop_timer(),
            "forget" => self.tools.remove(arg),
            "new" | "edit" => self.tools.edit(
                (name == "edit").then_some(arg),
                if self.view.folder.is_empty() {
                    "Заметки"
                } else {
                    &self.view.folder
                },
            ),
            "folder" => {
                self.view.folder = arg.into();
                self.view.scroll = 0
            }
            "dismiss" | "snooze" | "reveal" => {
                if let Some(c) = self.view.take_card() {
                    if name == "snooze" {
                        self.tools.snooze(&c.title)
                    }
                    if name == "reveal" {
                        if let Some(path) = c.file {
                            let root = std::env::var_os("SystemRoot").ok_or("Нет SystemRoot")?;
                            std::process::Command::new(
                                std::path::PathBuf::from(root).join("explorer.exe"),
                            )
                            .arg("/select,")
                            .arg(path)
                            .spawn()
                            .map_err(err)?;
                        }
                    }
                }
                self.view.alarm = false;
            }
            "cap" => self.capture.run(arg)?,
            "color" => self.capture.copy_text(arg)?,
            "drag" => self.capture.drag((!arg.is_empty()).then_some(index))?,
            "empty" => self.capture.shelf_clear(),
            "clear" => self.capture.clear(),
            "paste" => self.capture.paste(id, false)?,
            "copy" => self.capture.copy(id)?,
            "pin" => self.capture.pin(id)?,
            "remove" => {
                if self.view.tab == 1 {
                    self.capture.remove(id)?
                } else {
                    self.capture.shelf_remove(index)
                }
            }
            "open" => {
                self.view.take_card();
                self.view.alarm = false;
                open(arg)
            }
            "refresh" => {
                self.view.text = self.capture.text().unwrap_or_default();
                self.view.undo = None;
                self.view.qr = None
            }
            "text" => {
                if self.view.text.is_empty() {
                    return Err("Нет текста в буфере".into());
                }
                if index == 15 {
                    let png = di_tools::qr_png(&self.view.text)?;
                    let image = image::load_from_memory(&png).map_err(err)?.to_rgba8();
                    let width = image.width();
                    self.view.qr = Some((png, image.into_raw(), width))
                } else {
                    let text = di_tools::transform(index, &self.view.text)?;
                    self.capture.copy_text(&text)?;
                    self.view.undo = Some(std::mem::replace(&mut self.view.text, text));
                }
            }
            "undo" => {
                if let Some(text) = &self.view.undo {
                    self.capture.copy_text(text)?;
                    self.view.text = self.view.undo.take().unwrap()
                }
            }
            "back" => self.view.qr = None,
            "qrCopy" | "qrSave" => {
                if let Some((bytes, _, _)) = &self.view.qr {
                    if name == "qrCopy" {
                        self.capture.copy_png(bytes)?
                    } else {
                        let dir = if self.cfg.str("screenshotFolder").is_empty() {
                            std::path::PathBuf::from(
                                std::env::var_os("USERPROFILE").ok_or("Нет профиля")?,
                            )
                            .join("Pictures/DynamicIsland")
                        } else {
                            self.cfg.str("screenshotFolder").into()
                        };
                        std::fs::create_dir_all(&dir).map_err(err)?;
                        let path = dir.join(format!(
                            "QR {}.png",
                            chrono::Local::now().format("%F %H-%M-%S-%3f")
                        ));
                        std::fs::OpenOptions::new()
                            .write(true)
                            .create_new(true)
                            .open(&path)
                            .map_err(err)?
                            .write_all(bytes)
                            .map_err(err)?;
                        self.toast(format!("Сохранено: {}", path.display()))
                    }
                }
            }
            "shutdown" | "restart" | "sleep" => {
                let label = match name {
                    "sleep" => "Перевести компьютер в спящий режим?",
                    "restart" => "Перезагрузить компьютер?",
                    _ => "Выключить компьютер?",
                };
                if unsafe {
                    MessageBoxW(
                        None,
                        &HSTRING::from(label),
                        w!("DynamicIsland"),
                        MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
                    )
                } == IDYES
                {
                    if self.tools.close_editors() {
                        self.services.action(name, 0.)
                    }
                }
            }
            "bt" => self.services.action("bluetooth", 0.),
            "pass" | "style" => {
                let mut cfg = self.cfg.clone();
                let message = if name == "pass" {
                    let on = !cfg.on("passThrough");
                    cfg["passThrough"] = json!(on);
                    if on {
                        "Сквозной режим включён"
                    } else {
                        "Сквозной режим выключен"
                    }
                } else {
                    let next = if cfg.str("islandStyle") == "Liquid" {
                        "Classic"
                    } else {
                        "Liquid"
                    };
                    cfg["islandStyle"] = json!(next);
                    if next == "Liquid" {
                        "Чёлка"
                    } else {
                        "Капсула"
                    }
                };
                self.change(cfg)?;
                self.toast(message.into())
            }
            id if id.starts_with("tab") => {
                if let Ok(i @ 0..=7) = id[3..].parse() {
                    self.tab(i)
                }
            }
            "prev" | "next" => {
                self.services.action(op, 0.);
                self.view.feedback.press_skip(name);
            }
            _ => self.services.action(op, 0.),
        }
        Ok(())
    }
    fn shelf_moved(&self, x: f32, y: f32) -> bool {
        self.press
            .as_ref()
            .is_some_and(|(_, x0, y0)| (x - x0).abs().max((y - y0).abs()) >= 4.)
    }

    fn begin_shelf_drag(&mut self, x: f32, y: f32) {
        if !self.shelf_moved(x, y) || unsafe { GetCapture() } != self.window.hwnd {
            return;
        }
        if let Some((op, ..)) = self.press.take() {
            unsafe {
                let _ = ReleaseCapture();
            }
            self.dispatch(&op);
        }
    }

    fn input(&mut self, m: u32, w: usize, l: isize) {
        match m {
            WAKE => self.update(),
            OPEN_PREFS => self.dispatch("settings"),
            WM_CLOSE => self.dispatch("quit"),
            WM_HOTKEY => {
                if let Some((action, delta)) = volume_key(w) {
                    self.services.action(action, delta);
                } else if let Some(op) = OPS.get(w.wrapping_sub(100)) {
                    self.dispatch(op)
                }
            }
            WM_CLIPBOARDUPDATE => {
                self.capture.clipboard_changed();
                if self.view.tab == 1 {
                    self.dirty = true
                }
                if self.view.tab == 3 && self.view.qr.is_none() {
                    let new = self.capture.text().unwrap_or_default();
                    if new != self.view.text {
                        self.view.undo = None;
                        self.view.text = new;
                        self.dirty = true
                    }
                }
            }
            WM_RBUTTONUP | TRAY => {
                if m == WM_RBUTTONUP {
                    let x = l as i16 as f32 / self.stage.scale;
                    let y = (l >> 16) as i16 as f32 / self.stage.scale;
                    // Правый клик по записи буфера закрепляет её.
                    let pin = self
                        .view
                        .hits
                        .iter()
                        .rev()
                        .find(|(r, _)| r.contains(x, y))
                        .and_then(|(_, op)| op.strip_prefix("paste:"))
                        .map(|id| format!("pin:{id}"));
                    if let Some(op) = pin {
                        self.dispatch(&op);
                        return;
                    }
                }
                let point = if m == TRAY {
                    tray_point(w, l)
                } else {
                    Some(MenuPoint::Cursor)
                };
                if let Some(point) = point {
                    if let Some(op) = self.window.menu(
                        &self.cfg,
                        ui::light_theme(&self.cfg, self.state.dark),
                        self.hidden,
                        self.capture.recording().is_some(),
                        &self.unavailable_keys,
                        point,
                    ) {
                        self.dispatch(op)
                    }
                }
            }
            WM_DPICHANGED | WM_DISPLAYCHANGE => {
                if let Err(e) = self.rebuild(&self.cfg.clone()) {
                    self.toast(e)
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((w >> 16) as i16 as i32).signum();
                if matches!(self.mode, Mode::Panel(..)) && matches!(self.view.tab, 1 | 2 | 4) {
                    self.view.scroll = self.view.scroll.saturating_add_signed(-delta as isize);
                    self.dirty = true
                } else if self.view.tab == 0
                    && self.cfg.on("wheelVolume")
                    && self.view.card.is_none()
                {
                    self.services.action("wheel", delta as f32 * 0.02);
                }
            }
            SETTINGS => self.services.refresh_system(),
            WM_CANCELMODE | WM_CAPTURECHANGED => {
                self.press = None;
                self.slide = None;
                self.view.scrub = None;
            }
            WM_MOUSEMOVE if self.press.is_some() => {
                let x = l as i16 as f32 / self.stage.scale;
                let y = (l >> 16) as i16 as f32 / self.stage.scale;
                self.begin_shelf_drag(x, y);
            }
            WM_LBUTTONUP => {
                let x = l as i16 as f32 / self.stage.scale;
                let y = (l >> 16) as i16 as f32 / self.stage.scale;
                if self.shelf_moved(x, y) || unsafe { GetCapture() } != self.window.hwnd {
                    self.press = None;
                }
                if let Some((s, value)) = self
                    .slide
                    .take()
                    .and_then(|(_, s)| self.view.scrub.take().map(|v| (s, v)))
                {
                    self.services.action(&s, value)
                }
                self.view.scrub = None;
                if let Some((op, ..)) = self.press.take() {
                    if let Some(path) = op
                        .strip_prefix("drag:")
                        .and_then(|i| i.parse::<usize>().ok())
                        .and_then(|i| self.capture.shelf().get(i))
                    {
                        open(path)
                    }
                }
                unsafe {
                    let _ = ReleaseCapture();
                }
                self.dirty = true
            }
            WM_LBUTTONDOWN => {
                let x = l as i16 as f32 / self.stage.scale;
                let y = (l >> 16) as i16 as f32 / self.stage.scale;
                if let Some((r, op)) = self
                    .view
                    .hits
                    .iter()
                    .rev()
                    .find(|(r, _)| r.contains(x, y))
                    .cloned()
                {
                    if op == "seek" || op == "volume" {
                        self.slide = Some((r, op.clone()));
                        unsafe {
                            SetCapture(self.window.hwnd);
                        }
                        let value = ((x - r.0) / r.2).clamp(0., 1.);
                        // Перемотка уходит плееру при отпускании, громкость — сразу.
                        if op == "seek" {
                            self.view.scrub = Some(value)
                        } else {
                            self.services.action(&op, value)
                        }
                        self.dirty = true
                    } else if op == "drag" || op.starts_with("drag:") {
                        self.press = Some((op, x, y));
                        unsafe {
                            SetCapture(self.window.hwnd);
                        }
                    } else {
                        self.dispatch(&op)
                    }
                } else if self.mode == Mode::Rest {
                    self.tab(0);
                    self.dirty = true
                }
            }
            _ => {}
        }
    }
    fn run(&mut self) -> Res<()> {
        let born = Instant::now();
        let mut hover_test = preview::HoverTest::requested();
        let mut clock = pacing::Clock::new(
            born,
            pacing::rate(self.cfg.str("frameRate"), self.stage.refresh_hz),
        );
        let mut waiter = pacing::Waiter::new();
        let mut tick = born;
        let mut check = born;
        let mut tray_retry = born;
        let mut previous = (-1., -1.);
        let mut minute = -1;
        let mut active = false;
        let mut stats = pacing::Metrics::default();
        let mut lyric_at = None;
        let mut system = born;
        SERVICES.with(|slot| slot.replace(Rc::downgrade(&self.services)));
        while !self.quit {
            let mut msg = MSG::default();
            for _ in 0..128 {
                unsafe {
                    if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        break;
                    }
                    if msg.message == WM_QUIT {
                        return Ok(());
                    }
                    if msg.message == self.window.taskbar {
                        tray_retry = Instant::now();
                    }
                    if let Some(p) = &mut self.prefs {
                        if p.owns(msg.hwnd) {
                            let mut cfg = self.cfg.clone();
                            if p.handle(&msg, &mut cfg, &self.state.outputs, &self.state.inputs) {
                                if let Err(e) = self.change(cfg) {
                                    self.toast(e)
                                }
                                continue;
                            }
                        }
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    // Захватываем мышь до следующего сообщения. Иначе быстрый
                    // жест может завершиться ещё до обработки нажатия.
                    if matches!(
                        msg.message,
                        WM_LBUTTONDOWN
                            | WM_MOUSEMOVE
                            | WM_LBUTTONUP
                            | WM_CAPTURECHANGED
                            | WM_CANCELMODE
                    ) {
                        while let Some((_, m, w, l)) = platform::input() {
                            self.input(m, w, l);
                        }
                    }
                }
            }
            while let Some((_, m, w, l)) = platform::input() {
                self.input(m, w, l)
            }
            if self.quit {
                break;
            }
            if self
                .prefs
                .as_mut()
                .is_some_and(|p| p.refresh(&self.cfg, self.state.dark).is_err())
            {
                self.prefs = None
            }
            let now = Instant::now();
            if lyric_at.is_some_and(|time| now >= time) {
                self.dirty = true;
                lyric_at = None;
            }
            if now >= tray_retry {
                // Explorer бывает ещё не готов, когда окно уже создано.
                let ready = self.window.add_icon();
                tray_retry = now + D::from_secs(if ready { 60 } else { 2 });
            }
            if now >= tick {
                self.tools.tick();
                self.view.timer = self.tools.timer();
                self.view.recording = self.capture.recording();
                let t = chrono::Local::now().timestamp() / 60;
                self.dirty |=
                    t != minute || self.view.timer.is_some() || self.view.recording.is_some();
                // У системных медиасессий события позиции бывают только
                // при перемотке. В покое шкале достаточно одного кадра в секунду.
                self.dirty |= self.state.playing
                    && self.state.duration > 0.
                    && (self.mode == Mode::Notch
                        || self.mode == Mode::Rest
                            && !self.notch_style()
                            && matches!(self.cfg.str("pillMusic"), "Wide" | "Mini"));
                minute = t;
                tick = now + D::from_secs(1);
            }
            if self.view.tab == 5 && matches!(self.mode, Mode::Panel(..)) && now >= system {
                self.services.refresh_system();
                system = now + D::from_secs(2)
            }
            let before = (self.capture.shelf().len(), self.capture.clips().len());
            for n in self.capture.poll() {
                self.enqueue(
                    Card {
                        kind: di_services::CardKind::Capture,
                        title: n.text,
                        seconds: if n.open.is_some() { 6. } else { 3. },
                        click: n.open.map(|p| format!("open:{p}")),
                        ..Default::default()
                    },
                    false,
                )
            }
            if self.capture.shelf().len() > before.0 {
                self.tab(2);
                self.dirty = true
            }
            if before.1 != self.capture.clips().len() && self.view.tab == 1 {
                self.dirty = true
            }
            if now >= check || self.watch.needs_initial_scan() {
                self.watch.poll(self.window.hwnd, &self.stage, &self.cfg);
                check = now + D::from_millis(250)
            }
            self.cards(now);
            let mouse = self.stage.cursor();
            let collapsed_now = matches!(self.mode, Mode::Rest | Mode::Notch | Mode::Hidden);
            let pass = self.cfg.on("passThrough") && collapsed_now;
            let zone = self.stage.zone(self.rect);
            let probe = if let Some(test) = &mut hover_test {
                let elapsed = now.duration_since(born);
                if let Some(point) = test.pointer(elapsed, self.rect) {
                    point
                } else {
                    hover_test = None;
                    mouse
                }
            } else {
                mouse
            };
            let inside = zone.contains(probe.0, probe.1) && !pass;
            let auto = self.cfg.on("autoHide");
            if auto {
                let edge = at_edge(
                    mouse,
                    self.rect,
                    self.stage.height as f32 / self.stage.scale,
                    self.stage.bottom,
                );
                if edge {
                    self.edge_since.get_or_insert(now);
                } else {
                    self.edge_since = None
                }
                if self
                    .edge_since
                    .is_some_and(|t| now.duration_since(t).as_millis() >= 300)
                {
                    self.edge_open = true
                }
                if inside || edge || !collapsed_now {
                    self.edge_seen = now
                } else if self.edge_open && now.duration_since(self.edge_seen).as_millis() > 800 {
                    self.edge_open = false
                }
            } else {
                self.edge_open = false
            }
            let suppressed = self.hidden || self.watch.hides_island(&self.cfg);
            if inside && !suppressed {
                self.hover.get_or_insert(now);
            } else {
                self.hover = None
            }
            if mouse != previous {
                if let Some((b, s)) = &self.slide {
                    let value = ((mouse.0 - b.0) / b.2).clamp(0., 1.);
                    if s == "seek" {
                        self.view.scrub = Some(value)
                    } else {
                        self.services.action(s, value)
                    }
                    self.dirty = true
                }
                self.begin_shelf_drag(mouse.0, mouse.1);
                self.dirty |=
                    inside && matches!(self.mode, Mode::Player | Mode::Panel(..) | Mode::Card(..));
                previous = mouse;
            }
            if unsafe { GetCapture() } != self.window.hwnd {
                if self.slide.take().is_some() {
                    self.view.scrub = None
                }
                self.press = None
            }
            let delay = self.cfg.n(if self.watch.covered && self.watch.notch {
                "hoverOverWindowDelayMs"
            } else {
                "hoverDelayMs"
            });
            let hover = self.hover.is_some_and(|t| {
                now.duration_since(t).as_millis() >= delay as u128
                    || matches!(self.mode, Mode::Panel(..) | Mode::Player)
                    || self.motion.closing()
            });
            let keyboard = self.state.keyboard.as_ref();
            let volume_stamp = self
                .state
                .volume_feedback
                .filter(|start| keyboard.is_none_or(|(t, _)| t <= start))
                .filter(|start| *start + D::from_millis(1100) > now);
            let volume = volume_stamp.is_some();
            let indicator = if let Some(stamp) = volume_stamp {
                self.view
                    .volume
                    .frame(now, stamp, self.state.volume, &self.cfg)
            } else {
                keyboard::Timing::at(now, keyboard, &self.cfg)
            };
            self.view.show_volume = volume;
            let mode = if suppressed {
                Mode::Hidden
            } else if volume && !matches!(self.mode, Mode::Player | Mode::Panel(..)) {
                Mode::Rest
            } else if let Some(card) = &self.view.card {
                ui::card_mode(card, self.view.alarm, &self.cfg, |text, size, bold| {
                    self.gpu
                        .as_ref()
                        .map_or(260., |gpu| gpu.canvas.measure(text, size, bold))
                })
            } else if hover || self.peek > now || self.slide.is_some() || self.press.is_some() {
                if self.view.tab == 0 {
                    Mode::Player
                } else {
                    let height = if self.view.tab == 2 {
                        let count = self.capture.shelf().len().min(5) as u16;
                        (96 + count * 34)
                            .max(160)
                            .min(self.cfg.n("panelHeight") as u16)
                    } else {
                        self.cfg.n("panelHeight") as u16
                    };
                    Mode::Panel(height)
                }
            } else if auto && !self.edge_open {
                Mode::Hidden
            } else if self.watch.notch && indicator.opacity == 0. && !indicator.moving {
                Mode::Notch
            } else {
                Mode::Rest
            };
            let indicator_opacity = if matches!(mode, Mode::Rest | Mode::Player | Mode::Panel(..)) {
                indicator.opacity
            } else {
                0.
            };
            if self.view.indicator_opacity != indicator_opacity {
                self.view.indicator_opacity = indicator_opacity;
                self.dirty = true;
            }
            if mode != self.mode {
                self.collapsed =
                    matches!(mode, Mode::Rest | Mode::Hidden | Mode::Notch).then_some(now);
                self.mode = mode;
                self.dirty = true;
            }
            if self
                .collapsed
                .is_some_and(|t| now.duration_since(t).as_secs() >= 6)
            {
                self.collapsed = None;
                self.view.tab = 0;
                self.view.text.clear();
                self.view.undo = None;
                self.view.qr = None;
            }
            let playing = self.state.playing && matches!(mode, Mode::Player | Mode::Rest);
            let animate_music = playing && self.view.media_motion && self.gpu.is_some();
            if self.gpu.is_none() && now >= self.retry {
                self.retry = now + D::from_secs(2);
                let cfg = self.cfg.clone();
                if let Err(e) = self.rebuild(&cfg) {
                    eprintln!("{e}")
                }
            }
            let click_through = passive::requested(&self.cfg, mode);
            self.dirty |= self.passive.retry_due(now) && mode != Mode::Hidden;
            clock.set_rate(
                now,
                pacing::rate(self.cfg.str("frameRate"), self.stage.refresh_hz),
            );
            if (self.dirty || active || animate_music) && clock.due(now) {
                self.dirty = false;
                lyric_at = if playing
                    && self.cfg.on("showLyrics")
                    && (mode == Mode::Player || self.cfg.str("pillMusic") == "Normal")
                {
                    self.state.next_lyric()
                } else {
                    None
                };
                let dt = clock.begin(now, active);
                let ([w, h, y, fade, reveal], moving) = self.motion.step(
                    &self.cfg,
                    mode,
                    dt,
                    motion::rest_size(&self.cfg, &self.state),
                    self.notch_style(),
                );
                self.rect = self.stage.rect(w, h, y);
                active = moving
                    || (indicator.moving
                        && matches!(mode, Mode::Rest | Mode::Player | Mode::Panel(..)));
                let rad = self.cfg.n("cornerRadius").min(h / 2.).min(w / 2.);
                let visible = fade > 0.01 && !self.watch.full;
                let outline = (visible && self.notch_style())
                    .then(|| liquid::outline(self.rect, rad, self.stage.bottom));
                if !visible {
                    self.view.hits.clear();
                    self.view.media_motion = false;
                    self.passive
                        .hide(self.cfg.on("passThrough") || self.cfg.n("shadowStrength") > 0.);
                    if let Err(e) = self.window.shape(Rect::default(), 0., 1.) {
                        eprintln!("{e}");
                    }
                } else {
                    let data = Data {
                        shape: outline.as_deref(),
                        unavailable_keys: &self.unavailable_keys,
                        cfg: &self.cfg,
                        media: &self.state,
                        clips: self.capture.clips(),
                        shelf: self.capture.shelf(),
                        colors: self.capture.colors(),
                    };
                    let phase = born.elapsed().as_secs_f32();
                    let shadow = passive::Shadow::new(&self.cfg, self.rect, fade);
                    let mut paint = |c: &mut gpu::Canvas| {
                        // Keep the outgoing layer until the fade finishes. A
                        // hidden island has no interactive controls.
                        let layout = if mode == Mode::Hidden {
                            Mode::Notch
                        } else {
                            mode
                        };
                        self.view
                            .draw(c, self.rect, rad, layout, fade, reveal, &data, mouse, phase);
                        if mode == Mode::Hidden {
                            self.view.hits.clear();
                        }
                    };
                    // Окно DirectComposition теряет одновременно ввод и изображение.
                    // Освобождаем регион только после готового кадра во втором окне.
                    let layered = click_through
                        && self.passive.draw(
                            self.window.hwnd,
                            &self.stage,
                            &self.cfg,
                            shadow,
                            data.shape,
                            Some(&mut paint),
                        )
                        && self
                            .window
                            .shape(Rect::default(), 0., 1.)
                            .map_err(|e| eprintln!("{e}"))
                            .is_ok();
                    let rendered = if layered {
                        true
                    } else {
                        let ready = self.gpu.as_mut().is_some_and(|gpu| gpu.draw(paint).is_ok());
                        if !ready {
                            // Графика пересоздастся на следующих кругах, приложение живёт.
                            self.gpu = None;
                        }
                        let region = match &outline {
                            _ if !ready => self.window.shape(Rect::default(), 0., 1.),
                            Some(shape) => self.window.shape_poly(shape, self.stage.scale),
                            None => self.window.shape(self.rect, rad, self.stage.scale),
                        };
                        if let Err(e) = region {
                            eprintln!("{e}");
                        }
                        if ready && !click_through {
                            self.passive.draw(
                                self.window.hwnd,
                                &self.stage,
                                &self.cfg,
                                shadow,
                                data.shape,
                                None,
                            );
                        } else {
                            self.passive.hide(true);
                        }
                        ready
                    };
                    active |= self.view.interacting() && rendered;
                    if let Some(test) = &mut hover_test {
                        test.frame(now.duration_since(born), mode, self.rect, rendered);
                    }
                    if self.cfg.on("showMetrics") && rendered {
                        if let Some(rate) =
                            stats.sample(now, active || (playing && self.view.media_motion))
                        {
                            self.view.stats = format!("{rate:.1} кадр/с");
                            self.dirty |= matches!(mode, Mode::Player | Mode::Panel(..));
                        }
                    } else {
                        stats = pacing::Metrics::default();
                    }
                }
            }
            let deadline = if self.dirty
                || active
                || (playing && self.view.media_motion && self.gpu.is_some())
            {
                clock.deadline()
            } else {
                let poll = if auto {
                    40
                } else if inside {
                    32
                } else {
                    330
                };
                tick.min(check).min(Instant::now() + D::from_millis(poll))
            };
            // A stationary pointer or a held indicator must not have to wait
            // for the next polling interval before the transition starts.
            let hover_at = self.hover.map(|t| t + D::from_millis(delay as u64));
            let deadline = [
                indicator.wake,
                lyric_at,
                hover_at,
                Some(self.peek),
                self.view.card.as_ref().map(|_| self.until),
            ]
            .into_iter()
            .flatten()
            .filter(|&t| t > now)
            .fold(deadline, Instant::min);
            waiter.wait(deadline);
        }
        SERVICES.with(|slot| slot.replace(Weak::new()));
        Ok(())
    }
}
fn open(target: &str) {
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(target),
            None,
            None,
            SW_SHOWNORMAL,
        );
    }
}
fn end_session() {
    if let Some(s) = SERVICES.with(|slot| slot.borrow().upgrade()) {
        s.restore_banners_now()
    }
}

fn at_edge(mouse: (f32, f32), rect: Rect, height: f32, bottom: bool) -> bool {
    let y = if bottom { height - mouse.1 } else { mouse.1 };
    (0. ..=1.5).contains(&y) && (rect.0 - 20. ..=rect.0 + rect.2 + 20.).contains(&mouse.0)
}

#[test]
fn edge_respects_monitor_and_anchor() {
    let r = Rect(100., 0., 250., 38.);
    assert!(at_edge((150., 0.), r, 400., false));
    assert!(at_edge((150., 399.), r, 400., true));
    assert!(!at_edge((150., 0.), r, 400., true));
    assert!(!at_edge((150., -1.), r, 400., false));
    assert!(!at_edge((150., 401.), r, 400., true));
    assert!(!at_edge((450., 0.), r, 400., false));
}
