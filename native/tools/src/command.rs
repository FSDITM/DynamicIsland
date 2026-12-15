use crate::{calc, time, units, Event, Tools};
use chrono::Local;
use regex::Regex;
use std::{
    os::windows::{fs::MetadataExt, process::CommandExt},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use windows::{
    core::{w, GUID, HSTRING, PCWSTR, PWSTR},
    Win32::{
        System::{Com::*, SystemInformation::GetSystemDirectoryW},
        UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Program,
    File,
    Recent,
    Store,
    Folder,
}

#[derive(Clone)]
pub(crate) struct Entry {
    name: String,
    lower: String,
    initials: String,
    path: String,
    kind: Kind,
}
impl Entry {
    fn new(name: String, path: String, kind: Kind) -> Self {
        let lower = name.to_lowercase();
        let initials = lower
            .split([' ', '-', '_', '.'])
            .filter_map(|s| s.chars().next())
            .collect();
        Self {
            name,
            lower,
            initials,
            path,
            kind,
        }
    }
    fn score(&self, q: &str) -> u8 {
        let score = if self.lower == q {
            100
        } else if self.lower.starts_with(q) {
            80
        } else if let Some(i) = self.lower.find(q) {
            if self.lower[..i].ends_with(char::is_alphanumeric) {
                50
            } else {
                65
            }
        } else if self.initials.starts_with(q) {
            40
        } else if q.contains(' ') && q.split_whitespace().all(|w| self.lower.contains(w)) {
            35
        } else {
            return 0;
        };
        score + if self.kind == Kind::Recent { 10 } else { 0 }
    }
    fn activate(self, ctrl: bool, shift: bool) -> Result<(), String> {
        if self.kind == Kind::Store {
            return open(&format!("shell:AppsFolder\\{}", self.path), false);
        }
        if ctrl && !(shift && self.kind == Kind::Program) {
            let explorer = system_path()?
                .parent()
                .ok_or("Не найдена папка Windows")?
                .join("explorer.exe");
            Command::new(explorer)
                .raw_arg(format!("/select,\"{}\"", self.path))
                .spawn()
                .map_err(|e| e.to_string())?;
            return Ok(());
        }
        open(&self.path, ctrl && shift && self.kind == Kind::Program)
    }
}

fn system_path() -> Result<PathBuf, String> {
    let mut buf = [0u16; 32768];
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    if n == 0 || n >= buf.len() {
        return Err("Папка System32 недоступна".into());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&buf[..n])))
}

fn open(path: &str, admin: bool) -> Result<(), String> {
    let verb = if admin { w!("runas") } else { w!("open") };
    let result = unsafe {
        ShellExecuteW(
            None,
            verb,
            &HSTRING::from(path),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as usize <= 32 {
        Err(format!("Не удалось открыть, код {}", result.0 as usize))
    } else {
        Ok(())
    }
}

fn shell(powershell: bool, cmd: &str) -> Result<(), String> {
    let system = system_path()?;
    let mut start = Command::new(if powershell {
        system.join(r"WindowsPowerShell\v1.0\powershell.exe")
    } else {
        system.join("cmd.exe")
    });
    start.creation_flags(0x10); // CREATE_NEW_CONSOLE
    if powershell {
        start.args(["-NoLogo", "-NoProfile", "-NoExit", "-Command", cmd]);
    } else {
        start.raw_arg("/D /K ").raw_arg(cmd);
    }
    start
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("Ошибка запуска: {e}"))
}

unsafe fn take_string(s: PWSTR) -> Option<String> {
    let result = s.to_string().ok();
    CoTaskMemFree(Some(s.0.cast()));
    result
}
fn folder(guid: GUID) -> Option<PathBuf> {
    unsafe {
        take_string(SHGetKnownFolderPath(&guid, KF_FLAG_DONT_VERIFY, None).ok()?).map(PathBuf::from)
    }
}

unsafe fn store_apps(entries: &mut Vec<Entry>) -> windows::core::Result<()> {
    let shell: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
    let items: IEnumShellItems = shell.BindToHandler(None, &BHID_EnumItems)?;
    loop {
        let mut buf = [None];
        items.Next(&mut buf, None)?;
        let Some(app) = buf[0].take() else { break };
        let get = |kind| take_string(app.GetDisplayName(kind).ok()?);
        if let (Some(name), Some(id)) = (get(SIGDN_NORMALDISPLAY), get(SIGDN_PARENTRELATIVEPARSING))
        {
            if id.contains('!')
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || ".!-_".contains(c))
                && !name.is_empty()
            {
                entries.push(Entry::new(name, id, Kind::Store))
            }
        }
    }
    Ok(())
}

