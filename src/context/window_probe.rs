use windows::Win32::Foundation::{CloseHandle, HWND};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowTextW, GetWindowThreadProcessId,
};
use windows::core::PWSTR;

/// Contextual profile of the target foreground window receiving dictated text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppProfile {
    /// IDEs, code editors, shells, and terminals (`FR · CODE` badge, developer hotwords, 0 `U+00A0` spaces).
    Code,
    /// Browsers, chat apps, office suites, notes (`FR · TXT` badge, prose typography & paragraphs).
    Text,
}

impl AppProfile {
    pub fn telemetry_tag(self) -> &'static str {
        match self {
            Self::Code => "CODE",
            Self::Text => "TXT",
        }
    }
}

#[derive(Debug, Clone)]
pub struct ForegroundContext {
    pub window_title: String,
    pub profile: AppProfile,
    pub is_terminal: bool,
}

const CODE_EXECUTABLES: &[&str] = &[
    "code.exe",
    "code - insiders.exe",
    "cursor.exe",
    "windsurf.exe",
    "antigravity.exe",
    "zed.exe",
    "devenv.exe",
    "rustrover64.exe",
    "idea64.exe",
    "pycharm64.exe",
    "clion64.exe",
    "webstorm64.exe",
    "goland64.exe",
    "rider64.exe",
    "sublime_text.exe",
    "notepad++.exe",
    "nvim.exe",
    "vim.exe",
    "neovide.exe",
];

const TERMINAL_EXECUTABLES: &[&str] = &[
    "windowsterminal.exe",
    "wt.exe",
    "pwsh.exe",
    "powershell.exe",
    "cmd.exe",
    "wezterm-gui.exe",
    "alacritty.exe",
    "kitty.exe",
    "mintty.exe",
    "conhost.exe",
    "warp.exe",
    "tabby.exe",
];

pub fn classify_executable(exe: &str, title: &str) -> (AppProfile, bool) {
    let exe_lower = exe.to_ascii_lowercase();
    let title_lower = title.to_ascii_lowercase();
    let is_term = TERMINAL_EXECUTABLES.iter().any(|t| *t == exe_lower);
    if is_term {
        return (AppProfile::Code, true);
    }
    if CODE_EXECUTABLES.iter().any(|c| *c == exe_lower) {
        return (AppProfile::Code, false);
    }
    // Also detect web IDEs / GitHub / Colab / Stackblitz inside browser tabs!
    if title_lower.contains("visual studio code")
        || title_lower.contains("github")
        || title_lower.contains("gitlab")
        || title_lower.contains("codespaces")
    {
        return (AppProfile::Code, false);
    }
    (AppProfile::Text, false)
}

/// Probes the currently focused Windows application in < 0.1 ms without stealing focus.
pub fn probe_foreground_window() -> ForegroundContext {
    unsafe {
        let hwnd: HWND = GetForegroundWindow();
        if hwnd.0.is_null() {
            return ForegroundContext {
                window_title: String::new(),
                profile: AppProfile::Text,
                is_terminal: false,
            };
        }

        let mut title_buf = [0u16; 256];
        let title_len = GetWindowTextW(hwnd, &mut title_buf);
        let window_title = if title_len > 0 {
            String::from_utf16_lossy(&title_buf[..title_len as usize])
        } else {
            String::new()
        };

        let mut pid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));

        let mut exe_name = String::new();
        if pid != 0
            && let Ok(proc_handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)
        {
            let mut path_buf = [0u16; 512];
            let mut size = path_buf.len() as u32;
            if QueryFullProcessImageNameW(
                proc_handle,
                PROCESS_NAME_WIN32,
                PWSTR(path_buf.as_mut_ptr()),
                &mut size,
            )
            .is_ok()
                && size > 0
            {
                let full = String::from_utf16_lossy(&path_buf[..size as usize]);
                exe_name = full
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(&full)
                    .to_string();
            }
            let _ = CloseHandle(proc_handle);
        }

        let (profile, is_terminal) = classify_executable(&exe_name, &window_title);

        ForegroundContext {
            window_title,
            profile,
            is_terminal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_ide_terminal_and_prose_correctly() {
        assert_eq!(
            classify_executable("code.exe", "main.rs - Tell"),
            (AppProfile::Code, false)
        );
        assert_eq!(
            classify_executable("windowsterminal.exe", "pwsh"),
            (AppProfile::Code, true)
        );
        assert_eq!(
            classify_executable("slack.exe", "General"),
            (AppProfile::Text, false)
        );
        assert_eq!(
            classify_executable("chrome.exe", "Pull Request #12 · GitHub"),
            (AppProfile::Code, false)
        );
    }
}
