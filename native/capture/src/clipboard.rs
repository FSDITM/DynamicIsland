use crate::{fail, shelf, Res};
use base64::{engine::general_purpose::STANDARD, Engine};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::{
    io::{Cursor, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::SystemTime,
};
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::*,
        Security::Cryptography::*,
        Storage::FileSystem::*,
        System::{DataExchange::*, Memory::*},
        UI::{Input::KeyboardAndMouse::*, Shell::HDROP, WindowsAndMessaging::GetForegroundWindow},
    },
};

const BUDGET: usize = 48 * 1024 * 1024;
#[derive(Clone, PartialEq)]
pub(crate) enum Payload {
    Text(String),
    Image(Vec<u8>, u32, u32),
    Files(Vec<String>),
}
impl Payload {
    pub fn from_png(bytes: &[u8]) -> Res<Self> {
        let img = decode(bytes, true)?;
        Ok(Self::Image(bytes.into(), img.width(), img.height()))
    }
    fn record(&self) -> serde_json::Value {
        match self {
            Payload::Text(t) => serde_json::json!({"Text":t}),
            Payload::Files(list) => serde_json::json!({"Files":list}),
            Payload::Image(data, ..) => serde_json::json!({"Png":STANDARD.encode(data)}),
        }
    }
    fn load(item: &serde_json::Value, legacy: bool) -> Res<Self> {
        if let Some(t) = item["Text"].as_str() {
            return Ok(Self::Text(t.into()));
        }
        if !legacy {
            if let Some(blob) = item["Png"].as_str() {
                return Self::from_png(&STANDARD.decode(blob).map_err(fail)?);
            }
            if let Some(files) = item["Files"].as_array() {
                let list = files
                    .iter()
                    .filter_map(|s| s.as_str())
                    .filter(|p| !p.contains('\0') && std::path::Path::new(p).is_absolute())
                    .map(String::from)
                    .collect::<Vec<_>>();
                if !list.is_empty() && list.len() == files.len() {
                    return Ok(Self::Files(list));
                }
            }
        }
        Err("Повреждено закрепление".into())
    }
    fn preview(&self) -> (&'static str, String) {
        match self {
            Self::Text(t) => (
                "text",
                t.chars()
                    .take(400)
                    .collect::<String>()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" "),
            ),
            Self::Image(_, w, h) => ("image", format!("Изображение {w}×{h}")),
            Self::Files(f) if f.len() == 1 => {
                ("files", f[0].rsplit('\\').next().unwrap_or("").into())
            }
            Self::Files(f) => ("files", format!("{} файлов", f.len())),
        }
    }
    fn size(&self) -> usize {
        match self {
            Self::Image(p, ..) => p.len(),
            Self::Text(t) => t.len(),
            Self::Files(f) => f.iter().map(String::len).sum(),
        }
    }
}
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
pub struct Clip {
    /// Постоянный номер записи: не меняется при перестановках в списке.
    pub id: u64,
    pub preview: String,
    pub kind: &'static str,
    pub pinned: bool,
    pub time: SystemTime,
    pub(crate) data: Payload,
}
impl Clip {
    fn new(data: Payload, time: SystemTime, pinned: bool) -> Self {
        let (kind, preview) = data.preview();
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            preview,
            kind,
            pinned,
            time,
            data,
        }
    }
    /// Полный текст записи для поиска; у изображения — его подпись.
    pub fn full_text(&self) -> String {
        match &self.data {
            Payload::Text(t) => t.clone(),
            Payload::Files(f) => f.join("\n"),
            Payload::Image(..) => self.preview.clone(),
        }
    }
    pub fn png(&self) -> Option<&[u8]> {
        if let Payload::Image(p, ..) = &self.data {
            Some(p)
        } else {
            None
        }
    }
}

