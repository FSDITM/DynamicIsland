use serde_json::{json, Value};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
};
use winreg::{enums::*, RegKey};
use windows::{
    core::HSTRING,
    Win32::Storage::FileSystem::{MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH},
};

pub trait Options {
    fn on(&self, k: &str) -> bool;
    fn n(&self, k: &str) -> f32;
    fn str(&self, k: &str) -> &str;
    fn color(&self, k: &str) -> u32;
}
impl Options for Value {
    fn on(&self, k: &str) -> bool {
        self[k].as_bool().unwrap_or_default()
    }
    fn n(&self, k: &str) -> f32 {
        self[k].as_f64().unwrap_or_default() as f32
    }
    fn str(&self, k: &str) -> &str {
        self[k].as_str().unwrap_or_default()
    }
    fn color(&self, k: &str) -> u32 {
        self[k].as_u64().unwrap_or_default() as u32
    }
}
pub fn range(k: &str) -> Option<(f32, f32, f32)> {
    Some(match k {
        "notchWidth" => (60., 600., 5.),
        "notchHeight" => (2., 40., 1.),
        "restWidth" => (120., 700., 5.),
        "restHeight" => (16., 120., 1.),
        "expandedWidth" => (260., 900., 5.),
        "expandedHeight" => (124., 400., 2.),
        "cornerRadius" => (0., 60., 1.),
        "topOffset" => (0., 80., 1.),
        "opacity" => (0.2, 1., 0.05),
        "shadowStrength" => (0., 2., 0.1),
        "hoverDelayMs" => (0., 2000., 20.),
        "hoverOverWindowDelayMs" => (0., 3000., 20.),
        "keyDurationMs" => (500., 3000., 100.),
        "notchOutline" => (0., 50., 1.),
        "animationSpeed" => (0.3, 3., 0.1),
        "peekSeconds" => (0.5, 15., 0.5),
        "horizontalOffset" => (-2000., 2000., 5.),
        "panelWidth" => (380., 900., 10.),
        "panelHeight" => (220., 600., 10.),
        "islandScale" => (0.8, 2., 0.05),
        "clipboardLimit" => (10., 200., 5.),
        _ => return None,
    })
}
pub fn number(x: f32) -> Value {
    if x.fract() == 0. {
        json!(x as i32)
    } else {
        json!((x as f64 * 100.).round() / 100.)
    }
}
pub fn defaults() -> Value {
    serde_json::from_str(include_str!("defaults.json")).expect("defaults.json")
}
pub fn normalize(mut input: Value) -> Result<Value, String> {
    let obj = input
        .as_object_mut()
        .ok_or("Настройки должны быть объектом JSON")?;
    for (k, v) in defaults().as_object().unwrap() {
        let value = obj.entry(k.clone()).or_insert_with(|| v.clone());
        if std::mem::discriminant(value) != std::mem::discriminant(v) {
            *value = v.clone()
        }
        if let Some((lo, hi, _)) = range(k) {
            *value = number((value.as_f64().unwrap_or_default() as f32).clamp(lo, hi))
        }
        if let Some(list) = value.as_array_mut() {
            list.retain(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()))
        }
    }
    input["recordFps"] = if input.n("recordFps") >= 45. {
        json!(60)
    } else {
        json!(30)
    };
    Ok(input)
}
pub fn path() -> io::Result<PathBuf> {
    Ok(
        PathBuf::from(std::env::var_os("APPDATA").ok_or(io::ErrorKind::NotFound)?)
            .join("DynamicIsland/settings.json"),
    )
}
fn portable_path() -> io::Result<PathBuf> {
    Ok(std::env::current_exe()?.with_file_name("DynamicIsland.settings.json"))
}
pub fn active_path() -> io::Result<PathBuf> {
    let portable = portable_path()?;
    if portable.is_file() {
        Ok(portable)
    } else {
        path()
    }
}
const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub fn startup(on: bool) -> io::Result<()> {
    let key =
        RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(RUN, KEY_READ | KEY_WRITE)?;
    if on {
        key.set_value(
            "DynamicIsland",
            &format!("\"{}\"", std::env::current_exe()?.display()),
        )
    } else {
        match key.delete_value("DynamicIsland") {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            r => r,
        }
    }
}
pub fn load() -> Result<Value, String> {
    let file = active_path().map_err(|e| e.to_string())?;
    let mut value = match fs::read_to_string(&file) {
        Ok(data) => match serde_json::from_str(data.trim_start_matches('\u{feff}'))
            .map_err(|e| e.to_string())
            .and_then(normalize)
        {
            Ok(value) => value,
            // Испорченный файл не должен мешать запуску: копия рядом, настройки исходные.
            Err(_) => {
                fs::copy(&file, file.with_extension("json.bad")).map_err(|e| e.to_string())?;
                defaults()
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => defaults(),
        Err(e) => return Err(e.to_string()),
    };
    // Установщик уже записал выбор. При запуске, включая dev, только читаем.
    if let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN) {
        value["runOnStartup"] = json!(key.get_value::<String, _>("DynamicIsland").is_ok());
    }
    Ok(value)
}
pub fn save(v: &Value) -> io::Result<()> {
    save_to(&active_path()?, v)
}
fn save_to(file: &std::path::Path, v: &Value) -> io::Result<()> {
    fs::create_dir_all(file.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    let result = (|| {
        let mut f = fs::File::create(&tmp)?;
        serde_json::to_writer_pretty(&mut f, v)?;
        f.flush()?;
        f.sync_all()?;
        drop(f);
        // std::fs::rename не заменяет существующий файл на Windows.
        // Перемещение в той же папке с заменой сохраняет прежний JSON при ошибке.
        let source = HSTRING::from(tmp.as_os_str());
        let destination = HSTRING::from(file.as_os_str());
        unsafe {
            MoveFileExW(
                &source,
                &destination,
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
            .map_err(|_| io::Error::last_os_error())
        }
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_migration() {
        let s=normalize(json!({"panelWidth":-100,"anchor":"Bottom","recordFps":44,"showClock":"no","future":42,"bannerBackup":{"App":-1}})).unwrap();
        assert_eq!(s.n("panelWidth"), 380.);
        assert_eq!(s.str("anchor"), "Bottom");
        assert_eq!(s["future"], 42);
        assert!(s.on("showClock"));
        assert_eq!(s["bannerBackup"]["App"], -1);
        assert_eq!(s["recordFps"], 30);
        assert!(normalize(json!([])).is_err());
    }
    #[test]
    fn atomic_replace() {
        let file = std::env::temp_dir().join(format!("di-{}-config-test.json", std::process::id()));
        save_to(&file, &json!({})).unwrap();
        save_to(&file, &defaults()).unwrap();
        let mut changed = defaults();
        changed["islandStyle"] = json!("Liquid");
        save_to(&file, &changed).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap()["islandStyle"],
            "Liquid"
        );
        save_to(&file, &defaults()).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&file).unwrap()).unwrap(),
            defaults()
        );
        fs::remove_file(file).unwrap();
    }
}
