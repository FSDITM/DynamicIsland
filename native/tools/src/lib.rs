//! Локальные инструменты DynamicIsland. Вспомогательные окна сообщают
//! о результате через Event и не обращаются к окну островка.
mod calc;
mod command;
mod rich;
mod tests;
mod text;
mod time;
mod units;
mod windows_ui;
pub use tests::featuretest;
pub use text::{qr_png, transform};

use chrono::{Local, TimeDelta};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicIsize, Ordering},
        Arc, Mutex,
    },
    time::Instant,
};
use time::Entry;
use windows::Win32::System::Com::CoCreateGuid;

#[derive(Clone, Debug)]
pub enum Event {
    Changed,
    Toast(String),
    Alarm {
        title: String,
        subtitle: String,
        timer: bool,
    },
    Copy(String),
    Paste(u64),
    Action(String),
    City(String),
}

#[derive(Clone, Debug)]
pub struct Note {
    pub id: String,
    pub title: String,
    pub folder: String,
    pub updated: String,
}
#[derive(Clone, Debug)]
pub struct Reminder {
    pub id: String,
    pub text: String,
    pub when: String,
}

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct Document {
    id: String,
    folder: String,
    plain: String,
    updated: String,
    #[serde(default)]
    xaml: String,
    #[serde(default)]
    rtf: String,
    #[serde(flatten)]
    extra: HashMap<String, serde_json::Value>,
}
impl Document {
    fn summary(&self) -> Note {
        let line = self
            .plain
            .lines()
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or_default()
            .trim_start_matches(['☐', '☑', '•', ' ']);
        let title = if line.is_empty() {
            "Пустая заметка".into()
        } else {
            line.chars().take(200).collect()
        };
        Note {
            id: self.id.clone(),
            title,
            folder: self.folder.clone(),
            updated: self.updated.clone(),
        }
    }
}

fn id() -> Result<String, String> {
    unsafe {
        CoCreateGuid()
            .map(|g| format!("{g:?}"))
            .map_err(|e| e.to_string())
    }
}

fn load<T: serde::de::DeserializeOwned>(root: &Path, name: &str) -> Result<Vec<T>, String> {
    if !root.is_absolute() {
        return Err("Нет пути APPDATA".into());
    }
    for p in [root.join("rust").join(name), root.join(name)] {
        let data = match fs::read(&p) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{}: {e}", p.display())),
        };
        return serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data))
            .map_err(|e| format!("{}: {e}", p.display()));
    }
    Ok(vec![])
}

