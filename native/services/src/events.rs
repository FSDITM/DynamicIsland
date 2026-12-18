use super::*;
use notify::{
    event::{ModifyKind, RenameMode},
    EventKind, Watcher,
};
use serde_json::json;
use std::{
    fs,
    io::Read,
    net::{Ipv4Addr, TcpStream},
    path::{Path, PathBuf},
};
use tungstenite::{protocol::WebSocketConfig, Message, WebSocket};
use windows::Win32::{
    Globalization::{GetLocaleInfoW, LOCALE_SISO639LANGNAME, LOCALE_SNATIVELANGUAGENAME},
    System::Com::CoTaskMemFree,
    UI::{
        Input::KeyboardAndMouse::{GetKeyState, GetKeyboardLayout, VK_CAPITAL},
        Shell::{FOLDERID_Downloads, SHGetKnownFolderPath, KF_FLAG_DEFAULT},
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
};
use winreg::{enums::*, RegKey};
fn in_use(capability: &str) -> bool {
    for suffix in ["", r"\NonPackaged"] {
        let p = format!(
            r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\{capability}{suffix}"
        );
        let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(p) else {
            continue;
        };
        for app in key.enum_keys().filter_map(Result::ok) {
            if app == "NonPackaged" {
                continue;
            }
            let Ok(info) = key.open_subkey(app) else {
                continue;
            };
            let start = info.get_value::<u64, _>("LastUsedTimeStart").unwrap_or(0);
            if start > 0 && info.get_value::<u64, _>("LastUsedTimeStop").unwrap_or(0) < start {
                return true;
            }
        }
    }
    false
}
fn partial(path: &Path) -> bool {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "crdownload" | "part" | "opdownload" | "download" | "partial"
    )
}
fn size(bytes: u64) -> String {
    let mut value = bytes as f64;
    for unit in ["Б", "КБ", "МБ", "ГБ"] {
        if value < 1024. {
            return if value < 10. {
                format!("{value:.1} {unit}")
            } else {
                format!("{value:.0} {unit}")
            };
        }
        value /= 1024.;
    }
    format!("{value:.1} ТБ")
}
fn downloads() -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let dir = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        dir.map(PathBuf::from)
    }
}
#[derive(Default)]
struct Downloads {
    parts: BTreeMap<PathBuf, Instant>,
    old: Option<Instant>,
}
impl Downloads {
    fn change(&mut self, h: &Shared, event: notify::Event) {
        for path in event.paths {
            match event.kind {
                EventKind::Remove(_) => {
                    self.parts.remove(&path);
                }
                EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
                    self.parts.remove(&path);
                    self.old = partial(&path).then(Instant::now);
                }
                EventKind::Modify(ModifyKind::Name(RenameMode::Both))
                    if partial(&path) && !path.exists() =>
                {
                    self.parts.remove(&path);
                    self.old = Some(Instant::now());
                }
                _ if partial(&path) => {
                    if self.parts.len() < 1024 || self.parts.contains_key(&path) {
                        self.parts.insert(path, Instant::now());
                    }
                    self.old = None;
                }
                EventKind::Modify(ModifyKind::Name(RenameMode::To | RenameMode::Both)) => {
                    if self
                        .old
                        .take()
                        .is_some_and(|t| t.elapsed() < Duration::from_secs(2))
                        && h.enabled("eventDownloads")
                    {
                        if let Ok(meta) = path.metadata() {
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            let click = Some("reveal".to_string());
                            h.post(Card {
                                kind: CardKind::Download,
                                title: "Файл загружен".into(),
                                subtitle: format!("{name} · {}", size(meta.len())),
                                seconds: 5.,
                                file: Some(path),
                                click,
                                ..Default::default()
                            });
                        }
                    }
                }
                _ => (),
            }
        }
    }
    fn total(&mut self) -> String {
        let mut bytes = 0u64;
        self.parts.retain(|p, t| {
            if t.elapsed() > Duration::from_secs(12) {
                return false;
            }
            if let Ok(meta) = p.metadata() {
                bytes = bytes.saturating_add(meta.len());
                true
            } else {
                false
            }
        });
        if self.parts.is_empty() {
            String::new()
        } else {
            size(bytes)
        }
    }
}
fn monitor(h: &Hub) -> Option<(notify::RecommendedWatcher, Arc<Mutex<Downloads>>)> {
    let data = Arc::new(Mutex::new(Downloads::default()));
    let parts = data.clone();
    let weak = Arc::downgrade(h);
    let mut watcher = notify::recommended_watcher(move |result: notify::Result<notify::Event>| {
        if let (Ok(event), Some(h)) = (result, weak.upgrade()) {
            if !h.stopped() {
                parts.lock().unwrap().change(&h, event)
            }
        }
    })
    .ok()?;
    watcher
        .watch(&downloads()?, notify::RecursiveMode::NonRecursive)
        .ok()?;
    Some((watcher, data))
}
fn text(p: &Path) -> Option<String> {
    let mut data = String::new();
    fs::File::open(p)
        .ok()?
        .take(512 * 1024)
        .read_to_string(&mut data)
        .ok()?;
    Some(data)
}
fn field<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let mut parts = line.split('"');
    parts.next()?;
    if parts.next() != Some(key) {
        return None;
    }
    parts.nth(1)
}
fn steam_progress(previous: &mut Option<(u64, u64)>, total: u64, done: u64) -> String {
    // Ожидающее обновление тоже попадает в манифест. Сравниваем два замера.
    let old = std::mem::replace(previous, (total > 0).then_some((total, done)));
    if !old.is_some_and(|(size, bytes)| size == total && done > bytes) || done >= total {
        return String::new();
    }
    let percent = done as u128 * 100 / total as u128;
    if percent == 0 { "Steam <1%".into() } else { format!("Steam {percent}%") }
}

