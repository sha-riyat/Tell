#![cfg_attr(not(test), windows_subsystem = "windows")]

mod asr;
mod audio;
mod config;
mod context;
mod input;
mod models;
mod overlay;
mod postprocess;
mod tray;

use crate::asr::engine::{AsrEngineHandle, EngineCommand, trim_process_working_set};
use crate::audio::dsp::AtomicSpectrum14;
use crate::config::{AppConfig, AppPaths, OverlayAnchor, UserDictionary};
use crate::context::window_probe::probe_foreground_window;
use crate::input::hotkey::{DictationTriggerEvent, GlobalKeyboardHook};
use crate::models::catalog::{default_language, find_language};
use crate::overlay::renderer::{OverlayUiEvent, spawn_tx48_overlay};
use crate::tray::{SystemTray, TrayAction, WM_TRAYICON};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;
use windows::Win32::Foundation::{
    ERROR_ALREADY_EXISTS, GetLastError, HWND, LPARAM, LRESULT, WPARAM,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, HWND_MESSAGE, KillTimer, MSG, PM_REMOVE,
    PeekMessageW, PostQuitMessage, RegisterClassW, SetTimer, TranslateMessage, WM_CONTEXTMENU,
    WM_DESTROY, WM_LBUTTONUP, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

static TRAY_CLICKED: AtomicBool = AtomicBool::new(false);
const TIMER_POLL_EVENTS: usize = 1;

fn main() {
    // 1. Per-Monitor V2 HiDPI awareness for razor-sharp 1px TX-48 rendering across 100%-200% displays
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // 2. Single-instance OS mutex so launching `tell.exe` twice never duplicates hooks or RAM
    let _singleton = unsafe {
        let h = CreateMutexW(None, true, w!("Global\\TellTinyAsrSingleton"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        h
    };

    // 3. Resolve %APPDATA%\Tell & %LOCALAPPDATA%\Tell\models
    let paths = Arc::new(AppPaths::resolve());
    let _ = paths.ensure_dirs();
    let mut cfg = AppConfig::load_or_create(&paths.config_file);
    let mut dict = UserDictionary::load_or_create(&paths.dictionary_file);

    // 4. Shared lock-free 14-band voice spectrum + TX-48 DirectComposition 120fps renderer
    let spectrum = Arc::new(AtomicSpectrum14::default());
    let (ui_tx, ui_rx) = mpsc::channel::<OverlayUiEvent>();
    let Ok(overlay_ctrl) = spawn_tx48_overlay(&cfg, Arc::clone(&spectrum), ui_tx) else {
        return;
    };

    // 5. Spawn Smart-Hibernating TinyASR INT4 Worker Engine
    let engine = AsrEngineHandle::spawn(
        Arc::clone(&paths),
        cfg.clone(),
        dict.clone(),
        Arc::clone(&spectrum),
        overlay_ctrl.clone(),
    );

    // 6. Install Global Hold & Latch Keyboard Hook (`Ctrl + Win` + `Esc` + `Ctrl + Win + L`)
    let (hk_tx, hk_rx) = mpsc::channel::<DictationTriggerEvent>();
    let _kbd_hook = GlobalKeyboardHook::install(
        &cfg.hotkeys.activation,
        cfg.hotkeys.hold_threshold_ms,
        cfg.hotkeys.double_tap_ms,
        hk_tx,
    );

    // 7. Create lightweight message-only host window for System Tray & 15ms channel coordination
    let Ok(host_hwnd) = create_message_host_window() else {
        return;
    };
    let active_badge = find_language(&cfg.primary_language)
        .unwrap_or_else(default_language)
        .badge;
    let tray = SystemTray::new(host_hwnd, active_badge).ok();

    unsafe {
        let _ = SetTimer(host_hwnd, TIMER_POLL_EVENTS, 16, None);
    }

    // Drop startup transient allocations immediately so idle footprint starts minimal
    trim_process_working_set();

    // 8. Native Win32 Event Pump (0% CPU when idle!)
    let mut running = true;
    unsafe {
        let mut msg = MSG::default();
        while running {
            if windows::Win32::UI::WindowsAndMessaging::GetMessageW(&mut msg, None, 0, 0).0 <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);

            // Drain any additional queued messages promptly
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                    running = false;
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            // Process Hotkey Events (`StartHold`, `LatchHandsFree`, `StopAndCommit`, `AbortCancel`, `SwapLanguage`)
            while let Ok(ev) = hk_rx.try_recv() {
                match ev {
                    DictationTriggerEvent::StartHold => {
                        let target = probe_foreground_window();
                        engine.send(EngineCommand::StartDictation {
                            latched_hands_free: false,
                            target,
                        });
                    }
                    DictationTriggerEvent::LatchHandsFree => {
                        let target = probe_foreground_window();
                        engine.send(EngineCommand::StartDictation {
                            latched_hands_free: true,
                            target,
                        });
                        engine.send(EngineCommand::PromoteHandsFree);
                    }
                    DictationTriggerEvent::StopAndCommit => {
                        engine.send(EngineCommand::StopAndCommit);
                    }
                    DictationTriggerEvent::AbortCancel => {
                        engine.send(EngineCommand::AbortCancel);
                    }
                    DictationTriggerEvent::SwapLanguage => {
                        std::mem::swap(&mut cfg.primary_language, &mut cfg.secondary_language);
                        let _ = cfg.save(&paths.config_file);
                        engine.send(EngineCommand::SwapPrimarySecondaryLanguage);
                    }
                }
            }

            // Process TX-48 `Alt + Drag` & `Alt + Click` events
            while let Ok(ui_ev) = ui_rx.try_recv() {
                match ui_ev {
                    OverlayUiEvent::DraggedTo { x, y } => {
                        cfg.overlay_anchor = OverlayAnchor::Custom;
                        cfg.custom_pos_x = Some(x);
                        cfg.custom_pos_y = Some(y);
                        let _ = cfg.save(&paths.config_file);
                        overlay_ctrl.update_anchor(OverlayAnchor::Custom, Some(x), Some(y));
                    }
                    OverlayUiEvent::AltClickedLanguageBadge => {
                        std::mem::swap(&mut cfg.primary_language, &mut cfg.secondary_language);
                        let _ = cfg.save(&paths.config_file);
                        engine.send(EngineCommand::SwapPrimarySecondaryLanguage);
                    }
                }
            }

            // Process System Tray Context Menu if requested
            if TRAY_CLICKED.swap(false, Ordering::AcqRel)
                && let Some(ref t) = tray
            {
                // Reload user edits to config.toml / dictionary.toml automatically whenever menu opens!
                cfg = AppConfig::load_or_create(&paths.config_file);
                dict = UserDictionary::load_or_create(&paths.dictionary_file);

                if let Some(action) = t.show_context_menu(&cfg, &paths.models_dir) {
                    match action {
                        TrayAction::SelectLanguage(code) => {
                            cfg.primary_language = code.to_string();
                            let _ = cfg.save(&paths.config_file);
                            engine.send(EngineCommand::SelectLanguage {
                                lang_code: code.to_string(),
                            });
                        }
                        TrayAction::SwapLanguages => {
                            std::mem::swap(&mut cfg.primary_language, &mut cfg.secondary_language);
                            let _ = cfg.save(&paths.config_file);
                            engine.send(EngineCommand::SwapPrimarySecondaryLanguage);
                        }
                        TrayAction::SetMemoryPolicy(policy) => {
                            cfg.memory_policy = policy;
                            let _ = cfg.save(&paths.config_file);
                            engine.send(EngineCommand::UpdateConfig {
                                config: cfg.clone(),
                                dictionary: dict.clone(),
                            });
                        }
                        TrayAction::ResetPosition(anchor) => {
                            cfg.overlay_anchor = anchor;
                            cfg.custom_pos_x = None;
                            cfg.custom_pos_y = None;
                            let _ = cfg.save(&paths.config_file);
                            overlay_ctrl.update_anchor(anchor, None, None);
                            let badge = find_language(&cfg.primary_language)
                                .unwrap_or_else(default_language)
                                .badge;
                            overlay_ctrl.flash_language_swap(badge);
                        }
                        TrayAction::OpenConfigFile => open_file_in_shell(&paths.config_file),
                        TrayAction::OpenDictionaryFile => {
                            open_file_in_shell(&paths.dictionary_file)
                        }
                        TrayAction::Quit => {
                            running = false;
                        }
                    }
                }
            }
        }

        let _ = KillTimer(host_hwnd, TIMER_POLL_EVENTS);
    }

    engine.send(EngineCommand::Shutdown);
    std::thread::sleep(Duration::from_millis(40));
}

fn create_message_host_window() -> Result<HWND, String> {
    unsafe {
        let hinstance = GetModuleHandleW(None).map_err(|e| e.to_string())?;
        let class_name = w!("TellHostMessageWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(host_wnd_proc),
            hInstance: hinstance.into(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        CreateWindowExW(
            Default::default(),
            class_name,
            w!("TellHost"),
            Default::default(),
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            None,
            hinstance,
            None,
        )
        .map_err(|e| format!("Host CreateWindowExW: {e}"))
    }
}

unsafe extern "system" fn host_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        match msg {
            WM_TRAYICON => {
                let ev = (lparam.0 & 0xFFFF) as u32;
                if ev == WM_RBUTTONUP || ev == WM_LBUTTONUP || ev == WM_CONTEXTMENU {
                    TRAY_CLICKED.store(true, Ordering::Release);
                }
                LRESULT(0)
            }
            WM_TIMER => LRESULT(0),
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }
}

fn open_file_in_shell(path: &Path) {
    let path_str = path.to_string_lossy();
    let wide: Vec<u16> = path_str.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}