#[derive(Default)]
pub(crate) struct History {
    pub list: Vec<Clip>,
    pub limit: usize,
    pub enabled: bool,
    load_error: Option<String>,
}
impl History {
    pub fn push(&mut self, data: Payload) {
        if !self.enabled || data.size() > BUDGET {
            return;
        }
        let old = self.list.iter().position(|c| c.data == data);
        let old = old.map(|i| self.list.remove(i));
        let mut clip = Clip::new(data, SystemTime::now(), false);
        if let Some(old) = old {
            clip.id = old.id;
            clip.pinned = old.pinned;
        }
        self.list.insert(0, clip);
        self.trim();
    }
    pub fn trim(&mut self) {
        self.list.sort_by_key(|c| !c.pinned);
        let mut n = 0;
        let mut bytes = 0;
        self.list.retain(|c| {
            if c.pinned {
                return true;
            }
            n += 1;
            bytes += c.data.size();
            self.enabled && n <= self.limit && bytes <= BUDGET
        });
    }
    pub fn index(&self, id: u64) -> Res<usize> {
        self.list
            .iter()
            .position(|c| c.id == id)
            .ok_or_else(|| "Запись удалена".into())
    }
    pub fn pin(&mut self, id: u64) -> Res<()> {
        let i = self.index(id)?;
        let clip = &mut self.list[i];
        clip.pinned = !clip.pinned;
        if let Err(e) = self.save() {
            self.list[i].pinned = !self.list[i].pinned;
            return Err(e);
        }
        self.trim();
        Ok(())
    }
    pub fn remove(&mut self, id: u64) -> Res<()> {
        let i = self.index(id)?;
        let clip = self.list.remove(i);
        if clip.pinned {
            if let Err(e) = self.save() {
                self.list.insert(i, clip);
                return Err(e);
            }
        }
        Ok(())
    }
    pub fn load(&mut self) {
        if let Err(e) = Self::path().and_then(|dir| self.try_load(&dir)) {
            self.load_error = Some(e)
        }
    }
    fn path() -> Res<PathBuf> {
        Ok(
            PathBuf::from(std::env::var_os("APPDATA").ok_or("Не задана APPDATA")?)
                .join("DynamicIsland"),
        )
    }
    fn try_load(&mut self, dir: &Path) -> Res<()> {
        let path = dir.join("clipboard.dpapi");
        let (source, legacy) = match std::fs::read(&path) {
            Ok(bytes) => (bytes, false),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                match std::fs::read(dir.join("clipboard.json")) {
                    Ok(bytes) => (bytes, true),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
                    Err(e) => return Err(fail(e)),
                }
            }
            Err(e) => return Err(fail(e)),
        };
        let parsed = (|| -> Res<Vec<serde_json::Value>> {
            let json = if legacy {
                source.clone()
            } else {
                protect(&source, false)?
            };
            if json.len() > BUDGET {
                return Err("Слишком большой файл закреплений".into());
            }
            serde_json::from_slice(&json).map_err(fail)
        })();
        let mut damaged = parsed.is_err();
        let mut list = vec![];
        for item in parsed.unwrap_or_default() {
            let Ok(data) = Payload::load(&item, legacy) else {
                damaged = true;
                continue;
            };
            let time = item["Time"]
                .as_str()
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(SystemTime::from)
                .unwrap_or_else(SystemTime::now);
            list.push(Clip::new(data, time, true))
        }
        self.list = list;
        // Копия повреждённого файла позволяет перезаписывать оригинал без потерь.
        if damaged {
            let name = if legacy {
                "clipboard.json.bad"
            } else {
                "clipboard.dpapi.bad"
            };
            std::fs::write(dir.join(name), &source).map_err(fail)?;
        }
        // Прежний файл сохраняем для возможности отката на 2.1.1.
        if legacy && !self.list.is_empty() {
            self.save()?
        }
        Ok(())
    }
    fn save(&self) -> Res<()> {
        if let Some(e) = &self.load_error {
            return Err(format!("Закрепления защищены от перезаписи: {e}"));
        }
        let records = self
            .list
            .iter()
            .filter_map(|clip| {
                if !clip.pinned {
                    return None;
                }
                let time = chrono::DateTime::<chrono::Utc>::from(clip.time).to_rfc3339();
                let mut record = clip.data.record();
                record["Time"] = time.into();
                Some(record)
            })
            .collect::<Vec<_>>();
        let json = serde_json::to_vec(&records).map_err(fail)?;
        if json.len() > BUDGET {
            return Err("Достигнут лимит закреплений".into());
        }
        let cipher = protect(&json, true)?;
        let dir = Self::path()?;
        std::fs::create_dir_all(&dir).map_err(fail)?;
        let tmp = dir.join(format!("clipboard-{}.tmp", std::process::id()));
        std::fs::File::create(&tmp)
            .and_then(|mut file| {
                file.write_all(&cipher)?;
                file.sync_all()
            })
            .map_err(fail)?;
        unsafe {
            MoveFileExW(
                &HSTRING::from(tmp.as_os_str()),
                &HSTRING::from(dir.join("clipboard.dpapi").as_os_str()),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(fail)
    }
}
fn protect(bytes: &[u8], encrypt: bool) -> Res<Vec<u8>> {
    if bytes.len() > BUDGET * 2 || bytes.is_empty() {
        return Err("Ошибка размера закреплений".into());
    }
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len() as u32,
        pbData: bytes.as_ptr() as *mut _,
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                None,
                None,
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
        .map_err(fail)?;
        if out.pbData.is_null() {
            return Err("Пустое закрепление".into());
        }
        let result = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(result)
    }
}

