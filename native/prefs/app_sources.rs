//! Windows discovery runs on a worker. Only plain strings and premultiplied
//! pixels cross threads. No calls to Shell or the registry in a paint handler.
use di_services::Image;
use std::{
    collections::{BTreeMap, HashSet},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, Sender},
};
use windows::{
    core::*,
    Win32::{
        Foundation::*,
        Graphics::Imaging::*,
        Storage::FileSystem::GetDriveTypeW,
        System::{Com::*, Threading::*},
        UI::{
            Shell::{Common::COMDLG_FILTERSPEC, *},
            WindowsAndMessaging::*,
        },
    },
};
use winreg::{enums::*, RegKey};

pub(super) struct Candidate {
    pub exe: String,
    pub title: String,
    pub running: bool,
    pub icon: Option<Image>,
}

pub(super) enum Discovery {
    Apps(Vec<Candidate>),
    Icon(String, Image),
    Done,
}

fn wake(window: usize) {
    // No data in the message: a closed sheet simply drops its receiver.
    unsafe {
        let _ = PostMessageW(Some(HWND(window as _)), WM_NULL, WPARAM(0), LPARAM(0));
    }
}

fn apartment<T>(run: impl FnOnce() -> T) -> Result<T> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        let result = run();
        CoUninitialize();
        Ok(result)
    }
}

pub(super) fn discover(window: HWND) -> Option<Receiver<Discovery>> {
    let (tx, rx) = mpsc::channel();
    let owner = window.0 as usize;
    std::thread::Builder::new()
        .name("island-apps".into())
        .spawn(move || {
            let _ = apartment(|| scan(&tx, owner));
            let _ = tx.send(Discovery::Done);
            wake(owner);
        })
        .ok()?;
    Some(rx)
}

#[derive(Default)]
struct Index {
    paths: BTreeMap<String, PathBuf>,
    apps: BTreeMap<String, Candidate>,
}

impl Index {
    fn insert(&mut self, path: PathBuf, title: &str, running: bool) {
        let Some(exe) = path.file_name().and_then(|s| s.to_str()) else {
            return;
        };
        let key = exe.to_lowercase();
        if !key.ends_with(".exe")
            || key.len() <= 4
            || crate::platform::shell_process(&key)
            || matches!(
                key.as_str(),
                "applicationframehost.exe" | "dynamicisland.exe"
            )
        {
            return;
        }
        if !running
            && (key.starts_with("unins")
                || matches!(
                    key.as_str(),
                    "update.exe"
                        | "updater.exe"
                        | "setup.exe"
                        | "msiexec.exe"
                        | "rundll32.exe"
                        | "cmd.exe"
                        | "wscript.exe"
                        | "conhost.exe"
                ))
        {
            return;
        }
        let app = self.apps.entry(key.clone()).or_insert_with(|| Candidate {
            exe: exe.into(),
            title: String::new(),
            running,
            icon: None,
        });
        if !title.is_empty() && app.title.is_empty() && title.len() < 150 {
            app.title = title.into();
        }
        app.running |= running;
        self.paths.entry(key).or_insert(path);
    }

    fn send(&mut self, tx: &Sender<Discovery>, owner: usize) -> bool {
        let rows = std::mem::take(&mut self.apps).into_values().collect();
        if tx.send(Discovery::Apps(rows)).is_err() {
            return false;
        }
        wake(owner);
        true
    }
}

