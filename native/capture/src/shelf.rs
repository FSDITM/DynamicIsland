use crate::Event;
use std::{cell::Cell, sync::mpsc::Sender};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        System::{Com::*, Ole::*, SystemServices::*},
        UI::Shell::*,
    },
};

const FORMAT: FORMATETC = FORMATETC {
    cfFormat: 15,
    ptd: std::ptr::null_mut(),
    dwAspect: 1,
    lindex: -1,
    tymed: 1,
};

/// Ссылки на полке переживают перезапуск, сами файлы остаются на месте.
pub(crate) fn load(path: &std::path::Path) -> std::result::Result<Vec<String>, String> {
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("Полка не прочитана: {e}")),
    };
    let list: Vec<String> = serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data))
        .map_err(|e| format!("Полка повреждена, исходный файл сохранён: {e}"))?;
    if list.len() > 4096 || list.iter().any(|p| !std::path::Path::new(p).is_absolute()) {
        return Err("Полка повреждена, исходный файл сохранён".into());
    }
    Ok(list)
}

pub(crate) fn save(path: &std::path::Path, items: &[String]) -> std::result::Result<(), String> {
    let parent = path.parent().ok_or("Нет папки полки")?;
    std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let temp = parent.join(format!("shelf-{}-{}.tmp", std::process::id(),
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()));
    let result = (|| -> std::result::Result<(), String> {
        let mut file = std::fs::OpenOptions::new().create_new(true).write(true).open(&temp)
            .map_err(|e| e.to_string())?;
        use std::io::Write;
        file.write_all(&serde_json::to_vec(items).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        unsafe {
            windows::Win32::Storage::FileSystem::MoveFileExW(
                &HSTRING::from(temp.as_os_str()),
                &HSTRING::from(path.as_os_str()),
                windows::Win32::Storage::FileSystem::MOVEFILE_REPLACE_EXISTING
                    | windows::Win32::Storage::FileSystem::MOVEFILE_WRITE_THROUGH,
            )
            .map_err(|e| e.to_string())
        }
    })();
    if result.is_err() { let _ = std::fs::remove_file(&temp); }
    result.map_err(|e| format!("Полка не сохранена: {e}"))
}

pub(crate) unsafe fn files(handle: HDROP) -> Vec<String> {
    let n = DragQueryFileW(handle, u32::MAX, None);
    if n > 4096 {
        return vec![];
    }
    let mut list = Vec::new();
    let mut total = 0usize;
    for i in 0..n {
        let len = DragQueryFileW(handle, i, None) as usize;
        total += len;
        if len == 0 || len > 32767 || total > 1_000_000 {
            return vec![];
        }
        let mut buf = vec![0; len + 1];
        if DragQueryFileW(handle, i, Some(&mut buf)) as usize != len {
            return vec![];
        }
        let Ok(path) = String::from_utf16(&buf[..len]) else {
            return vec![];
        };
        if !std::path::Path::new(&path).is_absolute() {
            return vec![];
        }
        list.push(path)
    }
    list
}

#[implement(IDropTarget)]
struct Target {
    events: Sender<Event>,
    accepts: Cell<bool>,
}
impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        obj: Ref<IDataObject>,
        keys: MODIFIERKEYS_FLAGS,
        pt: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        self.accepts.set(
            obj.as_ref()
                .is_some_and(|o| unsafe { o.QueryGetData(&FORMAT) == S_OK }),
        );
        self.DragOver(keys, pt, effect)
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, effect: *mut DROPEFFECT) -> Result<()> {
        let out = unsafe { effect.as_mut() }.ok_or(E_POINTER)?;
        *out = if self.accepts.get() {
            *out & DROPEFFECT_COPY
        } else {
            DROPEFFECT_NONE
        };
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        self.accepts.set(false);
        Ok(())
    }
    fn Drop(
        &self,
        obj: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let out = unsafe { effect.as_mut() }.ok_or(E_POINTER)?;
        let allowed = *out & DROPEFFECT_COPY;
        *out = DROPEFFECT_NONE;
        if allowed == DROPEFFECT_NONE || !self.accepts.replace(false) {
            return Ok(());
        }
        let o = obj.ok()?;
        let mut medium = unsafe { o.GetData(&FORMAT)? };
        let list = unsafe {
            let list = if medium.tymed == TYMED_HGLOBAL.0 as u32 {
                files(HDROP(medium.u.hGlobal.0))
            } else {
                vec![]
            };
            ReleaseStgMedium(&mut medium);
            list
        };
        if !list.is_empty() && self.events.send(Event::Files(list)).is_ok() {
            *out = allowed
        }
        Ok(())
    }
}
pub(crate) fn register(hwnd: HWND, events: Sender<Event>) -> Result<()> {
    let t: IDropTarget = Target {
        events,
        accepts: Cell::new(false),
    }
    .into();
    unsafe { RegisterDragDrop(hwnd, &t) }
}

