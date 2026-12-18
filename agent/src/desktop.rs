//! Following the *input desktop*: Windows shows the lock screen, login screen and UAC prompts on
//! the secure "Winlogon" desktop, and normal apps on "Default". A thread can only capture/inject
//! into the desktop it is attached to, so capture and input threads re-attach whenever it changes.
//! Attaching to Winlogon requires running as SYSTEM (the service helper does).

use std::cell::RefCell;
use windows::Win32::Foundation::GENERIC_ALL;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_ACCESS_FLAGS, DESKTOP_CONTROL_FLAGS, GetUserObjectInformationW, HDESK,
    OpenInputDesktop, SetThreadDesktop, UOI_NAME,
};
use windows::core::{BOOL, s, w};

thread_local! {
    static CURRENT: RefCell<Option<(HDESK, String)>> = const { RefCell::new(None) };
}

fn desktop_name(h: HDESK) -> String {
    let mut buf = [0u16; 128];
    let mut needed = 0u32;
    unsafe {
        let _ = GetUserObjectInformationW(
            windows::Win32::Foundation::HANDLE(h.0),
            UOI_NAME,
            Some(buf.as_mut_ptr() as *mut _),
            (buf.len() * 2) as u32,
            Some(&mut needed),
        );
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    String::from_utf16_lossy(&buf[..len])
}

/// Attach the calling thread to the current input desktop if it changed.
/// Returns the desktop name (e.g. "Default", "Winlogon"), or None if it can't be opened.
pub fn follow_input_desktop() -> Option<String> {
    unsafe {
        let h = OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_ACCESS_FLAGS(GENERIC_ALL.0)).ok()?;
        let name = desktop_name(h);
        CURRENT.with(|cur| {
            let mut cur = cur.borrow_mut();
            if cur.as_ref().is_some_and(|(_, n)| *n == name) {
                let _ = CloseDesktop(h);
                return Some(name);
            }
            if SetThreadDesktop(h).is_ok() {
                if let Some((old, _)) = cur.take() {
                    let _ = CloseDesktop(old);
                }
                *cur = Some((h, name.clone()));
                Some(name)
            } else {
                let _ = CloseDesktop(h);
                None
            }
        })
    }
}

/// Generate a real Ctrl+Alt+Del (secure attention sequence). Works only from SYSTEM with the
/// SoftwareSASGeneration policy enabled (the installer sets it).
pub fn send_sas() -> bool {
    unsafe {
        let Ok(lib) = LoadLibraryW(w!("sas.dll")) else { return false };
        let Some(f) = GetProcAddress(lib, s!("SendSAS")) else { return false };
        let f: unsafe extern "system" fn(BOOL) = std::mem::transmute(f);
        f(BOOL(0)); // FALSE = caller is a service, not an application
        true
    }
}