fn scan(tx: &Sender<Discovery>, owner: usize) {
    let mut list = Index::default();
    for path in running_windows() {
        list.insert(path, "", true);
    }
    if !list.send(tx, owner) {
        return;
    }
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let root = RegKey::predef(hive);
        for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
            let Ok(key) = root.open_subkey_with_flags(
                r"Software\Microsoft\Windows\CurrentVersion\App Paths",
                KEY_READ | view,
            ) else {
                continue;
            };
            for name in key.enum_keys().flatten() {
                let Ok(app) = key.open_subkey_with_flags(name, KEY_READ | view) else {
                    continue;
                };
                if let Ok(path) = app.get_value::<String, _>("") {
                    let path = PathBuf::from(path.trim().trim_matches('"'));
                    if local(&path) && path.is_file() {
                        list.insert(path, "", false);
                    }
                }
            }
        }
    }
    if !list.send(tx, owner) {
        return;
    }
    // Read each shortcut's target without launching it or resolving missing
    // links. Skip junctions and network targets in redirected profiles.
    for root in ["ProgramData", "APPDATA"]
        .into_iter()
        .filter_map(std::env::var_os)
    {
        let dir = PathBuf::from(root).join(r"Microsoft\Windows\Start Menu\Programs");
        if local(&dir) {
            shortcuts(&dir, 0, &mut list);
        }
    }
    if !list.send(tx, owner) {
        return;
    }
    let Ok(wic) = factory() else { return };
    for (index, (_, path)) in list.paths.into_iter().enumerate() {
        if let Some(icon) = load_icon(&wic, &path) {
            let Some(name) = path.file_name() else {
                continue;
            };
            if tx
                .send(Discovery::Icon(name.to_string_lossy().into_owned(), icon))
                .is_err()
            {
                break;
            }
            if index % 12 == 0 {
                wake(owner);
            }
        }
    }
}

fn local(path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let Some(std::path::Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let std::path::Prefix::Disk(drive) = prefix.kind() else {
        return false;
    };
    let root = HSTRING::from(format!("{}:\\", drive as char));
    unsafe { GetDriveTypeW(&root) == 3 } // DRIVE_FIXED
}

fn shortcuts(dir: &Path, depth: u8, index: &mut Index) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for file in entries.flatten() {
        let Ok(kind) = file.file_type() else { continue };
        if kind.is_symlink() {
            continue;
        }
        let path = file.path();
        if kind.is_dir() {
            if depth < 5 {
                shortcuts(&path, depth + 1, index);
            }
            continue;
        }
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("lnk"))
        {
            continue;
        }
        let Ok(exe) = shortcut_target(&path) else {
            continue;
        };
        if local(&exe) && exe.is_file() {
            let label = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or_default();
            index.insert(exe, label, false);
        }
    }
}

fn shortcut_target(path: &Path) -> Result<PathBuf> {
    unsafe {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let file: IPersistFile = link.cast()?;
        file.Load(&HSTRING::from(path.as_os_str()), STGM_READ)?;
        let mut target = [0u16; 2048];
        link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        let n = target.iter().position(|&x| x == 0).unwrap_or_default();
        Ok(PathBuf::from(String::from_utf16_lossy(&target[..n])))
    }
}

fn running_windows() -> Vec<PathBuf> {
    unsafe extern "system" fn visit(h: HWND, data: LPARAM) -> BOOL {
        let flags = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if !IsWindowVisible(h).as_bool()
            || (flags & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) != 0
                && flags & WS_EX_APPWINDOW.0 == 0)
        {
            return true.into();
        }
        let Some(pid) = crate::platform::app_window_pid(h) else {
            return true.into();
        };
        if pid != GetCurrentProcessId() && GetWindowTextLengthW(h) > 0 {
            (*(data.0 as *mut HashSet<u32>)).insert(pid);
        }
        true.into()
    }
    unsafe {
        let mut ids = HashSet::<u32>::new();
        let _ = EnumWindows(Some(visit), LPARAM(&mut ids as *mut _ as isize));
        let mut paths = Vec::new();
        for pid in ids {
            let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                continue;
            };
            let mut path = [0u16; 2048];
            let mut length = path.len() as u32;
            let ok = QueryFullProcessImageNameW(
                handle,
                PROCESS_NAME_WIN32,
                PWSTR(path.as_mut_ptr()),
                &mut length,
            );
            let _ = CloseHandle(handle);
            if ok.is_ok() {
                paths.push(PathBuf::from(String::from_utf16_lossy(
                    &path[..length as usize],
                )));
            }
        }
        paths
    }
}