fn scan(into: &mut Vec<Entry>, p: &Path, depth: u8, kind: Kind) {
    if depth > 5 || into.len() >= 80000 {
        return;
    }
    let Ok(dir) = std::fs::read_dir(p) else {
        return;
    };
    for item in dir.flatten() {
        if into.len() >= 80000 {
            break;
        }
        let Ok(info) = item.metadata() else { continue };
        if info.file_attributes() & (2 | 4 | 1024) != 0 {
            continue;
        }
        let path = item.path();
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        let Some(file) = path.to_str() else { continue };
        if info.is_dir() {
            if matches!(
                name.to_lowercase().as_str(),
                ".git"
                    | "node_modules"
                    | "target"
                    | "bin"
                    | "obj"
                    | "appdata"
                    | ".venv"
                    | "venv"
                    | "__pycache__"
                    | ".vs"
            ) {
                continue;
            }
            if kind == Kind::File {
                into.push(Entry::new(name.into(), file.into(), Kind::Folder))
            }
            if kind != Kind::Recent {
                scan(into, &path, depth + 1, kind)
            }
        } else if kind == Kind::File {
            into.push(Entry::new(name.into(), file.into(), kind))
        } else if name.to_lowercase().ends_with(".lnk")
            && !name.to_lowercase().contains("uninstall")
            && !name.to_lowercase().contains("удалить")
        {
            into.push(Entry::new(name[..name.len() - 4].into(), file.into(), kind))
        }
    }
}

#[derive(Default)]
struct Data {
    building: bool,
    updated: Option<Instant>,
    entries: Arc<Vec<Entry>>,
}
#[derive(Default, Clone)]
pub(crate) struct Index(Arc<Mutex<Data>>);
impl Index {
    pub fn start(&self) {
        let mut data = self.0.lock().unwrap();
        if data.building
            || data
                .updated
                .is_some_and(|i| i.elapsed() < Duration::from_secs(600))
        {
            return;
        }
        data.building = true;
        drop(data);
        let this = self.clone();
        if std::thread::Builder::new()
            .name("Индекс программ".into())
            .spawn(move || {
                let mut entries = vec![];
                let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
                for guid in [FOLDERID_Programs, FOLDERID_CommonPrograms] {
                    if let Some(p) = folder(guid) {
                        scan(&mut entries, &p, 0, Kind::Program)
                    }
                }
                if com {
                    unsafe {
                        let _ = store_apps(&mut entries);
                    }
                }
                let mut seen = std::collections::HashSet::new();
                entries.retain(|e| seen.insert(e.lower.clone()));
                let mut recent = vec![];
                if let Some(p) = folder(FOLDERID_Recent) {
                    scan(&mut recent, &p, 0, Kind::Recent)
                }
                recent.sort_by_cached_key(|e| {
                    std::cmp::Reverse(std::fs::metadata(&e.path).and_then(|m| m.modified()).ok())
                });
                entries.extend(recent.into_iter().take(60));
                this.0.lock().unwrap().entries = Arc::new(entries.clone());
                for guid in [
                    FOLDERID_Desktop,
                    FOLDERID_Documents,
                    FOLDERID_Downloads,
                    FOLDERID_Pictures,
                    FOLDERID_Videos,
                    FOLDERID_Music,
                ] {
                    if let Some(p) = folder(guid) {
                        scan(&mut entries, &p, 0, Kind::File)
                    }
                }
                if com {
                    unsafe { CoUninitialize() }
                }
                let mut data = this.0.lock().unwrap();
                data.entries = Arc::new(entries);
                data.updated = Some(Instant::now());
                data.building = false;
            })
            .is_err()
        {
            self.0.lock().unwrap().building = false
        }
    }
    pub fn status(&self) -> (bool, usize) {
        let data = self.0.lock().unwrap();
        (data.building, data.entries.len())
    }
    fn search(&self, q: &str, out: &mut Vec<Row>) {
        let entries = self.0.lock().unwrap().entries.clone();
        let mut apps = Vec::new();
        let mut files = Vec::new();
        let single = q.chars().nth(1).is_none();
        for entry in entries.iter() {
            let app = matches!(entry.kind, Kind::Program | Kind::Store);
            if !app && single {
                continue;
            }
            let score = entry.score(q);
            if score == 0 {
                continue;
            }
            let key = (100 + 10 - score, entry.name.len());
            let (v, count) = if app { (&mut apps, 6) } else { (&mut files, 5) };
            let i = v.partition_point(|(k, _)| *k <= key);
            if i < count {
                v.insert(i, (key, entry));
                v.truncate(count)
            }
        }
        for (_, e) in apps.into_iter().chain(files) {
            let hint = match e.kind {
                Kind::Program => {
                    "Программа · Ctrl+Enter — в папке · Ctrl+Shift+Enter — от администратора".into()
                }
                Kind::Store => "Программа из Microsoft Store".into(),
                _ => e.path.clone(),
            };
            out.push(Row::new(&e.name, hint, Action::Launch(e.clone())));
        }
    }
}

