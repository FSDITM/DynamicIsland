use super::*;
use std::{
    os::windows::process::CommandExt,
    path::Path,
    process::Command,
    ptr::{null, null_mut},
};
use windows::{
    core::{w, Result, PCWSTR},
    Devices::{
        Bluetooth::{BluetoothConnectionStatus, BluetoothDevice},
        Enumeration::DeviceInformation,
        Radios::*,
    },
    Networking::Connectivity::{NetworkInformation, NetworkStatusChangedEventHandler},
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::{HWND, LPARAM, WPARAM},
        Media::Audio::{Endpoints::IAudioEndpointVolume, *},
        NetworkManagement::{IpHelper::*, Rras::*},
        Networking::WinSock::AF_INET,
        System::{
            Com::{StructuredStorage::*, *},
            Power::SetSuspendState,
            Shutdown::LockWorkStation,
        },
        UI::WindowsAndMessaging::*,
    },
};
use winreg::{enums::*, RegKey};
const THEME: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
fn theme(toggle: bool) -> std::io::Result<bool> {
    let reg = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        THEME,
        if toggle {
            KEY_READ | KEY_WRITE
        } else {
            KEY_READ
        },
    )?;
    let dark = reg.get_value::<u32, _>("AppsUseLightTheme")? == 0;
    if !toggle {
        return Ok(dark);
    }
    let shell = reg
        .get_value::<u32, _>("SystemUsesLightTheme")
        .unwrap_or(u32::from(!dark));
    reg.set_value("AppsUseLightTheme", &u32::from(dark))?;
    if let Err(e) = reg.set_value("SystemUsesLightTheme", &u32::from(shell == 0)) {
        let _ = reg.set_value("AppsUseLightTheme", &u32::from(!dark));
        return Err(e);
    }
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND(65535usize as *mut _),
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("ImmersiveColorSet").0 as isize),
            SMTO_ABORTIFHUNG,
            200,
            None,
        );
    }
    Ok(!dark)
}
fn named_device(d: &IMMDevice) -> Result<String> {
    unsafe {
        let mut value = d
            .OpenPropertyStore(STGM_READ)?
            .GetValue(&PKEY_Device_FriendlyName)?;
        let text = PropVariantToStringAlloc(&value);
        let _ = PropVariantClear(&mut value);
        let p = text?;
        let result = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        Ok(result)
    }
}
fn endpoint(
    e: &IMMDeviceEnumerator,
    flow: EDataFlow,
    name: &str,
    list: bool,
    names: &mut Vec<String>,
) -> Result<IAudioEndpointVolume> {
    unsafe {
        let mut selected = None;
        if list || !name.is_empty() {
            let devices = e.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
            for i in 0..devices.GetCount()? {
                let Ok(d) = devices.Item(i) else { continue };
                let Ok(label) = named_device(&d) else {
                    continue;
                };
                if label == name {
                    selected = Some(d);
                }
                names.push(label);
            }
        }
        let d = match selected {
            Some(d) => d,
            None if name.is_empty() => e.GetDefaultAudioEndpoint(flow, eMultimedia)?,
            None => {
                return Err(windows::core::Error::from_hresult(
                    windows::Win32::Foundation::E_FAIL,
                ))
            }
        };
        d.Activate(CLSCTX_ALL, None)
    }
}
fn audio(h: &Shared, name: &str, v: f32) -> Result<()> {
    let cfg = h.settings.lock().unwrap();
    let input = cfg["micDevice"].as_str().unwrap_or("").to_string();
    let output = cfg["volumeDevice"].as_str().unwrap_or("").to_string();
    drop(cfg);
    let list = name == "controls" || name == "refresh";
    let (mut inputs, mut outputs) = (vec![], vec![]);
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let speaker = endpoint(&e, eRender, &output, list, &mut outputs).ok();
        let mic = endpoint(&e, eCapture, &input, list, &mut inputs).ok();
        if (speaker.is_none() && matches!(name, "volume" | "wheel" | "mute"))
            || (mic.is_none() && name == "mic")
        {
            return Err(windows::core::Error::from_hresult(
                windows::Win32::Foundation::E_FAIL,
            ));
        }
        if let Some(ref s) = speaker {
            if name == "mute" {
                s.SetMute(!s.GetMute()?.as_bool(), null())?;
            }
            if matches!(name, "volume" | "wheel") {
                let level = (if name == "wheel" {
                    s.GetMasterVolumeLevelScalar()? + v
                } else {
                    v
                })
                .clamp(0., 1.);
                s.SetMasterVolumeLevelScalar(level, null())?;
                if level > 0. && s.GetMute()?.as_bool() {
                    s.SetMute(false, null())?;
                }
            }
        }
        if name == "mic" {
            if let Some(ref m) = mic {
                m.SetMute(!m.GetMute()?.as_bool(), null())?;
            }
        }
        let level = speaker
            .as_ref()
            .and_then(|s| s.GetMasterVolumeLevelScalar().ok())
            .unwrap_or_default();
        let muted = speaker
            .and_then(|s| s.GetMute().ok())
            .is_none_or(|b| b.as_bool());
        let mic_muted = mic
            .and_then(|s| s.GetMute().ok())
            .is_none_or(|b| b.as_bool());
        h.update(|s| {
            if list {
                s.inputs = inputs;
                s.outputs = outputs;
            }
            if matches!(name, "wheel" | "mute") {
                s.volume_feedback = Some(Instant::now());
            }
            s.volume = level;
            s.muted = muted;
            s.mic_muted = mic_muted
        });
    }
    Ok(())
}