#[test]
fn discovery_omits_shared_hosts_without_losing_real_applications() {
    let mut index = Index::default();
    for exe in [
        "TextInputHost.exe",
        "SearchHost.EXE",
        "ApplicationFrameHost.exe",
        "DynamicIsland.exe",
        "explorer.exe",
        "WindowsTerminal.exe",
        "SearchHostStudio.exe",
    ] {
        index.insert(PathBuf::from(exe), "", true);
    }
    index.insert(PathBuf::from("setup.exe"), "Installer", false);
    index.insert(PathBuf::from("WINDOWSTERMINAL.EXE"), "Терминал", false);
    assert_eq!(index.apps.len(), 3);
    assert_eq!(index.paths.len(), 3);
    assert!(index.apps["windowsterminal.exe"].running);
    assert_eq!(index.apps["windowsterminal.exe"].title, "Терминал");
    assert!(index.apps.contains_key("explorer.exe"));
    assert!(index.apps.contains_key("searchhoststudio.exe"));
}

pub(super) fn factory() -> Result<IWICImagingFactory> {
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

pub(super) fn load_icon(wic: &IWICImagingFactory, path: &Path) -> Option<Image> {
    if !local(path) {
        return None;
    }
    unsafe {
        let mut handle = HICON::default();
        let source = HSTRING::from(path.as_os_str());
        if ExtractIconExW(&source, 0, Some(&mut handle), None, 1) != 1 || handle.is_invalid() {
            return None;
        }
        let bitmap = wic.CreateBitmapFromHICON(handle);
        let _ = DestroyIcon(handle);
        let bitmap = WICConvertBitmapSource(&GUID_WICPixelFormat32bppPBGRA, &bitmap.ok()?).ok()?;
        let (mut width, mut height) = (0, 0);
        bitmap.GetSize(&mut width, &mut height).ok()?;
        if width == 0 || height == 0 || width > 256 || height > 256 {
            return None;
        }
        let mut bgra = vec![0; (width * height * 4) as usize];
        bitmap
            .CopyPixels(std::ptr::null(), width * 4, &mut bgra)
            .ok()?;
        Some(Image {
            width,
            height,
            bgra,
        })
    }
}

pub(super) type FileResult = std::result::Result<Option<Candidate>, ()>;

pub(super) fn browse(owner: HWND) -> Option<Receiver<FileResult>> {
    let (tx, rx) = mpsc::channel();
    let window = owner.0 as usize;
    std::thread::Builder::new()
        .name("island-choose-exe".into())
        .spawn(move || {
            let result = apartment(|| choose_file(HWND(window as _)))
                .and_then(|result| result)
                .map_err(|_| ());
            let _ = tx.send(result);
            wake(window);
        })
        .ok()?;
    Some(rx)
}

fn choose_file(owner: HWND) -> Result<Option<Candidate>> {
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            dialog.GetOptions()?
                | FOS_FORCEFILESYSTEM
                | FOS_FILEMUSTEXIST
                | FOS_NOCHANGEDIR
                | FOS_DONTADDTORECENT,
        )?;
        dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
            pszName: w!("Приложения Windows (*.exe)"),
            pszSpec: w!("*.exe"),
        }])?;
        dialog.SetTitle(w!("Выбор приложения"))?;
        dialog.SetOkButtonLabel(w!("Добавить"))?;
        if let Err(error) = dialog.Show(Some(owner)) {
            return if error.code() == ERROR_CANCELLED.to_hresult() {
                Ok(None)
            } else {
                Err(error)
            };
        }
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let value = name.to_string();
        CoTaskMemFree(Some(name.0.cast()));
        let path = PathBuf::from(value.map_err(|_| Error::from(E_INVALIDARG))?);
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            return Err(Error::from(E_INVALIDARG));
        }
        let exe = path
            .file_name()
            .ok_or_else(|| Error::from(E_INVALIDARG))?
            .to_string_lossy()
            .into_owned();
        let icon = factory().ok().and_then(|wic| load_icon(&wic, &path));
        Ok(Some(Candidate {
            exe,
            title: String::new(),
            icon,
            running: false,
        }))
    }
}
