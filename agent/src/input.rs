//! Mouse and keyboard injection with SendInput.

use crate::capture::MonitorRect;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY,
    KEYEVENTF_KEYUP, KEYEVENTF_SCANCODE, KEYEVENTF_UNICODE, MOUSE_EVENT_FLAGS, MOUSEEVENTF_ABSOLUTE,
    MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN,
    MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_VIRTUALDESK, MOUSEEVENTF_WHEEL, MOUSEINPUT, SendInput, VIRTUAL_KEY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};

fn send(inputs: &[INPUT]) {
    unsafe {
        SendInput(inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn mouse(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn key(scan: u16, vk: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// Convert a normalised (0..1) position on `mon` to SendInput absolute virtual-desktop coordinates.
fn to_abs(mon: &MonitorRect, nx: f64, ny: f64) -> (i32, i32) {
    let (vx, vy, vw, vh) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2),
            GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2),
        )
    };
    let px = mon.left as f64 + nx.clamp(0.0, 1.0) * (mon.width - 1) as f64;
    let py = mon.top as f64 + ny.clamp(0.0, 1.0) * (mon.height - 1) as f64;
    let ax = ((px - vx as f64) * 65535.0 / (vw - 1) as f64).round() as i32;
    let ay = ((py - vy as f64) * 65535.0 / (vh - 1) as f64).round() as i32;
    (ax, ay)
}

pub fn move_to(mon: &MonitorRect, nx: f64, ny: f64) {
    let (x, y) = to_abs(mon, nx, ny);
    send(&[mouse(x, y, 0, MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)]);
}

pub fn button(mon: &MonitorRect, nx: f64, ny: f64, btn: u8, down: bool) {
    let flag = match (btn, down) {
        (0, true) => MOUSEEVENTF_LEFTDOWN,
        (0, false) => MOUSEEVENTF_LEFTUP,
        (1, true) => MOUSEEVENTF_MIDDLEDOWN,
        (1, false) => MOUSEEVENTF_MIDDLEUP,
        (2, true) => MOUSEEVENTF_RIGHTDOWN,
        (2, false) => MOUSEEVENTF_RIGHTUP,
        _ => return,
    };
    let (x, y) = to_abs(mon, nx, ny);
    send(&[mouse(x, y, 0, flag | MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK)]);
}

/// Wheel deltas in Windows units (120 = one notch). Positive dy scrolls up.
pub fn wheel(dx: i32, dy: i32) {
    let mut v = Vec::with_capacity(2);
    if dy != 0 {
        v.push(mouse(0, 0, dy, MOUSEEVENTF_WHEEL));
    }
    if dx != 0 {
        v.push(mouse(0, 0, dx, MOUSEEVENTF_HWHEEL));
    }
    if !v.is_empty() {
        send(&v);
    }
}

/// Press/release a key by PS/2 set-1 scan code (layout independent).
pub fn scancode(sc: u16, extended: bool, down: bool) {
    let mut f = KEYEVENTF_SCANCODE;
    if extended {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    if !down {
        f |= KEYEVENTF_KEYUP;
    }
    send(&[key(sc, 0, f)]);
}

/// Type arbitrary Unicode text (used by the phone's virtual keyboard / IME).
pub fn text(s: &str) {
    let mut v = Vec::new();
    for u in s.encode_utf16() {
        v.push(key(u, 0, KEYEVENTF_UNICODE));
        v.push(key(u, 0, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
    }
    if !v.is_empty() {
        send(&v);
    }
}

// ---------- dedicated input thread ----------
// SendInput only reaches the desktop the calling thread is attached to, so all injection runs on
// one OS thread that re-attaches to the input desktop (Default <-> Winlogon) as it changes.

pub enum Cmd {
    Move(f64, f64),
    Button(f64, f64, u8, bool),
    Wheel(i32, i32),
    Key(u16, bool, bool),
    Text(String),
    CtrlAltDel,
}

static INJECTOR: std::sync::OnceLock<std::sync::Mutex<std::sync::mpsc::Sender<(MonitorRect, Cmd)>>> =
    std::sync::OnceLock::new();

pub fn inject(mon: MonitorRect, cmd: Cmd) {
    let tx = INJECTOR.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<(MonitorRect, Cmd)>();
        std::thread::Builder::new()
            .name("input".into())
            .spawn(move || {
                let mut last_sync = std::time::Instant::now() - std::time::Duration::from_secs(1);
                while let Ok((mon, cmd)) = rx.recv() {
                    if last_sync.elapsed() > std::time::Duration::from_millis(150) {
                        crate::desktop::follow_input_desktop();
                        last_sync = std::time::Instant::now();
                    }
                    match cmd {
                        Cmd::Move(x, y) => move_to(&mon, x, y),
                        Cmd::Button(x, y, b, d) => button(&mon, x, y, b, d),
                        Cmd::Wheel(dx, dy) => wheel(dx, dy),
                        Cmd::Key(sc, ext, d) => scancode(sc, ext, d),
                        Cmd::Text(s) => text(&s),
                        Cmd::CtrlAltDel => {
                            if !crate::desktop::send_sas() {
                                log::warn!("SendSAS unavailable (needs the installed service)");
                            }
                        }
                    }
                }
            })
            .expect("spawn input thread");
        std::sync::Mutex::new(tx)
    });
    let _ = tx.lock().unwrap().send((mon, cmd));
}
