use super::*;
use windows::Win32::{
    Foundation::FILETIME,
    System::{
        SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::GetSystemTimes,
    },
};

fn ticks(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}
fn times() -> Option<(u64, u64)> {
    let (mut idle, mut kernel, mut user) = (FILETIME::default(), FILETIME::default(), FILETIME::default());
    unsafe { GetSystemTimes(Some(&mut idle), Some(&mut kernel), Some(&mut user)) }.ok()?;
    // kernel уже включает idle
    Some((ticks(idle), ticks(kernel) + ticks(user)))
}
fn ram() -> f32 {
    let mut m = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    if unsafe { GlobalMemoryStatusEx(&mut m) }.is_ok() {
        (m.dwMemoryLoad as f32 / 100.).clamp(0., 1.)
    } else {
        0.
    }
}
/// Нагрузка ЦП и ОЗУ раз в секунду, только пока включено «showLoad»; иначе поток спит.
pub(super) fn run(h: Hub, rx: Rx, _: Tx) {
    let mut prev: Option<(u64, u64)> = None;
    while !h.stopped() {
        if h.cfg()["showLoad"].as_bool().unwrap_or(false) {
            let now = times();
            let cpu = match (prev, now) {
                (Some((i0, t0)), Some((i1, t1))) if t1 > t0 && i1 >= i0 => {
                    (1. - (i1 - i0) as f32 / (t1 - t0) as f32).clamp(0., 1.)
                }
                _ => 0.,
            };
            prev = now;
            let ram = ram();
            h.update(|s| {
                s.cpu = cpu;
                s.ram = ram;
            });
            match rx.recv_timeout(Duration::from_secs(1)) {
                Ok(Cmd::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
                _ => {}
            }
        } else {
            prev = None;
            let reset = {
                let state = h.state.lock().unwrap();
                state.cpu != 0. || state.ram != 0.
            };
            if reset {
                h.update(|s| {
                    s.cpu = 0.;
                    s.ram = 0.;
                });
            }
            if matches!(rx.recv(), Ok(Cmd::Stop) | Err(_)) {
                return;
            }
        }
    }
}