fn save<T: Serialize>(path: &Path, items: &[T]) -> Result<(), String> {
    let tmp = path.with_extension(format!("{}.tmp", id()?));
    fs::create_dir_all(path.parent().ok_or("Неверная папка")?).map_err(|e| e.to_string())?;
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)
        .map_err(|e| e.to_string())?;
    let result = (|| -> io::Result<()> {
        file.write_all(&serde_json::to_vec(items)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result.map_err(|e| format!("Не сохранено {}: {e}", path.display()))
}

struct Store<T> {
    path: PathBuf,
    items: Vec<T>,
    error: Option<String>,
}
impl<T: Serialize + serde::de::DeserializeOwned + Clone> Store<T> {
    fn new(root: &Path, name: &str) -> Self {
        let path = root.join("rust").join(name);
        match load(root, name) {
            Ok(items) => Self {
                items,
                path,
                error: None,
            },
            Err(e) => Self {
                items: vec![],
                path,
                error: Some(e),
            },
        }
    }
    // Изменение, сериализация и замена файла упорядочены одним мьютексом.
    fn change(&mut self, apply: impl FnOnce(&mut Vec<T>)) -> Result<(), String> {
        if let Some(e) = &self.error {
            return Err(e.clone());
        }
        let mut next = self.items.clone();
        apply(&mut next);
        save(&self.path, &next)?;
        self.items = next;
        Ok(())
    }
}

struct State {
    emit: Box<dyn Fn(Event) + Send + Sync>,
    docs: Mutex<Store<Document>>,
    alarms: Mutex<Store<Entry>>,
    timer: Mutex<Option<(Instant, u64)>>,
    index: command::Index,
    command: AtomicIsize,
    light: AtomicBool,
    editors: Mutex<HashMap<String, isize>>,
}
#[derive(Clone)]
pub struct Tools(Arc<State>);

impl Tools {
    pub fn new(emit: impl Fn(Event) + Send + Sync + 'static) -> Self {
        let root = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute());
        let base = root
            .as_deref()
            .unwrap_or(Path::new(""))
            .join("DynamicIsland");
        let mut docs = Store::new(&base, "notes.json");
        let mut alarms = Store::new(&base, "reminders.json");
        if root.is_none() {
            docs.error = Some("Нет пути APPDATA".into());
            alarms.error = docs.error.clone();
        }
        for e in [&docs.error, &alarms.error].into_iter().flatten() {
            emit(Event::Toast(e.clone()))
        }
        Self(Arc::new(State {
            emit: Box::new(emit),
            docs: Mutex::new(docs),
            alarms: Mutex::new(alarms),
            timer: Mutex::new(None),
            index: Default::default(),
            command: AtomicIsize::new(0),
            light: AtomicBool::new(false),
            editors: Mutex::new(HashMap::new()),
        }))
    }
    /// The main window resolves System/Light/Dark. Each editor applies the
    /// resolved theme on its own UI thread, including already open notes.
    pub fn set_light(&self, light: bool) {
        if self.0.light.swap(light, Ordering::AcqRel) == light {
            return;
        }
        let handles: Vec<_> = self.0.editors.lock().unwrap().values().copied().collect();
        let command = self.0.command.load(Ordering::Acquire);
        for hwnd in handles.into_iter().chain([command]).filter(|&h| h > 0) {
            windows_ui::refresh_theme(hwnd);
        }
    }

    fn emit(&self, e: Event) {
        (self.0.emit)(e)
    }
    fn result(&self, r: Result<(), String>) {
        self.emit(match r {
            Ok(()) => Event::Changed,
            Err(e) => Event::Toast(e),
        })
    }
    pub fn command(&self, prefill: &str, settings: &serde_json::Value, clips: Vec<(u64, String)>) {
        let prev = self
            .0
            .command
            .compare_exchange(0, -1, Ordering::AcqRel, Ordering::Acquire);
        if let Err(hwnd) = prev {
            if hwnd > 0 {
                windows_ui::close(hwnd);
            }
            return;
        }
        self.0.index.start();
        let search = settings["searchUrl"]
            .as_str()
            .unwrap_or("https://yandex.ru/search/?text={0}")
            .to_string();
        let mode = windows_ui::Mode::Command {
            prefill: prefill.into(),
            clips,
            search,
        };
        self.spawn(mode)
    }
    /// Не завершать процесс при сбое автосохранения. Обработчик WM_CLOSE
    /// каждого редактора подтверждает закрытие только после записи на диск.
    pub fn close_editors(&self) -> bool {
        let start = Instant::now();
        let mut requested = std::collections::HashSet::new();
        loop {
            let handles: Vec<_> = self.0.editors.lock().unwrap().values().copied().collect();
            let command = self.0.command.load(Ordering::Acquire);
            if handles.is_empty() && command == 0 {
                return true;
            }
            for h in handles.into_iter().chain([command]).filter(|h| *h > 0) {
                if requested.insert(h) {
                    windows_ui::close(h)
                }
            }
            if start.elapsed() >= std::time::Duration::from_secs(2) {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    pub fn edit(&self, id_: Option<&str>, folder: &str) {
        let doc = if let Some(key) = id_ {
            let doc = self
                .0
                .docs
                .lock()
                .unwrap()
                .items
                .iter()
                .find(|d| d.id == key)
                .cloned();
            let Some(doc) = doc else {
                self.emit(Event::Toast("Заметка не найдена".into()));
                return;
            };
            doc
        } else {
            let key = match id() {
                Ok(key) => key,
                Err(e) => return self.emit(Event::Toast(e)),
            };
            Document {
                id: key,
                folder: if folder.is_empty() {
                    "Заметки".to_string()
                } else {
                    folder.into()
                },
                ..Default::default()
            }
        };
        {
            let mut map = self.0.editors.lock().unwrap();
            if let Some(&hwnd) = map.get(&doc.id) {
                drop(map);
                if hwnd > 0 {
                    windows_ui::focus(hwnd)
                }
                return;
            }
            map.insert(doc.id.clone(), -1);
        }
        self.spawn(windows_ui::Mode::Note(doc))
    }
    fn spawn(&self, mode: windows_ui::Mode) {
        let this = self.clone();
        let key = mode.key();
        let done = move |tool: &Tools| match &key {
            Some(k) => {
                tool.0.editors.lock().unwrap().remove(k);
            }
            None => tool.0.command.store(0, Ordering::Release),
        };
        let finish = done.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("DynamicIsland · редактор".into())
            .spawn(move || {
                let result = windows_ui::run(this.clone(), mode);
                finish(&this);
                if let Err(e) = result {
                    this.emit(Event::Toast(e))
                }
            })
        {
            done(self);
            self.emit(Event::Toast(e.to_string()));
        }
    }
    pub fn notes(&self) -> Vec<Note> {
        let mut v = self
            .0
            .docs
            .lock()
            .unwrap()
            .items
            .iter()
            .map(Document::summary)
            .collect::<Vec<_>>();
        v.sort_by(|a, b| b.updated.cmp(&a.updated));
        v
    }
    fn write_note(&self, doc: &Document, deleted: bool) -> Result<(), String> {
        self.0.docs.lock().unwrap().change(|docs| {
            docs.retain(|d| d.id != doc.id);
            if !deleted {
                docs.push(doc.clone());
            }
        })?;
        self.emit(Event::Changed);
        Ok(())
    }
    pub fn reminders(&self) -> Vec<Reminder> {
        let mut v = self.0.alarms.lock().unwrap().items.clone();
        v.sort_by_key(|r| r.at);
        v.into_iter()
            .map(|r| Reminder {
                when: r.when(),
                id: r.id,
                text: r.text,
            })
            .collect()
    }
    fn add(&self, mut entry: Entry) -> Result<(), String> {
        entry.id = id()?;
        self.0
            .alarms
            .lock()
            .unwrap()
            .change(|list| list.push(entry))?;
        self.emit(Event::Changed);
        Ok(())
    }
    pub fn snooze(&self, text: &str) {
        if let Err(e) = self.add(Entry {
            id: String::new(),
            text: text.into(),
            at: Local::now().naive_local() + TimeDelta::minutes(10),
            repeat: 0,
            days_mask: 0,
        }) {
            self.emit(Event::Toast(e))
        }
    }
    pub fn remove(&self, key: &str) {
        let result = self
            .0
            .alarms
            .lock()
            .unwrap()
            .change(|list| list.retain(|r| r.id != key));
        self.result(result)
    }
    pub fn start_timer(&self, minutes: u32) {
        self.start_seconds(u64::from(minutes) * 60)
    }
    fn start_seconds(&self, secs: u64) {
        if secs == 0 {
            return;
        }
        *self.0.timer.lock().unwrap() = Some((Instant::now(), secs));
        self.emit(Event::Changed)
    }
    pub fn stop_timer(&self) {
        *self.0.timer.lock().unwrap() = None;
        self.emit(Event::Changed)
    }
    pub fn timer(&self) -> Option<(String, f32)> {
        self.0.timer.lock().unwrap().map(|(start, total)| {
            let elapsed = start.elapsed().as_secs();
            (
                time::span(total.saturating_sub(elapsed)),
                (elapsed as f32 / total as f32).min(1.),
            )
        })
    }
    pub fn tick(&self) {
        let mut timer = self.0.timer.lock().unwrap();
        if let Some((start, total)) = *timer {
            if start.elapsed().as_secs() >= total {
                *timer = None;
                drop(timer);
                self.emit(Event::Alarm {
                    title: "Таймер".into(),
                    subtitle: format!("Время вышло · {}", time::span(total)),
                    timer: true,
                });
            } else {
                drop(timer);
                self.emit(Event::Changed)
            }
        } else {
            drop(timer)
        }
        let mut alarms = self.0.alarms.lock().unwrap();
        if alarms.items.is_empty() {
            return;
        }
        let now = Local::now().naive_local();
        let due: Vec<_> = alarms
            .items
            .iter()
            .filter(|e| e.at <= now)
            .cloned()
            .collect();
        if due.is_empty() {
            return;
        }
        let advance = |all: &mut Vec<Entry>| {
            all.retain_mut(|e| {
                if e.at > now {
                    return true;
                }
                let mask = match e.repeat {
                    1 => 127,
                    2 => e.days_mask,
                    _ => return false,
                };
                if let Some(next) = time::next(now, mask, e.at.time()) {
                    e.at = next;
                    true
                } else {
                    false
                }
            })
        };
        let result = alarms.change(advance);
        if result.is_err() {
            // На заполненном диске всё равно выдаём сигнал. Сохранённые напоминания
            // могут повториться при перезапуске, но сигнал не исчезает.
            advance(&mut alarms.items);
        }
        drop(alarms);
        if let Err(e) = result {
            self.emit(Event::Toast(e));
        }
        for e in due {
            let subtitle = if now - e.at > TimeDelta::minutes(2) {
                format!("Пропущено · было {}", e.at.format("%d.%m, %H:%M"))
            } else {
                "Напоминание".into()
            };
            self.emit(Event::Alarm {
                title: e.text,
                subtitle,
                timer: false,
            })
        }
        self.emit(Event::Changed)
    }
}
