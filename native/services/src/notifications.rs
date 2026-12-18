use super::*;
use std::{
    collections::{BTreeSet, HashSet},
    fs,
    io::{self, Read},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
};
use windows::{
    core::Interface,
    Foundation::Size,
    UI::Notifications::{
        KnownNotificationBindings,
        Management::{
            UserNotificationListener as Listener, UserNotificationListenerAccessStatus as Access,
        },
        NotificationKinds, UserNotification,
    },
};
use winreg::{enums::*, RegKey};

const ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
const JOURNAL: &str = r"Software\DynamicIsland\BannerBackup";
const MISSING: u32 = u32::MAX;

pub fn request_notifications() {
    if let Ok(listener) = Listener::Current() {
        if listener.GetAccessStatus() == Ok(Access::Unspecified) {
            let _ = listener.RequestAccessAsync();
        }
    }
}

fn current(key: &RegKey) -> io::Result<u32> {
    match key.get_value("ShowBanner") {
        Ok(v) => Ok(v),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(MISSING),
        Err(e) => Err(e),
    }
}
fn valid_id(id: &str) -> bool {
    !id.is_empty() && !id.contains(['\\', '/', '\0']) && id != "." && id != ".."
}
fn restore(id: &str, value: u32) -> io::Result<()> {
    if !valid_id(id) {
        return Err(io::Error::other("Некорректный ключ приложения"));
    }
    let app = match RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(format!(r"{ROOT}\{id}"), KEY_READ | KEY_WRITE)
    {
        Ok(a) => a,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    // Не затираем более поздние изменения пользователя.
    if current(&app)? == 0 {
        if value == MISSING {
            app.delete_value("ShowBanner")?;
        } else {
            app.set_value("ShowBanner", &value)?;
        }
    }
    Ok(())
}

fn apply(desired: &BTreeSet<String>) -> io::Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let journal = if desired.is_empty() {
        match hkcu.open_subkey_with_flags(JOURNAL, KEY_READ | KEY_WRITE) {
            Ok(k) => k,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        }
    } else {
        hkcu.create_subkey(JOURNAL)?.0
    };
    let mut failure = None;
    let saved: Vec<_> = journal
        .enum_values()
        .filter_map(Result::ok)
        .map(|p| p.0)
        .collect();
    for id in &saved {
        if desired.contains(id) {
            continue;
        }
        let result = journal
            .get_value(id)
            .and_then(|v| restore(id, v))
            .and_then(|_| journal.delete_value(id));
        if let Err(e) = result {
            failure = Some(e);
        }
    }
    for id in desired {
        if saved.contains(id) || !valid_id(id) {
            continue;
        }
        let result = (|| -> io::Result<()> {
            // Запасного ID может ещё не быть в реестре — тогда создаём, как C#.
            let app = hkcu.create_subkey(format!(r"{ROOT}\{id}"))?.0;
            let original = current(&app)?;
            if original != 0 {
                journal.set_value(id, &original)?;
                app.set_value("ShowBanner", &0u32)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            failure = Some(e);
        }
    }
    failure.map_or(Ok(()), Err)
}
pub fn restore_notifications(cfg: &mut Value) -> Result<(), String> {
    apply(&BTreeSet::new()).map_err(|e| e.to_string())?;
    if let Some(map) = cfg["bannerBackup"].as_object_mut() {
        for (id, v) in map.iter() {
            let old = match v.as_i64() {
                Some(-1) => MISSING,
                Some(n @ 0..=1) => n as u32,
                _ => return Err("Ошибочное значение ShowBanner".into()),
            };
            restore(id, old).map_err(|e| e.to_string())?;
        }
        map.clear();
    }
    Ok(())
}
fn tokens(cfg: &Value, name: &str) -> Vec<String> {
    cfg[name]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}
fn matches_any(id: &str, tokens: &[String]) -> bool {
    let id = id.to_lowercase();
    tokens.iter().any(|t| id.contains(t))
}
fn desired(cfg: &Value) -> BTreeSet<String> {
    if cfg["showNotifications"] == false || cfg["islandOnlyNotifications"] != true {
        return BTreeSet::new();
    }
    let mut included = tokens(cfg, "islandOnlyApps");
    included.retain(|n| n.chars().count() >= 4);
    let blocked = tokens(cfg, "notificationBlocklist");
    let existing = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(ROOT)
        .map(|root| root.enum_keys().filter_map(Result::ok).collect::<Vec<_>>())
        .unwrap_or_default();
    targets(&existing, &included, &blocked)
}
// У этих приложений запись в реестре появляется только после первого уведомления.
const KNOWN_IDS: [(&str, &str); 2] = [
    ("telegram", "Telegram.TelegramDesktop"),
    ("discord", "com.squirrel.Discord.Discord"),
];
fn targets(existing: &[String], included: &[String], blocked: &[String]) -> BTreeSet<String> {
    let mut result = BTreeSet::new();
    for token in included {
        let mut found: Vec<&str> = existing
            .iter()
            .map(String::as_str)
            .filter(|id| id.to_lowercase().contains(token.as_str()))
            .collect();
        if found.is_empty() {
            found.extend(KNOWN_IDS.iter().find(|k| k.0 == token).map(|k| k.1));
        }
        result.extend(
            found
                .into_iter()
                .filter(|id| !matches_any(id, blocked))
                .map(str::to_owned),
        );
    }
    result
}

// Системная SQLite. Открываем базу только для чтения, не копируем её во временную папку.
mod sqlite {
    use std::{
        ffi::{c_char, c_void, CString},
        ptr::null_mut,
    };
    #[link(name = "winsqlite3")]
    extern "C" {
        fn sqlite3_open_v2(
            file: *const c_char,
            db: *mut *mut c_void,
            flags: i32,
            vfs: *const c_char,
        ) -> i32;
        fn sqlite3_close(db: *mut c_void) -> i32;
        fn sqlite3_prepare_v2(
            db: *mut c_void,
            sql: *const c_char,
            n: i32,
            statement: *mut *mut c_void,
            tail: *mut *const c_char,
        ) -> i32;
        fn sqlite3_bind_int64(stmt: *mut c_void, i: i32, value: i64) -> i32;
        fn sqlite3_step(stmt: *mut c_void) -> i32;
        fn sqlite3_column_bytes(stmt: *mut c_void, col: i32) -> i32;
        fn sqlite3_column_blob(stmt: *mut c_void, col: i32) -> *const c_void;
        fn sqlite3_finalize(stmt: *mut c_void) -> i32;
    }
    struct Db(*mut c_void);
    impl Drop for Db {
        fn drop(&mut self) {
            unsafe {
                sqlite3_close(self.0);
            }
        }
    }
    struct Statement(*mut c_void);
    impl Drop for Statement {
        fn drop(&mut self) {
            unsafe {
                sqlite3_finalize(self.0);
            }
        }
    }
    pub(super) fn payload(id: u32) -> Option<String> {
        let path = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?)
            .join(r"Microsoft\Windows\Notifications\wpndatabase.db");
        let path = CString::new(path.to_str()?).ok()?;
        let mut db = Db(null_mut());
        let mut stmt = Statement(null_mut());
        // Параметр запроса — числовой идентификатор, из XML ничего не подставляется.
        unsafe {
            if sqlite3_open_v2(path.as_ptr(), &mut db.0, 1, std::ptr::null()) != 0 {
                return None;
            }
            let sql=c"SELECT Payload FROM Notification WHERE Id=?1 AND length(Payload)<=262144 ORDER BY ArrivalTime DESC LIMIT 1";
            if sqlite3_prepare_v2(db.0, sql.as_ptr(), -1, &mut stmt.0, null_mut()) != 0
                || sqlite3_bind_int64(stmt.0, 1, id.into()) != 0
                || sqlite3_step(stmt.0) != 100
            {
                return None;
            }
            let bytes = sqlite3_column_blob(stmt.0, 0);
            let len = sqlite3_column_bytes(stmt.0, 0);
            if bytes.is_null() || !(1..=262144).contains(&len) {
                return None;
            }
            let slice = std::slice::from_raw_parts(bytes.cast::<u8>(), len as usize);
            std::str::from_utf8(slice).ok().map(str::to_owned)
        }
    }
}

fn avatar_path(src: &str, roots: &[PathBuf]) -> Option<PathBuf> {
    let raw = if let Some(path) = src.strip_prefix("file:///") {
        percent_encoding::percent_decode_str(path)
            .decode_utf8()
            .ok()?
            .into_owned()
    } else {
        src.into()
    };
    let raw = raw.replace('/', r"\");
    let path = Path::new(&raw);
    if !path.is_absolute()
        || raw.starts_with('\\')
        || raw.contains('\0')
        || raw.get(2..)?.contains(':')
        || raw
            .split('\\')
            .any(|p| matches!(p, ".." | ".") || p.ends_with(['.', ' ']))
    {
        return None;
    }
    let root = roots.iter().find(|r| path.starts_with(r))?;
    let rel = path.strip_prefix(root).ok()?;
    if rel.as_os_str().is_empty() {
        return None;
    }
    Some(path.to_owned())
}
fn avatar(xml: &str) -> Option<Arc<Image>> {
    const REPARSE: u32 = 0x400;
    let doc = roxmltree::Document::parse(xml.trim_start_matches('\u{feff}')).ok()?;
    let logo = doc
        .descendants()
        .find(|n| n.has_tag_name("image") && n.attribute("placement") == Some("appLogoOverride"))?;
    let roots = ["LOCALAPPDATA", "APPDATA", "TEMP"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(PathBuf::from)
        .collect::<Vec<_>>();
    let path = avatar_path(logo.attribute("src")?, &roots)?;
    let mut part = PathBuf::new();
    for c in path.components() {
        part.push(c);
        if matches!(c, std::path::Component::Normal(_))
            && fs::symlink_metadata(&part).ok()?.file_attributes() & REPARSE != 0
        {
            return None;
        }
    }
    let file = fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > 4 * 1024 * 1024 {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(4 * 1024 * 1024 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    media::decode(&bytes)
}
fn card(n: &UserNotification, blocked: &[String]) -> Option<Card> {
    let info = n.AppInfo().ok()?;
    let display = info.DisplayInfo().ok()?;
    let app = display.DisplayName().ok()?.to_string();
    if matches_any(&app, blocked)
        || matches_any(
            &info.AppUserModelId().unwrap_or_default().to_string(),
            blocked,
        )
    {
        return None;
    }
    let binding = n
        .Notification()
        .ok()?
        .Visual()
        .ok()?
        .GetBinding(&KnownNotificationBindings::ToastGeneric().ok()?)
        .ok()?;
    let mut text = binding
        .GetTextElements()
        .ok()?
        .into_iter()
        .take(6)
        .filter_map(|t| t.Text().ok())
        .map(|s| {
            s.to_string()
                .chars()
                .take(512)
                .collect::<String>()
                .replace(['\r', '\n'], " ")
        })
        .filter(|s| !s.trim().is_empty());
    let title = text.next()?;
    let body = text.collect::<Vec<_>>().join(" ");
    let image = sqlite::payload(n.Id().ok()?)
        .and_then(|xml| avatar(&xml))
        .or_else(|| {
            media::read_image(
                display
                    .GetLogo(Size {
                        Width: 64.,
                        Height: 64.,
                    })
                    .ok()?
                    .cast()
                    .ok()?,
            )
        });
    Some(Card {
        kind: CardKind::Message,
        title,
        subtitle: if body.is_empty() { app } else { body },
        image,
        seconds: 7.,
        ..Default::default()
    })
}
pub(super) fn run(h: Hub, rx: Rx, _: Tx) {
    let mut seen: Option<HashSet<(u32, i64)>> = None;
    let mut active = None;
    while !h.stopped() {
        let cfg = h.cfg();
        let notifications = if h.enabled("showNotifications") {
            Listener::Current()
                .ok()
                .filter(|l| l.GetAccessStatus() == Ok(Access::Allowed))
                .and_then(|l| {
                    l.GetNotificationsAsync(NotificationKinds::Toast)
                        .ok()?
                        .join()
                        .ok()
                })
        } else {
            None
        };
        let available = notifications.is_some();
        // Список пересчитывается каждый раз: в реестре может появиться новое приложение.
        let targets = if available {
            desired(&cfg)
        } else {
            BTreeSet::new()
        };
        let state = (targets, cfg.clone());
        if active.as_ref() != Some(&state) {
            let closed = banner_lock(&h);
            if !*closed && apply(&state.0).is_ok() {
                active = Some(state);
            }
        }
        if let Some(items) = notifications {
            let blocked = tokens(&cfg, "notificationBlocklist");
            let mut current = HashSet::new();
            let mut fresh = vec![];
            for n in items {
                let (Ok(id), Ok(date)) = (n.Id(), n.CreationTime()) else {
                    continue;
                };
                let key = (id, date.UniversalTime);
                current.insert(key);
                if seen.as_ref().is_some_and(|s| !s.contains(&key)) {
                    fresh.push((key.1, n));
                }
            }
            fresh.sort_by_key(|p| p.0);
            for (_, n) in fresh.iter().rev().take(12).rev() {
                if h.stopped() || !h.enabled("showNotifications") {
                    break;
                }
                if let Some(c) = card(n, &blocked) {
                    h.post(c)
                }
            }
            seen = Some(current);
        } else {
            seen = None;
        }
        let wait = if available {
            Duration::from_millis(1500)
        } else {
            Duration::from_secs(5)
        };
        if let Ok(Cmd::Stop) = rx.recv_timeout(wait) {
            break;
        }
    }
    let _lock = banner_lock(&h);
    let _ = apply(&BTreeSet::new());
}
fn banner_lock(h: &Shared) -> std::sync::MutexGuard<'_, bool> {
    h.banners.lock().unwrap_or_else(|e| e.into_inner())
}
pub(super) fn restore_banners(h: &Shared) {
    let mut closed = banner_lock(h);
    *closed = true;
    let _ = apply(&BTreeSet::new());
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_remote_avatars() {
        let roots = [PathBuf::from(r"C:\Users\me\AppData")];
        for bad in [
            r"\\host\share\pic.png",
            r"C:\Users\me\AppData\..\file",
            r"file:///C:/Users/me/AppData/%2e%2e/foo",
            "https://example.com/pic",
            r"C:\Users\me\AppData\a:b",
            r"C:\Users\me\AppData2\a",
        ] {
            assert!(avatar_path(bad, &roots).is_none())
        }
        assert_eq!(
            avatar_path("file:///C:/Users/me/AppData/a%20b", &roots).unwrap(),
            roots[0].join("a b")
        );
    }
    #[test]
    fn fallback_ids() {
        let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let t = targets(&[], &s(&["telegram", "discord", "viber"]), &s(&["discord"]));
        assert_eq!(
            t.into_iter().collect::<Vec<_>>(),
            ["Telegram.TelegramDesktop"]
        );
        let t = targets(&s(&["My.Telegram"]), &s(&["telegram"]), &[]);
        assert_eq!(t.into_iter().collect::<Vec<_>>(), ["My.Telegram"]);
    }
    #[test]
    fn rejects_nested_keys() {
        assert!(!valid_id(r"foo\other"));
        assert!(!valid_id(""));
        assert!(valid_id("Telegram.TelegramDesktop"));
    }
}