fn steam(previous: &mut Option<(u64, u64)>) -> String {
    let base = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Valve\Steam")
        .and_then(|k| k.get_value::<String, _>("SteamPath"));
    let Ok(dir) = base else { return String::new() };
    let primary = PathBuf::from(dir).join("steamapps");
    let mut roots = vec![primary.clone()];
    if let Some(data) = text(&primary.join("libraryfolders.vdf")) {
        for folder in data.lines().filter_map(|line| field(line, "path")).take(64) {
            let folder = PathBuf::from(folder.replace(r"\\", r"\")).join("steamapps");
            if !roots.contains(&folder)
                && folder.is_absolute()
                && !folder.to_string_lossy().starts_with('\\')
            {
                roots.push(folder)
            }
        }
    }
    let (mut total, mut done) = (0u64, 0u64);
    for root in roots {
        let Ok(files) = fs::read_dir(root) else {
            continue;
        };
        for item in files.filter_map(Result::ok) {
            let name = item.file_name();
            let n = name.to_string_lossy();
            if !n.starts_with("appmanifest_") || !n.ends_with(".acf") {
                continue;
            }
            let Some(data) = text(&item.path()) else {
                continue;
            };
            let number = |key: &str| {
                data.lines()
                    .find_map(|line| field(line, key))
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or_default()
            };
            if number("StateFlags") & 2 == 0 {
                continue;
            }
            let size = number("BytesToDownload");
            total = total.saturating_add(size);
            done = done.saturating_add(number("BytesDownloaded").min(size));
        }
    }
    steam_progress(previous, total, done)
}
fn language(lang: u32) -> Option<KeyChange> {
    let field = |key| {
        let mut buf = [0u16; 128];
        let len = unsafe { GetLocaleInfoW(lang, key, Some(&mut buf)) };
        (len > 1).then(|| String::from_utf16_lossy(&buf[..len as usize - 1]))
    };
    let code = field(LOCALE_SISO639LANGNAME)?.to_uppercase();
    let raw = field(LOCALE_SNATIVELANGUAGENAME).unwrap_or_default();
    let mut chars = raw.chars();
    let name = match chars.next() {
        Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
        None => String::new(),
    };
    Some(KeyChange::Language { code, name })
}

pub(super) fn run(h: Hub, rx: Rx, _: Tx) {
    let mut last_layout = None;
    let mut last_caps = None;
    let mut last_steam = None;
    let mut next = Instant::now();
    let mut next_steam = next;
    let mut watcher = None;
    while !h.stopped() {
        let mut change = None;
        let mut caps_update = None;
        if h.enabled("eventCaps") {
            let caps = unsafe { GetKeyState(VK_CAPITAL.0 as i32) } & 1 != 0;
            let previous = last_caps.replace(caps);
            if previous != Some(caps) {
                caps_update = Some(caps);
                if previous.is_some() {
                    change = Some(KeyChange::Caps(caps));
                }
            }
        } else if last_caps.take().is_some() {
            caps_update = Some(false);
        }
        if h.enabled("eventLayout") {
            unsafe {
                let hwnd = GetForegroundWindow();
                let thread = GetWindowThreadProcessId(hwnd, None);
                let lang = (GetKeyboardLayout(thread).0 as usize & 0xffff) as u32;
                if last_layout
                    .replace((hwnd, lang))
                    .is_some_and(|(prev, key)| prev == hwnd && key != lang)
                {
                    change = language(lang).or(change);
                }
            }
        } else {
            last_layout = None;
        }
        // Состояние клавиатуры не должно ждать в очереди системных уведомлений.
        if change.is_some() || caps_update.is_some() {
            h.update(|s| {
                if let Some(on) = caps_update {
                    s.caps_on = on;
                }
                if let Some(event) = change {
                    s.keyboard = Some((Instant::now(), event));
                }
            });
        }
        if Instant::now() >= next {
            let enabled = h.enabled("eventMicCam");
            h.chip(
                80,
                if enabled && in_use("microphone") {
                    "Микр."
                } else {
                    ""
                },
            );
            h.chip(
                85,
                if enabled && in_use("webcam") {
                    "Камера"
                } else {
                    ""
                },
            );
            if h.enabled("eventDownloads") {
                if watcher.is_none() {
                    watcher = monitor(&h);
                }
                if let Some((_, parts)) = &watcher {
                    h.chip(70, parts.lock().unwrap().total());
                }
            } else {
                watcher = None;
                h.chip(70, "");
            }
            next = Instant::now() + Duration::from_millis(2500);
        }
        if Instant::now() >= next_steam {
            h.chip(
                50,
                if h.enabled("eventSteam") {
                    steam(&mut last_steam)
                } else {
                    last_steam = None;
                    String::new()
                },
            );
            next_steam = Instant::now() + Duration::from_secs(13);
        }
        let wait = if h.enabled("eventCaps") || h.enabled("eventLayout") {
            Duration::from_millis(300)
        } else {
            Duration::from_millis(2500)
        };
        match rx.recv_timeout(wait) {
            Ok(Cmd::Stop) => break,
            Ok(_) => {
                next = Instant::now();
                next_steam = next
            }
            _ => (),
        }
    }
}
type Obs = WebSocket<TcpStream>;
fn receive(ws: &mut Obs) -> Option<Value> {
    for _ in 0..6 {
        match ws.read().ok()? {
            Message::Text(s) => return serde_json::from_str(&s).ok(),
            Message::Ping(_) | Message::Pong(_) => continue,
            _ => break,
        }
    }
    None
}
fn status(ws: &mut Obs, kind: &str) -> Option<bool> {
    let request = json!({"op":6,"d":{"requestType":kind,"requestId":kind}});
    ws.send(Message::Text(request.to_string().into())).ok()?;
    for _ in 0..6 {
        let reply = receive(ws)?;
        if reply["op"] == 7 && reply["d"]["requestId"] == kind {
            return reply["d"]["responseData"]["outputActive"].as_bool();
        }
    }
    None
}
fn watch_obs(h: &Shared, rx: &Rx) -> Option<()> {
    let stream = TcpStream::connect_timeout(
        &(Ipv4Addr::LOCALHOST, 4455).into(),
        Duration::from_millis(400),
    )
    .ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    stream
        .set_write_timeout(Some(Duration::from_secs(2)))
        .ok()?;
    let cfg = WebSocketConfig::default()
        .max_message_size(Some(65536))
        .max_frame_size(Some(65536));
    let (mut ws, _) =
        tungstenite::client::client_with_config("ws://127.0.0.1:4455", stream, Some(cfg)).ok()?;
    let hello = receive(&mut ws)?;
    if hello["op"] != 0 || hello["d"].get("authentication").is_some() {
        return None;
    }
    let identify = json!({"op":1,"d":{"rpcVersion":1,"eventSubscriptions":0}});
    ws.send(Message::Text(identify.to_string().into())).ok()?;
    if receive(&mut ws)?["op"] != 2 {
        return None;
    }
    while !h.stopped() && h.enabled("eventRecording") {
        let rec = status(&mut ws, "GetRecordStatus")?;
        let live = status(&mut ws, "GetStreamStatus")?;
        h.chip(95, if rec { "OBS ●" } else { "" });
        h.chip(96, if live { "LIVE" } else { "" });
        if let Ok(Cmd::Stop) = rx.recv_timeout(Duration::from_secs(2)) {
            break;
        }
    }
    Some(())
}
pub(super) fn obs(h: Hub, rx: Rx, _: Tx) {
    while !h.stopped() {
        if h.enabled("eventRecording") {
            watch_obs(&h, &rx);
        }
        h.chip(95, "");
        h.chip(96, "");
        if h.stopped() || matches!(rx.recv_timeout(Duration::from_secs(15)), Ok(Cmd::Stop)) {
            break;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_language_names_for_key_badges() {
        for (locale, short, native) in [(0x0419, "RU", "Русский"), (0x0409, "EN", "English")] {
            assert_eq!(language(locale), Some(KeyChange::Language {
                code: short.into(), name: native.into()
            }));
        }
    }

    #[test]
    fn steam_requires_measured_progress() {
        let mut last = None;
        for (total, done, expected) in [
            (1000, 0, ""), (1000, 0, ""), (1000, 2, "Steam <1%"),
            (1000, 120, "Steam 12%"), (1000, 120, ""), (1000, 0, ""),
            (2000, 300, ""), (2000, 2000, ""), (0, 0, ""), (1000, 350, ""),
        ] {
            assert_eq!(steam_progress(&mut last, total, done), expected);
        }
    }

    #[test]
    fn file_events() {
        assert!(partial(Path::new("x.CRDOWNLOAD")));
        assert!(!partial(Path::new("archive.zip")));
        assert_eq!(
            field(r#"   "BytesToDownload"  "501" "#, "BytesToDownload"),
            Some("501")
        );
    }
}