struct Lock;
impl Lock {
    fn open(owner: HWND) -> Res<Self> {
        unsafe { OpenClipboard(Some(owner)) }.map_err(|_| "Буфер занят другой программой")?;
        Ok(Self)
    }
    fn bytes(&self, format: u32, limit: usize) -> Option<Vec<u8>> {
        unsafe {
            let h = HGLOBAL(GetClipboardData(format).ok()?.0);
            let len = GlobalSize(h);
            if len == 0 || len > limit {
                return None;
            }
            let p = GlobalLock(h);
            if p.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(p.cast::<u8>(), len).to_vec();
            let _ = GlobalUnlock(h);
            Some(bytes)
        }
    }
    fn allowed(&self) -> bool {
        unsafe {
            for id in [
                RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")),
                RegisterClipboardFormatW(w!("Clipboard Viewer Ignore")),
            ] {
                if id == 0 || IsClipboardFormatAvailable(id).is_ok() {
                    return false;
                }
            }
            let id = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
            id != 0
                && (IsClipboardFormatAvailable(id).is_err()
                    || self
                        .bytes(id, 4096)
                        .is_some_and(|b| b.starts_with(&[1, 0, 0, 0])))
        }
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}
fn decode(bytes: &[u8], png: bool) -> Res<DynamicImage> {
    fn image(decoder: impl ImageDecoder) -> Res<DynamicImage> {
        let (w, h) = decoder.dimensions();
        if w == 0
            || h == 0
            || w as u64 * h as u64 > 32_000_000
            || decoder.total_bytes() > 128_000_000
        {
            return Err("Слишком большое изображение".into());
        }
        DynamicImage::from_decoder(decoder).map_err(fail)
    }
    let input = Cursor::new(bytes);
    if png {
        image(
            ImageReader::with_format(input, ImageFormat::Png)
                .into_decoder()
                .map_err(fail)?,
        )
    } else {
        image(image::codecs::bmp::BmpDecoder::new_without_file_header(input).map_err(fail)?)
    }
}
fn text_data(bytes: &[u8]) -> Option<Payload> {
    let units = bytes
        .chunks_exact(2)
        .map(|p| u16::from_le_bytes([p[0], p[1]]))
        .take_while(|c| *c != 0)
        .collect::<Vec<_>>();
    let t = String::from_utf16(&units).ok()?;
    (!t.is_empty()).then_some(Payload::Text(t))
}
pub(crate) fn read(owner: HWND, only_text: bool) -> Res<Option<Payload>> {
    let lock = Lock::open(owner)?;
    if !lock.allowed() {
        return Ok(None);
    }
    if !only_text {
        if let Ok(h) = unsafe { GetClipboardData(15) } {
            let files = unsafe { shelf::files(HDROP(h.0)) };
            if !files.is_empty() {
                return Ok(Some(Payload::Files(files)));
            }
        }
    }
    if let Some(bytes) = lock.bytes(13, 8 * 1024 * 1024) {
        return Ok(text_data(&bytes));
    }
    if only_text {
        return Ok(None);
    }
    let png = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    if let Some(bytes) = lock.bytes(png, BUDGET) {
        drop(lock);
        return Payload::from_png(&bytes).map(Some);
    }
    if let Some(bytes) = lock.bytes(8, 128_000_000) {
        drop(lock);
        let img = decode(&bytes, false)?;
        let mut png = Cursor::new(vec![]);
        img.write_to(&mut png, ImageFormat::Png).map_err(fail)?;
        return Ok(Some(Payload::Image(
            png.into_inner(),
            img.width(),
            img.height(),
        )));
    }
    Ok(None)
}
fn wide(t: &str) -> Vec<u8> {
    t.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}
fn encode(data: &Payload, plain: bool) -> Res<(u32, Vec<u8>)> {
    match data {
        Payload::Text(t) if t.contains('\0') => Err("Текст содержит нулевой символ".into()),
        Payload::Text(t) => Ok((13, wide(t))),
        Payload::Files(list) if plain => Ok((13, wide(&list.join("\r\n")))),
        Payload::Files(list) => {
            let mut bytes = vec![0; 20];
            bytes[0] = 20;
            bytes[16] = 1;
            for path in list {
                bytes.extend(wide(path))
            }
            bytes.extend([0, 0]);
            Ok((15, bytes))
        }
        Payload::Image(p, ..) => {
            let mut bytes = Cursor::new(vec![]);
            decode(p, true)?
                .write_to(&mut bytes, ImageFormat::Bmp)
                .map_err(fail)?;
            Ok((8, bytes.into_inner().split_off(14)))
        }
    }
}
pub(crate) fn write(owner: HWND, data: &Payload, plain: bool, expected: Option<u32>) -> Res<u32> {
    let (format, bytes) = encode(data, plain)?;
    let _guard = Lock::open(owner)?;
    unsafe {
        if expected.is_some_and(|s| s != GetClipboardSequenceNumber()) {
            return Err("Содержимое буфера изменилось".into());
        }
        let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).map_err(fail)?;
        let p = GlobalLock(h);
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            return Err("Недостаточно памяти".into());
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast(), bytes.len());
        let _ = GlobalUnlock(h);
        if let Err(e) = EmptyClipboard().and_then(|_| SetClipboardData(format, Some(HANDLE(h.0)))) {
            let _ = GlobalFree(Some(h));
            return Err(fail(e));
        }
        Ok(GetClipboardSequenceNumber())
    }
}
pub(crate) fn send(target: HWND, seq: u32) -> Res<bool> {
    unsafe {
        if seq == 0
            || target.0.is_null()
            || GetClipboardSequenceNumber() != seq
            || GetForegroundWindow() != target
        {
            return Err("Окно или буфер изменились, вставка отменена".into());
        }
        if [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN, VK_V]
            .iter()
            .any(|vk| GetAsyncKeyState(vk.0 as i32) < 0)
        {
            return Ok(false);
        }
        let keys = [
            (VK_CONTROL, false),
            (VK_V, false),
            (VK_V, true),
            (VK_CONTROL, true),
        ]
        .map(|(key, up)| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: key,
                    dwFlags: if up {
                        KEYEVENTF_KEYUP
                    } else {
                        Default::default()
                    },
                    ..Default::default()
                },
            },
        });
        if SendInput(&keys, std::mem::size_of::<INPUT>() as i32) != 4 {
            return Err("Приложение не приняло вставку".into());
        }
        Ok(true)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf16_no_truncated_surrogates() {
        let text = "а".repeat(200_001) + "💚";
        assert!(text_data(&wide(&text)) == Some(Payload::Text(text)));
        assert!(text_data(&[0, 216, 0, 0]).is_none());
    }
    #[test]
    fn history_limits_and_opt_out() {
        let mut h = History {
            enabled: true,
            limit: 2,
            ..Default::default()
        };
        for t in ["а", "б", "а", "в"] {
            h.push(Payload::Text(t.into()))
        }
        assert_eq!(h.list.len(), 2);
        assert_eq!(h.list[1].preview, "а");
        h.list[1].pinned = true;
        h.enabled = false;
        h.trim();
        h.push(Payload::Text("в".into()));
        assert_eq!(h.list.len(), 1);
        assert!(h.list[0].pinned);
    }
    #[test]
    fn id_survives_reorder() {
        let mut h = History {
            enabled: true,
            limit: 10,
            ..Default::default()
        };
        h.push(Payload::Text("а".into()));
        let id = h.list[0].id;
        h.push(Payload::Text("б".into()));
        assert_eq!(h.index(id).unwrap(), 1);
        h.push(Payload::Text("а".into()));
        assert_eq!(h.index(id).unwrap(), 0);
        h.remove(id).unwrap();
        assert!(h.remove(id).is_err());
    }
    #[test]
    fn damaged_file_is_copied_and_bad_record_skipped() {
        let dir = std::env::temp_dir().join(format!("di-clip-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("clipboard.dpapi");
        let bad = dir.join("clipboard.dpapi.bad");

        let json = br#"[{"Text":"one"},{"Png":"!"},{"Text":"two"}]"#;
        std::fs::write(&path, protect(json, true).unwrap()).unwrap();
        let mut h = History::default();
        h.try_load(&dir).unwrap();
        assert_eq!(h.list.len(), 2);
        assert_eq!(std::fs::read(&bad).unwrap(), std::fs::read(&path).unwrap());

        std::fs::write(&path, b"broken").unwrap();
        let mut h = History::default();
        h.try_load(&dir).unwrap();
        assert!(h.list.is_empty());
        assert_eq!(std::fs::read(&bad).unwrap(), b"broken");
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn pinned_formats_preserved() {
        let img = DynamicImage::new_rgb8(7, 3);
        let mut png = Cursor::new(vec![]);
        img.write_to(&mut png, ImageFormat::Png).unwrap();
        let data = [
            Payload::Text("пример 🏠".into()),
            Payload::Files(vec!["C:\\Снимки\\1.png".into()]),
            Payload::from_png(&png.into_inner()).unwrap(),
        ];
        for item in data {
            assert!(Payload::load(&item.record(), false).unwrap() == item);
            assert_eq!(
                Payload::load(&item.record(), true).is_ok(),
                matches!(item, Payload::Text(_))
            );
        }
        assert!(Payload::load(&serde_json::json!({"Files":["relative"]}), false).is_err());
    }
    #[test]
    fn dib_roundtrip() {
        let img = DynamicImage::new_rgb8(7, 3);
        let mut png = Cursor::new(vec![]);
        img.write_to(&mut png, ImageFormat::Png).unwrap();
        let (f, bytes) = encode(&Payload::from_png(&png.into_inner()).unwrap(), false).unwrap();
        assert_eq!(f, 8);
        assert_eq!(decode(&bytes, false).unwrap().width(), 7);
    }
}
