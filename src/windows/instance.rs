//! Explorer invocations forward local paths to the current desktop's window.
//! WM_COPYDATA keeps this entirely local, with no listener or state file.
use super::{Event, Intent};
use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::null,
    sync::OnceLock,
    time::Duration,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        System::{DataExchange::COPYDATASTRUCT, Threading::CreateMutexW},
        UI::{
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};
use winit::{
    event_loop::EventLoopProxy,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

pub const CLASS: &str = "local.takt.Player";
const MAGIC: usize = 0x54414b54;
static EVENTS: OnceLock<EventLoopProxy<Event>> = OnceLock::new();

pub fn args() -> (Intent, Vec<PathBuf>) {
    let mut intent = Intent::Play;
    let mut options = true;
    let mut paths = Vec::new();
    for arg in std::env::args_os().skip(1) {
        if options && (arg == "--enqueue" || arg == "-e") {
            intent = Intent::Append;
        } else if options && arg == "--" {
            options = false;
        } else if let Ok(path) = std::path::absolute(Path::new(&arg)) {
            paths.push(path);
        }
    }
    (intent, paths)
}

pub struct Instance(HANDLE);
impl Drop for Instance {
    fn drop(&mut self) {
        // SAFETY: this is our own live mutex handle.
        unsafe {
            CloseHandle(self.0);
        }
    }
}

pub fn acquire(intent: Intent, paths: &[PathBuf]) -> Option<Instance> {
    // SAFETY: the name is static, null attributes select the process default.
    let handle = unsafe { CreateMutexW(null(), 0, w!("Local\\local.takt.Player")) };
    if handle.is_null() {
        return None;
    }
    let instance = Instance(handle);
    if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        return Some(instance);
    }
    let mut words = vec![u16::from(intent == Intent::Append)];
    for path in paths {
        words.extend(path.as_os_str().encode_wide());
        words.push(0);
    }
    let data = COPYDATASTRUCT {
        dwData: MAGIC,
        cbData: (words.len() * 2) as u32,
        lpData: words.as_mut_ptr().cast(),
    };
    let name: Vec<u16> = CLASS.encode_utf16().chain([0]).collect();
    // The first instance may be between creating the mutex and installing its window procedure.
    for _ in 0..50 {
        // SAFETY: both the COPYDATASTRUCT and its payload outlive this synchronous call.
        unsafe {
            let hwnd = FindWindowW(name.as_ptr(), null());
            if !hwnd.is_null() {
                let mut result = 0;
                let sent = SendMessageTimeoutW(
                    hwnd,
                    WM_COPYDATA,
                    0,
                    (&data as *const _) as isize,
                    SMTO_ABORTIFHUNG,
                    1500,
                    &mut result,
                );
                if sent == 0 || result == 1 {
                    return None;
                }
            }
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    None
}

pub fn attach(window: &Window, events: EventLoopProxy<Event>) {
    let RawWindowHandle::Win32(handle) = window.window_handle().unwrap().as_raw() else {
        return;
    };
    let _ = EVENTS.set(events);
    // SAFETY: the window and subclass run on this GUI thread, with no borrowed callback data.
    unsafe {
        SetWindowSubclass(handle.hwnd.get() as HWND, Some(messages), 1, 0);
    }
}

unsafe extern "system" fn messages(
    hwnd: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    let send = |event| EVENTS.get().is_some_and(|p| p.send_event(event).is_ok()) as isize;
    if msg == WM_COPYDATA && lp != 0 {
        // SAFETY: Windows provides a COPYDATASTRUCT and marshalled data for the
        // duration of WM_COPYDATA. Copy paths before returning to the sender.
        let data = unsafe { &*(lp as *const COPYDATASTRUCT) };
        if data.dwData != MAGIC
            || data.lpData.is_null()
            || !(2..=2_097_152).contains(&data.cbData)
            || data.cbData % 2 != 0
        {
            return 0;
        }
        let words = unsafe {
            std::slice::from_raw_parts(data.lpData.cast::<u16>(), data.cbData as usize / 2)
        };
        let intent = if words[0] == 1 {
            Intent::Append
        } else {
            Intent::Play
        };
        let files = words[1..]
            .split(|c| *c == 0)
            .filter(|s| !s.is_empty())
            .map(|s| PathBuf::from(OsString::from_wide(s)))
            .collect();
        return send(Event::Open(intent, files));
    }
    if msg == WM_APPCOMMAND {
        let cmd = ((lp >> 16) & 0xfff) as u16;
        if matches!(cmd, 11..=14 | 46 | 47) {
            return send(Event::Media(cmd));
        }
    }
    // SAFETY: unhandled window messages retain their original parameters.
    unsafe { DefSubclassProc(hwnd, msg, wp, lp) }
}
pub fn cursor(window: &Window) -> Option<(f64, f64)> {
    let pos = window.inner_position().ok()?;
    let mut p = POINT::default();
    // SAFETY: p points to a writable POINT on our stack.
    if unsafe { GetCursorPos(&mut p) } == 0 {
        return None;
    }
    let scale = window.scale_factor();
    Some(((p.x - pos.x) as f64 / scale, (p.y - pos.y) as f64 / scale))
}