struct Items(Vec<*const Common::ITEMIDLIST>);
impl Drop for Items {
    fn drop(&mut self) {
        for p in &self.0 {
            unsafe { CoTaskMemFree(Some((*p).cast())) }
        }
    }
}
fn file_data(paths: &[String]) -> Result<IDataObject> {
    let mut ids = Items(vec![]);
    unsafe {
        for p in paths {
            let mut item = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(p), None, &mut item, 0, None)?;
            ids.0.push(item)
        }
        let group = SHCreateShellItemArrayFromIDLists(&ids.0)?;
        let data: IDataObject = group.BindToHandler(None, &BHID_DataObject)?;
        data.QueryGetData(&FORMAT).ok()?;
        Ok(data)
    }
}

pub(crate) fn drag(hwnd: HWND, paths: &[String]) -> Result<()> {
    let data = file_data(paths)?;
    // Оболочка сама ведёт курсор и отменяет перенос по Esc.
    // На полке только ссылки. Не разрешаем приёмнику удалить оригиналы.
    unsafe { SHDoDragDrop(Some(hwnd), &data, None, DROPEFFECT_COPY)? };
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::mpsc};

    #[test]
    fn shelf_survives_restart_and_corrupt_file_is_preserved() {
        let root = std::env::temp_dir().join(format!("di-shelf-store-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("shelf.json");
        let items = vec![root.join("пример.txt").to_string_lossy().to_string()];
        save(&path, &items).unwrap();
        assert_eq!(load(&path).unwrap(), items);
        let updated = vec![root.join("новый.txt").to_string_lossy().to_string()];
        save(&path, &updated).unwrap();
        assert_eq!(load(&path).unwrap(), updated);
        std::fs::write(&path, b"{broken").unwrap();
        assert!(load(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"{broken");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn shell_exposes_individual_and_mixed_folder_files() {
        let root = std::env::temp_dir().join(format!("di-drop-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
                unsafe { OleUninitialize() };
            }
        }
        unsafe { OleInitialize(None).unwrap() };
        let _cleanup = Cleanup(root.clone());
        fs::create_dir(root.join("другая папка")).unwrap();
        let paths = ["1 тест.txt", "другая папка/два.txt"].map(|name| {
            let path = root.join(name);
            fs::write(&path, "ok").unwrap();
            path.to_str().unwrap().replace('/', "\\")
        });
        let (events, rx) = mpsc::channel();
        let target: IDropTarget = Target {
            events,
            accepts: Cell::new(false),
        }
        .into();
        for list in [&paths[..1], &paths[..]] {
            let data = file_data(list).unwrap();
            let mut effect = DROPEFFECT_COPY;
            unsafe {
                target
                    .DragEnter(&data, MK_LBUTTON, POINTL::default(), &mut effect)
                    .unwrap();
                assert_eq!(effect, DROPEFFECT_COPY);
                target
                    .Drop(&data, MODIFIERKEYS_FLAGS(0), POINTL::default(), &mut effect)
                    .unwrap();
            }
            let Event::Files(received) = rx.try_recv().unwrap() else {
                panic!("Нет файлов")
            };
            // Windows may spell the same temporary profile with its 8.3 alias
            // (for example RUNNER~1) when the shell marshals a drop payload.
            // Compare canonical paths so the test checks the file contract,
            // not the casing or alias form chosen by the runner.
            let normalize = |path: &str| {
                fs::canonicalize(path)
                    .unwrap()
                    .to_string_lossy()
                    .to_ascii_lowercase()
            };
            let received_normalized: Vec<_> = received.iter().map(|p| normalize(p)).collect();
            let expected_normalized: Vec<_> = list.iter().map(|p| normalize(p)).collect();
            assert_eq!(received_normalized, expected_normalized);
            assert!(list.iter().all(|p| fs::read_to_string(p).unwrap() == "ok"));
        }
    }
}