#[derive(Clone)]
pub enum Action {
    Hint,
    Copy(String),
    Paste(u64),
    Main(String),
    City(String),
    Timer(u64),
    Reminder(time::Entry),
    Shell(bool, String),
    Launch(Entry),
    Url(String),
    Convert(f64, String, String),
}
#[derive(Clone)]
pub struct Row {
    pub title: String,
    pub hint: String,
    pub action: Action,
}
impl Row {
    pub fn new(title: impl Into<String>, hint: impl Into<String>, action: Action) -> Self {
        Self {
            title: title.into(),
            hint: hint.into(),
            action,
        }
    }
    pub fn copy(s: String) -> Self {
        Self::new(
            format!("= {s}"),
            "Enter — скопировать результат",
            Action::Copy(s),
        )
    }
    pub fn confirm(&self, admin: bool) -> bool {
        match &self.action {
            Action::Main(s) => matches!(s.as_str(), "shutdown" | "restart"),
            Action::Launch(e) => admin && e.kind == Kind::Program,
            Action::Shell(..) => true,
            _ => false,
        }
    }
    pub fn run(self, tool: &Tools, ctrl: bool, shift: bool) {
        let result = match self.action {
            Action::Hint | Action::Convert(..) => return,
            Action::Copy(s) => {
                tool.emit(Event::Copy(s));
                return;
            }
            Action::Paste(i) => {
                tool.emit(Event::Paste(i));
                return;
            }
            Action::City(s) => {
                tool.emit(Event::City(s));
                return;
            }
            Action::Main(s) if s == "newnote" => {
                tool.edit(None, "Заметки");
                return;
            }
            Action::Main(s) => {
                tool.emit(Event::Action(s));
                return;
            }
            Action::Timer(n) => {
                tool.start_seconds(n);
                tool.emit(Event::Toast("Таймер запущен".into()));
                return;
            }
            Action::Reminder(r) => {
                let when = r.when();
                tool.add(r)
                    .map(|_| tool.emit(Event::Toast(format!("Напомню {when}"))))
            }
            Action::Launch(e) => e.activate(ctrl, shift),
            Action::Shell(ps, s) => shell(ps, &s),
            Action::Url(s) => open(&s, false),
        };
        if let Err(e) = result {
            tool.emit(Event::Toast(e))
        }
    }
}

