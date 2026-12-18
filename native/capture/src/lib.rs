//! Инструменты островка. Методы вызываются потоком окна после OleInitialize.
//! Выбор области, распознавание и запись используют отдельный рабочий поток.
mod clipboard;
mod editor;
mod frame;
mod recognize;
mod record;
mod shelf;

pub use clipboard::Clip;
use clipboard::{History, Payload};
use serde_json::Value;
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{channel, Receiver, Sender},
        Arc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    System::{Com::CoTaskMemFree, DataExchange::*, Ole::RevokeDragDrop, WinRT::*},
    UI::{Shell::*, WindowsAndMessaging::GetForegroundWindow},
};

type Res<T> = Result<T, String>;
fn fail(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Сообщение для карточки; `open` — сохранённый файл или https-ссылка из QR.
pub struct Notice {
    pub text: String,
    pub open: Option<String>,
}
impl From<String> for Notice {
    fn from(text: String) -> Self {
        Self { text, open: None }
    }
}

enum Event {
    Files(Vec<String>),
    Message(String),
    Notice(Notice),
    Copy(Payload, Notice),
    Color(String),
    Started(Instant),
}
pub struct Capture {
    owner: HWND,
    settings: Value,
    history: History,
    shelf: Vec<String>,
    shelf_path: Option<PathBuf>,
    shelf_error: Option<String>,
    colors: Vec<String>,
    seq: u32,
    pending: Option<(HWND, u32, Instant)>,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    /// Выделение области или инструмент.
    worker: Option<JoinHandle<()>>,
    cancel: Arc<AtomicBool>,
    /// Идущая запись: инструменты работают параллельно с ней.
    recorder: Option<(JoinHandle<()>, Arc<AtomicBool>)>,
    recording: Option<Instant>,
    registered: bool,
    retry: u8,
}

impl Capture {
    /// Передать дескриптор собственного окна. Сначала уничтожить Capture, затем окно.
    pub fn new(hwnd: isize, settings: &Value) -> Self {
        let owner = HWND(hwnd as *mut _);
        let (sender, receiver) = channel();
        let mut history = History::default();
        history.load();
        if unsafe { AddClipboardFormatListener(owner) }.is_err() {
            let _ = sender.send(Event::Message("Не подключена история буфера".into()));
        }
        let registered = shelf::register(owner, sender.clone()).is_ok();
        if !registered {
            let _ = sender.send(Event::Message("Полка не подключена к окну".into()));
        }
        let shelf_path = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .map(|p| p.join("DynamicIsland").join("rust").join("shelf.json"));
        let (shelf, shelf_error) = match &shelf_path {
            Some(path) => match shelf::load(path) {
                Ok(items) => (items, None),
                Err(e) => (vec![], Some(e)),
            },
            None => (vec![], Some("Нет пути APPDATA для полки".into())),
        };
        if let Some(e) = &shelf_error {
            let _ = sender.send(Event::Message(e.clone()));
        }
        let mut this = Self {
            owner,
            settings: Value::Null,
            history,
            seq: 0,
            pending: None,
            sender,
            receiver,
            shelf,
            shelf_path,
            shelf_error,
            colors: vec![],
            worker: None,
            cancel: Arc::default(),
            recorder: None,
            recording: None,
            registered,
            retry: 0,
        };
        this.update(settings);
        this
    }
    pub fn update(&mut self, settings: &Value) {
        self.settings = settings.clone();
        self.history.enabled = settings["clipboardHistory"].as_bool().unwrap_or(true);
        self.history.limit = settings["clipboardLimit"]
            .as_u64()
            .unwrap_or(60)
            .clamp(10, 200) as usize;
        self.history.trim()
    }
    pub fn clips(&self) -> &[Clip] {
        &self.history.list
    }
    pub fn colors(&self) -> &[String] {
        &self.colors
    }
    pub fn shelf(&self) -> &[String] {
        &self.shelf
    }
    pub fn shelf_remove(&mut self, index: usize) {
        if index < self.shelf.len() {
            self.shelf.remove(index);
            self.save_shelf();
        }
    }
    pub fn shelf_clear(&mut self) {
        self.shelf.clear();
        self.save_shelf();
    }
    fn save_shelf(&self) {
        if self.shelf_error.is_some() {
            return;
        }
        if let Some(path) = &self.shelf_path {
            if let Err(e) = shelf::save(path, &self.shelf) {
                let _ = self.sender.send(Event::Message(e));
            }
        }
    }
    /// Убрать с полки файлы, которых уже нет на диске.
    pub fn shelf_prune(&mut self) {
        let old = self.shelf.len();
        self.shelf.retain(|p| exists(p));
        if old != self.shelf.len() {
            self.save_shelf();
        }
    }
    pub fn drag(&self, index: Option<usize>) -> Res<()> {
        let mut paths = match index {
            Some(i) => vec![self.shelf.get(i).ok_or("Файл удалён")?.clone()],
            None if self.shelf.is_empty() => return Err("Полка пуста".into()),
            None => self.shelf.clone(),
        };
        paths.retain(|p| exists(p));
        if paths.is_empty() {
            return Err("Файл удалён".into());
        }
        shelf::drag(self.owner, &paths).map_err(fail)
    }
    pub fn pin(&mut self, id: u64) -> Res<()> {
        self.history.pin(id)
    }
    pub fn remove(&mut self, id: u64) -> Res<()> {
        self.history.remove(id)
    }
    pub fn clear(&mut self) {
        self.history.list.retain(|c| c.pinned)
    }
    pub fn clipboard_changed(&mut self) {
        self.retry = 4;
        self.read_clipboard()
    }
    fn read_clipboard(&mut self) {
        if !self.history.enabled || self.seq == unsafe { GetClipboardSequenceNumber() } {
            self.retry = 0;
            return;
        }
        self.retry = self.retry.saturating_sub(1);
        if let Ok(data) = clipboard::read(self.owner, false) {
            self.retry = 0;
            if let Some(data) = data {
                self.history.push(data)
            }
        }
    }
    pub fn text(&self) -> Option<String> {
        match clipboard::read(self.owner, true).ok()?? {
            Payload::Text(t) => Some(t),
            _ => None,
        }
    }
    fn put(&mut self, data: Payload) -> Res<()> {
        self.pending = None;
        self.seq = clipboard::write(self.owner, &data, false, None)?;
        self.history.push(data);
        Ok(())
    }
    pub fn copy_text(&mut self, text: &str) -> Res<()> {
        self.put(Payload::Text(text.into()))
    }
    pub fn copy_png(&mut self, bytes: &[u8]) -> Res<()> {
        self.put(Payload::from_png(bytes)?)
    }
    pub fn copy(&mut self, id: u64) -> Res<()> {
        self.write_clip(id, false)
    }
    fn write_clip(&mut self, id: u64, plain: bool) -> Res<()> {
        self.pending = None;
        let item = &self.history.list[self.history.index(id)?];
        self.seq = clipboard::write(self.owner, &item.data, plain, None)?;
        Ok(())
    }
    pub fn paste(&mut self, id: u64, plain: bool) -> Res<()> {
        let target = unsafe { GetForegroundWindow() };
        self.write_clip(id, plain)?;
        self.pending = Some((target, self.seq, Instant::now()));
        Ok(())
    }
    fn plain(&mut self) -> Res<()> {
        self.pending = None;
        let target = unsafe { GetForegroundWindow() };
        let seq = unsafe { GetClipboardSequenceNumber() };
        let data = clipboard::read(self.owner, true)?.ok_or("Нет открытого текста")?;
        self.seq = clipboard::write(self.owner, &data, true, Some(seq))?;
        self.pending = Some((target, self.seq, Instant::now()));
        Ok(())
    }
    pub fn recording(&self) -> Option<Duration> {
        self.recording.map(|t| t.elapsed())
    }
    pub fn poll(&mut self) -> Vec<Notice> {
        let mut messages = vec![];
        if self.retry > 0 {
            self.read_clipboard()
        }
        if let Some((target, seq, start)) = self.pending.take() {
            match clipboard::send(target, seq) {
                Ok(false) if start.elapsed() < Duration::from_secs(2) => {
                    self.pending = Some((target, seq, start))
                }
                Ok(false) => {
                    messages.push(Notice::from("Вставка отменена, клавиши зажаты".to_string()))
                }
                Err(e) => messages.push(e.into()),
                Ok(true) => {}
            }
        }
        let done = self.worker.as_ref().is_some_and(JoinHandle::is_finished);
        let recorded = self.recorder.as_ref().is_some_and(|r| r.0.is_finished());
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                Event::Message(s) => messages.push(s.into()),
                Event::Notice(n) => messages.push(n),
                Event::Files(list) => {
                    let mut known = self
                        .shelf
                        .iter()
                        .map(|p| p.to_lowercase())
                        .collect::<std::collections::HashSet<_>>();
                    let old = self.shelf.len();
                    for path in list {
                        if self.shelf.len() >= 4096 {
                            break;
                        }
                        if exists(&path) && known.insert(path.to_lowercase()) {
                            self.shelf.push(path)
                        }
                    }
                    if self.shelf.len() != old {
                        self.save_shelf();
                    }
                }
                Event::Started(t) => {
                    self.recording = Some(t);
                    // Запись уходит в свой слот и освобождает место для инструментов.
                    self.recorder = self.worker.take().map(|w| (w, self.cancel.clone()));
                }
                Event::Color(hex) => {
                    self.colors.retain(|s| s != &hex);
                    self.colors.insert(0, hex.clone());
                    self.colors.truncate(12);
                    messages.push(
                        self.copy_text(&hex)
                            .map(|_| format!("Цвет скопирован · {hex}"))
                            .unwrap_or_else(|e| e)
                            .into(),
                    );
                }
                Event::Copy(data, notice) => messages.push(match self.put(data) {
                    Ok(()) => notice,
                    Err(e) => e.into(),
                }),
            }
        }
        // Слот мог освободиться выше, если запись только что началась.
        if done && self.worker.as_ref().is_some_and(JoinHandle::is_finished) {
            if self.worker.take().is_some_and(|w| w.join().is_err()) {
                messages.push("Ошибка захвата".to_string().into())
            }
        }
        if recorded {
            self.recording = None;
            if self.recorder.take().is_some_and(|r| r.0.join().is_err()) {
                messages.push("Ошибка записи".to_string().into())
            }
        }
        messages
    }
    pub fn run(&mut self, kind: &str) -> Res<()> {
        match kind {
            "plain" => return self.plain(),
            "record" if self.recorder.is_some() => {
                if let Some((_, stop)) = &self.recorder {
                    stop.store(true, Ordering::Release);
                }
                return Ok(());
            }
            "shots_folder" | "records_folder" => {
                let path = folder(&self.settings, kind == "records_folder")?;
                let explorer =
                    PathBuf::from(std::env::var_os("SystemRoot").ok_or("Нет SystemRoot")?)
                        .join("explorer.exe");
                return std::process::Command::new(explorer)
                    .arg(path)
                    .spawn()
                    .map(|_| ())
                    .map_err(fail);
            }
            "shot" | "ocr" | "qr" | "color" | "record" => {}
            _ => return Err("Неизвестный инструмент".into()),
        }
        if self.worker.is_some() {
            return Err("Сначала завершите выделение или запись".into());
        }
        self.cancel = Arc::default();
        let (stop, tx, cfg, tool) = (
            self.cancel.clone(),
            self.sender.clone(),
            self.settings.clone(),
            kind.to_owned(),
        );
        self.worker = Some(
            thread::Builder::new()
                .name("Захват".into())
                .spawn(move || {
                    let init = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
                    if let Err(e) = init {
                        let _ = tx.send(Event::Message(fail(e)));
                        return;
                    }
                    if let Err(e) = editor::select(&tool, &cfg, &tx, &stop) {
                        let _ = tx.send(Event::Message(e));
                    }
                    unsafe { RoUninitialize() }
                })
                .map_err(fail)?,
        );
        Ok(())
    }
}
impl Drop for Capture {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        unsafe {
            let _ = RemoveClipboardFormatListener(self.owner);
            if self.registered {
                let _ = RevokeDragDrop(self.owner);
            }
        }
        if let Some((t, stop)) = self.recorder.take() {
            stop.store(true, Ordering::Release);
            let _ = t.join();
        }
        if let Some(t) = self.worker.take() {
            let _ = t.join();
        }
    }
}
fn exists(path: &str) -> bool {
    std::path::Path::new(path).exists()
}
fn folder(cfg: &Value, video: bool) -> Res<PathBuf> {
    let s = cfg[if video {
        "recordFolder"
    } else {
        "screenshotFolder"
    }]
    .as_str()
    .unwrap_or("")
    .trim();
    let dir = if s.is_empty() {
        unsafe {
            let id = if video {
                FOLDERID_Videos
            } else {
                FOLDERID_Pictures
            };
            let ptr = SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).map_err(fail)?;
            let path = ptr.to_string().map_err(fail);
            CoTaskMemFree(Some(ptr.0.cast()));
            PathBuf::from(path?).join("DynamicIsland")
        }
    } else {
        PathBuf::from(s)
    };
    if !dir.is_absolute() {
        return Err("Нужен полный путь к папке".into());
    }
    std::fs::create_dir_all(&dir).map_err(fail)?;
    Ok(dir)
}
fn create_file(cfg: &Value, ext: &str) -> Res<(PathBuf, std::fs::File)> {
    let dir = folder(cfg, ext != "png")?;
    let title = if ext == "png" {
        "Скриншот"
    } else {
        "Запись"
    };
    let now = chrono::Local::now();
    for i in 0..1000 {
        let suffix = if i == 0 {
            String::new()
        } else {
            format!(" ({i})")
        };
        let path = dir.join(format!(
            "{title} {}{suffix}.{ext}",
            now.format("%Y-%m-%d %H-%M-%S")
        ));
        match std::fs::File::create_new(&path) {
            Ok(file) => return Ok((path, file)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(fail(e)),
        }
    }
    Err("Не удалось выбрать свободное имя".into())
}