fn radios(h: &Shared, cmd: &str) -> Result<()> {
    let list = Radio::GetRadiosAsync()?.join()?;
    let state = |kind| -> Option<bool> {
        let mut on = None;
        for r in &list {
            if r.Kind().ok() == Some(kind) {
                on = Some(on.unwrap_or(false) || r.State().ok() == Some(RadioState::On));
            }
        }
        on
    };
    for (key, kind) in [
        ("wifi", RadioKind::WiFi),
        ("bluetooth", RadioKind::Bluetooth),
    ] {
        if key != cmd {
            continue;
        }
        if Radio::RequestAccessAsync()?.join()? != RadioAccessStatus::Allowed {
            h.card(
                "Нет доступа к радиомодулю",
                "Проверьте разрешения Windows",
                3.,
            );
            continue;
        }
        let target = if state(kind) == Some(true) {
            RadioState::Off
        } else {
            RadioState::On
        };
        for r in &list {
            if r.Kind()? == kind && r.SetStateAsync(target)?.join()? != RadioAccessStatus::Allowed {
                h.card("Радиомодуль недоступен", "", 3.);
            }
        }
    }
    let wifi = state(RadioKind::WiFi);
    let bt = state(RadioKind::Bluetooth);
    h.update(|s| {
        s.wifi = wifi;
        s.bluetooth = bt;
    });
    // Периодическое обновление: список устройств слишком дорог.
    if cmd == "sync" {
        return Ok(());
    }
    let connected = BluetoothDevice::GetDeviceSelectorFromConnectionStatus(
        BluetoothConnectionStatus::Connected,
    )
    .and_then(|filter| DeviceInformation::FindAllAsyncAqsFilter(&filter)?.join())
    .map(|devices| {
        devices
            .into_iter()
            .filter_map(|d| d.Id().ok())
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    let selector = BluetoothDevice::GetDeviceSelectorFromPairingState(true)?;
    let mut names = vec![];
    for d in DeviceInformation::FindAllAsyncAqsFilter(&selector)?.join()? {
        let name = d.Name()?.to_string();
        if !name.is_empty() {
            let active = connected.contains(&d.Id()?);
            names.push((!active, if active { format!("●  {name}") } else { name }));
        }
    }
    names.sort();
    h.update(|s| s.bt = names.into_iter().map(|(_, n)| n).collect());
    Ok(())
}

fn execute(path: &str, args: &[&str]) -> bool {
    let Ok(mut child) = Command::new(path)
        .args(args)
        .creation_flags(0x08000000)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    else {
        return false;
    };
    for _ in 0..200 {
        if let Ok(Some(exit)) = child.try_wait() {
            return exit.success();
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = child.kill();
    let _ = child.wait();
    false
}
fn system_file(name: &str) -> String {
    let mut buf = [0u16; 512];
    let len =
        unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut buf)) }
            as usize;
    if len == 0 || len >= buf.len() {
        return String::new();
    }
    format!(r"{}\{}", String::from_utf16_lossy(&buf[..len]), name)
}
fn wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|v| *v == 0).unwrap_or(s.len())])
}
fn ipv4_interfaces() -> Vec<u64> {
    unsafe {
        let mut table = null_mut();
        if GetUnicastIpAddressTable(AF_INET, &mut table).0 != 0 || table.is_null() {
            return vec![];
        }
        let found = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_UNICASTIPADDRESS_ROW>(),
            (*table).NumEntries as usize,
        )
        .iter()
        .map(|r| r.InterfaceLuid.Value)
        .collect();
        FreeMibTable(table.cast());
        found
    }
}
fn active_vpn() -> Option<String> {
    unsafe {
        let mut table = null_mut();
        if GetIfTable2(&mut table).is_err() || table.is_null() {
            return None;
        }
        let rows = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        );
        let addressed = ipv4_interfaces();
        let name = rows.iter().find_map(|r| {
            // Адаптер без IPv4-адреса — «спящий», считаем выключенным.
            if r.OperStatus.0 != 1 || r.Type == 24 || !addressed.contains(&r.InterfaceLuid.Value) {
                return None;
            }
            let text = format!("{} {}", wide(&r.Alias), wide(&r.Description)).to_lowercase();
            let named = [
                "vpn",
                "wireguard",
                "wintun",
                "tap-windows",
                "tailscale",
                "warp",
                "mullvad",
                "nord",
                "proton",
                "openvpn",
                "happ",
                "v2ray",
                "xray",
                "sing-box",
                "singbox",
                "clash",
                "karing",
                "hiddify",
                "outline",
            ]
            .iter()
            .any(|k| text.contains(k));
            (named
                || (matches!(r.Type, 23 | 131)
                    && !["isatap", "teredo", "6to4"]
                        .iter()
                        .any(|k| text.contains(k))))
            .then_some(text)
        });
        FreeMibTable(table.cast());
        name
    }
}
fn toggle_vpn(h: &Shared) -> bool {
    let mut names = vec![RASENTRYNAMEW::default(); 128];
    let mut connections = vec![RASCONNW::default(); 128];
    let mut count = 0;
    names[0].dwSize = size_of::<RASENTRYNAMEW>() as u32;
    connections[0].dwSize = size_of::<RASCONNW>() as u32;
    unsafe {
        if RasEnumConnectionsW(
            Some(connections.as_mut_ptr()),
            &mut (size_of_val(&connections[..]) as u32),
            &mut count,
        ) == 0
        {
            if let Some(c) = connections
                .iter()
                .take(count as usize)
                .find(|c| wide(&{ c.szDeviceType }).eq_ignore_ascii_case("vpn"))
            {
                return RasHangUpW(c.hrasconn) == 0;
            }
        }
    }
    const EXTERNAL: [(&str, &str); 2] = [
        (
            "warp",
            r"C:\Program Files\Cloudflare\Cloudflare WARP\warp-cli.exe",
        ),
        (
            "mullvad",
            r"C:\Program Files\Mullvad VPN\resources\mullvad.exe",
        ),
    ];
    let active = active_vpn().unwrap_or_default();
    for (key, path) in EXTERNAL {
        if active.contains(key) && Path::new(path).is_file() {
            return execute(path, &["disconnect"]);
        }
    }
    // Чужой активный VPN не трогаем и второй поверх него не подключаем.
    if !active.is_empty() {
        h.card("VPN уже подключён", "Отключите его в самом приложении", 4.);
        return true;
    }
    unsafe {
        if RasEnumEntriesW(
            PCWSTR::null(),
            PCWSTR::null(),
            Some(names.as_mut_ptr()),
            &mut (size_of_val(&names[..]) as u32),
            &mut count,
        ) == 0
        {
            for item in names.iter().take(count as usize) {
                let mut entry = RASENTRYW {
                    dwSize: size_of::<RASENTRYW>() as u32,
                    ..Default::default()
                };
                if RasGetEntryPropertiesW(
                    PCWSTR::null(),
                    PCWSTR(item.szEntryName.as_ptr()),
                    Some(&mut entry),
                    &mut (size_of::<RASENTRYW>() as u32),
                    None,
                    None,
                ) == 0
                    && entry.dwType == 2
                {
                    return execute(&system_file("rasdial.exe"), &[&wide(&item.szEntryName)]);
                }
            }
        }
    }
    for (_, path) in EXTERNAL {
        if Path::new(path).is_file() {
            return execute(path, &["connect"]);
        }
    }
    false
}
pub(super) fn controls(h: Hub, rx: Rx, _: Tx) {
    if let Ok(d) = theme(false) {
        h.update(|s| s.dark = d);
    }
    let _ = audio(&h, "refresh", 0.);
    while let Ok(cmd) = rx.recv() {
        if h.stopped() {
            break;
        }
        let (name, v) = match cmd {
            Cmd::Stop => break,
            Cmd::Action(k, v) => (k, v),
            _ => ("refresh", 0.),
        };
        let ok = match name {
            "lock" => unsafe { LockWorkStation().is_ok() },
            "sleep" => unsafe { SetSuspendState(false, false, false) },
            "restart" | "shutdown" => execute(
                &system_file("shutdown.exe"),
                &[if name == "restart" { "/r" } else { "/s" }, "/t", "0"],
            ),
            "theme" => theme(true).map(|d| h.update(|s| s.dark = d)).is_ok(),
            "controls" | "sync" => {
                let _ = audio(&h, name, v);
                if let Ok(d) = theme(false) {
                    h.update(|s| s.dark = d);
                }
                true
            }
            _ => audio(&h, name, v).is_ok(),
        };
        if !ok {
            h.card(
                "Команда не выполнена",
                "Устройство или служба недоступны",
                3.,
            );
        }
    }
}
pub(super) fn radio(h: Hub, rx: Rx, _: Tx) {
    while let Ok(first) = rx.recv() {
        // Пока шёл долгий вызов, могли накопиться обновления — выполняем одно.
        let mut refresh = None;
        for cmd in std::iter::once(first).chain(rx.try_iter()) {
            if h.stopped() {
                return;
            }
            let ok = match cmd {
                Cmd::Stop => return,
                Cmd::Action("vpn", _) => toggle_vpn(&h),
                Cmd::Action(name @ ("wifi" | "bluetooth"), _) => radios(&h, name).is_ok(),
                Cmd::Action(name, _) => {
                    if refresh != Some("controls") {
                        refresh = Some(name);
                    }
                    true
                }
                _ => true,
            };
            if !ok {
                h.card(
                    "Команда не выполнена",
                    "Устройство или служба недоступны",
                    3.,
                );
            }
        }
        if let Some(name) = refresh {
            let _ = radios(&h, name);
        }
    }
}
pub(super) fn vpn(h: Hub, rx: Rx, tx: Tx) {
    let token = NetworkInformation::NetworkStatusChanged(&NetworkStatusChangedEventHandler::new(
        move |_| {
            let _ = tx.send(Cmd::Data);
            Ok(())
        },
    ));
    let mut previous = None;
    while !h.stopped() {
        let active = active_vpn();
        let enabled = h.enabled("eventVpn");
        let key = (active.clone(), enabled);
        if previous.as_ref() != Some(&key) {
            let up = active.is_some();
            let (mut short, mut detail) = ("VPN".to_string(), String::new());
            if up && enabled {
                if let Some(data) = online::get(
                    "ipwho.is",
                    "/?lang=ru&fields=ip,country,country_code,success",
                ) {
                    if let (Some(country), Some(code), Some(ip)) = (
                        data["country"].as_str(),
                        data["country_code"].as_str(),
                        data["ip"].as_str(),
                    ) {
                        short = format!("VPN {code}");
                        detail = format!("{country} · {ip}");
                    }
                }
                if active_vpn() != active || enabled != h.enabled("eventVpn") {
                    continue;
                }
            }
            // Только смена самого подключения, не переключатель события.
            if previous.as_ref().is_some_and(|(was, _)| *was != active) && enabled {
                h.post(Card {
                    kind: CardKind::Vpn(up),
                    title: if up { "VPN подключён" } else { "VPN отключён" }.into(),
                    subtitle: detail.clone(),
                    seconds: 3.,
                    ..Default::default()
                });
            }
            h.chip(40, if up && enabled { short } else { String::new() });
            h.update(|s| {
                s.vpn = up;
                s.vpn_info = detail;
            });
            previous = Some(key);
        }
        match rx.recv_timeout(Duration::from_secs(60)) {
            Ok(Cmd::Stop) => break,
            Ok(Cmd::Data) => {
                std::thread::sleep(Duration::from_millis(1000));
                while rx.try_recv().is_ok() {}
            }
            _ => (),
        }
    }
    if let Ok(t) = token {
        let _ = NetworkInformation::RemoveNetworkStatusChanged(t);
    }
}