pub fn query(input: &str, search: &str, clips: &[(u64, String)], index: &Index) -> Vec<Row> {
    let q = input.trim();
    if q.is_empty() || q.len() > 4096 {
        return vec![];
    }
    if let Some(command) = q.strip_prefix('>') {
        let command = command.trim();
        if command.is_empty() {
            return vec![];
        }
        return vec![
            Row::new(
                command,
                "PowerShell · Enter дважды для запуска",
                Action::Shell(true, command.into()),
            ),
            Row::new(
                command,
                "cmd · Enter дважды для запуска",
                Action::Shell(false, command.into()),
            ),
        ];
    }
    let lower = q.to_lowercase();
    let first = lower.split_whitespace().next().unwrap_or_default();
    let rest = q
        .split_once(char::is_whitespace)
        .map(|(_, s)| s.trim())
        .unwrap_or_default();
    for p in ["таймер", "timer", "засеки"] {
        if let Some(t) = lower.strip_prefix(p) {
            return vec![if let Some(secs) = time::duration(t) {
                Row::new(
                    format!("Таймер на {}", time::span(secs)),
                    "Enter — запустить",
                    Action::Timer(secs),
                )
            } else {
                Row::new(
                    "Таймер",
                    "Например, таймер 10 мин, таймер 1:30, timer 25m",
                    Action::Hint,
                )
            }];
        }
    }
    if time::suggest(q) {
        if let Some(r) = time::parse(q, Local::now().naive_local()) {
            return vec![Row::new(
                r.text.clone(),
                format!("Напомнить {} · Enter — сохранить", r.when()),
                Action::Reminder(r),
            )];
        }
        if time::explicit(q) {
            return vec![Row::new(
                "Напоминание",
                "Например, напомни позвонить маме завтра в 9",
                Action::Hint,
            )];
        }
    }
    let mut rows = vec![];
    if !rest.is_empty() {
        if matches!(first, "город" | "city")
            || first == "погода" && rest.to_lowercase().starts_with("в ")
        {
            let city = if first == "погода" {
                rest[3..].trim()
            } else {
                rest
            };
            return vec![Row::new(
                format!("Погода · {city}"),
                "Enter — найти город",
                Action::City(city.into()),
            )];
        }
        if matches!(first, "буфер" | "кб" | "clip" | "clipboard") {
            let needle = rest.to_lowercase();
            for (id, s) in clips
                .iter()
                .filter(|(_, s)| s.to_lowercase().contains(&needle))
                .take(8)
            {
                let words = s.split_whitespace().take(100).collect::<Vec<_>>();
                rows.push(Row::new(
                    words.join(" ").chars().take(100).collect::<String>(),
                    "Из буфера · Enter — вставить",
                    Action::Paste(*id),
                ));
            }
            return rows;
        }
    }
    if let Some(v) = calc::calculate(q) {
        rows.push(Row::copy(calc::number(v, 10)))
    }
    if let Some(c) = units::convert(q) {
        rows.push(match c {
            units::Conversion::Done(s) => Row::copy(s),
            units::Conversion::Currency(n, a, b) => {
                Row::new("Получаю курс валют…", "Курс ЦБ", Action::Convert(n, a, b))
            }
        })
    }
    if q.chars().nth(1).is_some() {
        for (names, title, cmd) in SYSTEM {
            if names.iter().any(|name| name.starts_with(&lower)) {
                rows.push(Row::new(
                    *title,
                    "Системная команда",
                    Action::Main(cmd.to_string()),
                ));
            }
        }
    }
    index.search(&lower, &mut rows);
    // Сайт и поиск в интернете не должны пропадать из-за лимита строк.
    let mut tail = vec![];
    static DOMAIN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(?:https?://\S+|[\p{L}][\w-]*(?:\.[\w-]+)*\.[\p{L}]{2,63}(?:/\S*)?)$")
            .unwrap()
    });
    if DOMAIN.is_match(q) {
        let link = if lower.starts_with("https://") || lower.starts_with("http://") {
            q.into()
        } else {
            format!("https://{q}")
        };
        tail.push(Row::new(
            format!("Открыть {q}"),
            "Сайт в браузере",
            Action::Url(link),
        ))
    }
    if search.starts_with("https://")
        && search.contains("{0}")
        && !search.contains(['\0', '\r', '\n', ' '])
    {
        let url = search.replace("{0}", &urlencoding::encode(q));
        tail.push(Row::new(
            format!("Искать в интернете · {q}"),
            "Enter — открыть в браузере",
            Action::Url(url),
        ))
    }
    rows.truncate(9 - tail.len());
    rows.extend(tail);
    rows
}
const SYSTEM: &[(&[&str], &str, &str)] = &[
    (
        &["wifi", "wi-fi", "вайфай", "вай-фай", "вайфай"],
        "Wi-Fi: включить или выключить",
        "wifi",
    ),
    (
        &["bluetooth", "блютуз", "блютус", "bt"],
        "Bluetooth: включить или выключить",
        "bt",
    ),
    (
        &[
            "theme",
            "dark",
            "тема",
            "темная",
            "тёмная",
            "светлая",
            "dark mode",
        ],
        "Переключить тёмную тему Windows",
        "theme",
    ),
    (
        &["lock", "блокировка", "заблокировать", "блок"],
        "Заблокировать компьютер",
        "lock",
    ),
    (
        &["sleep", "сон", "спать", "спящий"],
        "Спящий режим",
        "sleep",
    ),
    (
        &["restart", "reboot", "перезагрузка", "перезагрузить"],
        "Перезагрузить компьютер",
        "restart",
    ),
    (
        &["shutdown", "выключение", "выключить", "завершение"],
        "Выключить компьютер",
        "shutdown",
    ),
    (
        &["settings", "настройки", "параметры острова"],
        "Настройки DynamicIsland",
        "settings",
    ),
    (
        &["clipboard", "буфер", "буфер обмена"],
        "Открыть историю буфера обмена",
        "tab1",
    ),
    (&["shelf", "полка"], "Открыть полку с файлами", "tab2"),
    (&["notes", "заметки", "заметка"], "Открыть заметки", "tab4"),
    (
        &["new note", "новая заметка", "создать заметку", "note"],
        "Создать новую заметку",
        "newnote",
    ),
    (
        &["controls", "управление"],
        "Открыть управление системой",
        "tab5",
    ),
    (&["weather", "погода"], "Открыть погоду", "tab6"),
    (
        &["screenshot", "скриншот", "снимок"],
        "Снимок области экрана",
        "cap:shot",
    ),
    (
        &["ocr", "распознать", "текст с экрана"],
        "Распознать текст с экрана",
        "cap:ocr",
    ),
    (
        &["color", "цвет", "пипетка"],
        "Пипетка: взять цвет с экрана",
        "cap:color",
    ),
    (
        &["qr", "кьюар", "кюар"],
        "Считать QR-код с экрана",
        "cap:qr",
    ),
    (
        &["record", "запись", "запись экрана"],
        "Запись экрана",
        "cap:record",
    ),
];
