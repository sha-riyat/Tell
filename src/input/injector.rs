use std::thread;
use std::time::Duration;
use windows::Win32::Foundation::{HANDLE, HGLOBAL};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, RegisterClipboardFormatW,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, SendInput,
    VIRTUAL_KEY, VK_CONTROL, VK_RETURN, VK_V,
};
use windows::core::w;

const CF_UNICODETEXT_ID: u32 = 13;

/// Universal Windows text injector:
/// - Short phrases (`<= 80` UTF-16 code units) or Terminal windows: atomic `SendInput` (`KEYEVENTF_UNICODE`)
///   so clipboard & terminal `Ctrl+V` quirks are completely avoided.
/// - Long paragraphs in GUI/Electron apps: stealth transactional clipboard paste flagged with
///   `ExcludeClipboardContentFromMonitorProcessing`, `CanIncludeInClipboardHistory = 0`, and
///   `CanUploadToCloudClipboard = 0` so **Windows `Win+V` clipboard history is never polluted**,
///   followed by restoring any prior user clipboard text.
pub fn inject_text(text: &str, is_terminal: bool) {
    if text.is_empty() {
        return;
    }

    let utf16_len = text.encode_utf16().count();
    if is_terminal || utf16_len <= 80 {
        send_unicode_keystrokes(text);
    } else if !stealth_clipboard_paste(text) {
        // Guaranteed fallback if another app temporarily locked the clipboard
        send_unicode_keystrokes(text);
    }
}

fn send_unicode_keystrokes(text: &str) {
    let mut inputs: Vec<INPUT> = Vec::with_capacity(text.len() * 2);

    for ch in text.chars() {
        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            inputs.push(vk_input(VK_RETURN, false));
            inputs.push(vk_input(VK_RETURN, true));
            continue;
        }

        let mut buf = [0u16; 2];
        for &unit in ch.encode_utf16(&mut buf).iter() {
            inputs.push(unicode_input(unit, false));
            inputs.push(unicode_input(unit, true));
        }
    }

    // Send in bounded batches of 64 events so heavy Electron editors never overflow input queues
    for chunk in inputs.chunks(64) {
        unsafe {
            let _ = SendInput(chunk, std::mem::size_of::<INPUT>() as i32);
        }
        if inputs.len() > 64 {
            thread::sleep(Duration::from_millis(2));
        }
    }
}

fn unicode_input(scan_utf16: u16, key_up: bool) -> INPUT {
    let flags = if key_up {
        KEYEVENTF_UNICODE | KEYEVENTF_KEYUP
    } else {
        KEYEVENTF_UNICODE
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(0),
                wScan: scan_utf16,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn vk_input(vk: VIRTUAL_KEY, key_up: bool) -> INPUT {
    let flags = if key_up {
        KEYEVENTF_KEYUP
    } else {
        Default::default()
    };
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn stealth_clipboard_paste(text: &str) -> bool {
    unsafe {
        // Retry briefly if clipboard is momentarily busy
        let mut opened = false;
        for _ in 0..5 {
            if OpenClipboard(None).is_ok() {
                opened = true;
                break;
            }
            thread::sleep(Duration::from_millis(6));
        }
        if !opened {
            return false;
        }

        // 1. Snapshot prior CF_UNICODETEXT if present so the user never loses what they copied!
        let saved_prior_utf16 = snapshot_current_unicode_clipboard();

        if EmptyClipboard().is_err() {
            let _ = CloseClipboard();
            return false;
        }

        // 2. Write dictated UTF-16 payload
        let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
        if !set_clipboard_bytes(
            CF_UNICODETEXT_ID,
            std::slice::from_raw_parts(wide.as_ptr().cast::<u8>(), wide.len() * 2),
        ) {
            let _ = CloseClipboard();
            return false;
        }

        // 3. Apply Microsoft official Win+V & Cloud Clipboard exclusion markers!
        let fmt_exclude =
            RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing"));
        let fmt_history = RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory"));
        let fmt_cloud = RegisterClipboardFormatW(w!("CanUploadToCloudClipboard"));
        let zero_dword = 0u32.to_ne_bytes();

        if fmt_exclude != 0 {
            let _ = set_clipboard_bytes(fmt_exclude, &zero_dword);
        }
        if fmt_history != 0 {
            let _ = set_clipboard_bytes(fmt_history, &zero_dword);
        }
        if fmt_cloud != 0 {
            let _ = set_clipboard_bytes(fmt_cloud, &zero_dword);
        }

        let _ = CloseClipboard();

        // 4. Trigger atomic Ctrl+V
        let paste_seq = [
            vk_input(VK_CONTROL, false),
            vk_input(VK_V, false),
            vk_input(VK_V, true),
            vk_input(VK_CONTROL, true),
        ];
        let _ = SendInput(&paste_seq, std::mem::size_of::<INPUT>() as i32);

        // 5. Wait 45ms for target message pump to consume WM_PASTE, then restore prior clipboard stealthily!
        thread::sleep(Duration::from_millis(45));
        if OpenClipboard(None).is_ok() {
            let _ = EmptyClipboard();
            if let Some(prior_bytes) = saved_prior_utf16 {
                let _ = set_clipboard_bytes(CF_UNICODETEXT_ID, &prior_bytes);
                if fmt_exclude != 0 {
                    let _ = set_clipboard_bytes(fmt_exclude, &zero_dword);
                }
                if fmt_history != 0 {
                    let _ = set_clipboard_bytes(fmt_history, &zero_dword);
                }
            }
            let _ = CloseClipboard();
        }

        true
    }
}

unsafe fn snapshot_current_unicode_clipboard() -> Option<Vec<u8>> {
    unsafe {
        let handle = GetClipboardData(CF_UNICODETEXT_ID).ok()?;
        if handle.0.is_null() {
            return None;
        }
        let hmem = HGLOBAL(handle.0);
        let size = GlobalSize(hmem);
        if size == 0 || size > 16 * 1024 * 1024 {
            return None;
        }
        let ptr = GlobalLock(hmem);
        if ptr.is_null() {
            return None;
        }
        let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(hmem);
        Some(bytes)
    }
}

unsafe fn set_clipboard_bytes(format: u32, bytes: &[u8]) -> bool {
    unsafe {
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, bytes.len()) else {
            return false;
        };
        let dst = GlobalLock(hmem);
        if dst.is_null() {
            return false;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst.cast::<u8>(), bytes.len());
        let _ = GlobalUnlock(hmem);
        SetClipboardData(format, HANDLE(hmem.0)).is_ok()
    }
}