/// Явная проверка кнопок на реальном выходе. Не запускается обычным cargo test.
#[test]
#[ignore = "Временно меняет громкость текущего устройства и восстанавливает её"]
fn local_volume_controls() {
    struct Restore(IAudioEndpointVolume, f32, windows::core::BOOL);
    impl Drop for Restore {
        fn drop(&mut self) {
            unsafe {
                let _ = self.0.SetMasterVolumeLevelScalar(self.1, null());
                let _ = self.0.SetMute(self.2.as_bool(), null());
            }
        }
    }
    let h = Shared {
        settings: Mutex::new(serde_json::json!({})),
        state: Mutex::default(),
        cards: Mutex::default(),
        wake: Box::new(|| {}),
        quit: AtomicBool::new(false),
        banners: Mutex::new(false),
    };
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED).unwrap();
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).unwrap();
        let speaker = endpoint(&e, eRender, "", false, &mut vec![]).unwrap();
        let start = speaker.GetMasterVolumeLevelScalar().unwrap();
        let muted = speaker.GetMute().unwrap();
        assert!(!muted.as_bool() && start >= 0.02, "Пропуск, звук выключен или уже на минимуме");
        let restore = Restore(speaker.clone(), start, muted);
        let mut last = None;
        for (command, delta, expected, off) in [
            ("wheel", -0.02, start - 0.02, false),
            ("wheel", 0.02, start, false),
            ("mute", 0., start, true),
            ("mute", 0., start, false),
        ] {
            audio(&h, command, delta).unwrap();
            let state = h.state.lock().unwrap();
            println!("{} {:.1}% mute={}", command, state.volume * 100., state.muted);
            assert!(state.volume_feedback > last);
            last = state.volume_feedback;
            assert!((state.volume - expected).abs() < 0.006);
            assert_eq!(state.muted, off);
            std::thread::sleep(std::time::Duration::from_millis(180));
        }
        drop(restore);
        assert!((speaker.GetMasterVolumeLevelScalar().unwrap() - start).abs() < 0.001);
        assert_eq!(speaker.GetMute().unwrap(), muted);
        drop(speaker);
        drop(e);
        RoUninitialize();
    }
}
