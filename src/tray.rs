use crate::config::{AppConfig, MemoryPolicy, OverlayAnchor};
use crate::models::catalog::LANGUAGES;
use crate::models::downloader::is_language_cached;
use std::path::Path;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreateIconIndirect, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos,
    HICON, ICONINFO, MF_CHECKED, MF_DISABLED, MF_GRAYED, MF_POPUP, MF_SEPARATOR, MF_STRING,
    MF_UNCHECKED, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TPM_RETURNCMD,
    TrackPopupMenu, WM_APP,
};
use windows::core::PCWSTR;

pub const WM_TRAYICON: u32 = WM_APP + 48;

const CMD_SWAP_LANG: usize = 1001;
const CMD_MEM_SMART: usize = 1010;
const CMD_MEM_ZERO: usize = 1011;
const CMD_MEM_WARM: usize = 1012;
const CMD_POS_BOTTOM_RIGHT: usize = 1020;
const CMD_POS_BOTTOM_CENTER: usize = 1021;
const CMD_OPEN_CONFIG: usize = 1030;
const CMD_OPEN_DICT: usize = 1031;
const CMD_QUIT: usize = 1099;
const CMD_LANG_BASE: usize = 2000;

#[derive(Debug, Clone)]
pub enum TrayAction {
    SelectLanguage(&'static str),
    SwapLanguages,
    SetMemoryPolicy(MemoryPolicy),
    ResetPosition(OverlayAnchor),
    OpenConfigFile,
    OpenDictionaryFile,
    Quit,
}

pub struct SystemTray {
    hwnd: HWND,
    icon: HICON,
}

impl SystemTray {
    pub fn new(hwnd: HWND, active_badge: &str) -> Result<Self, String> {
        let icon = create_tx48_tray_icon()?;
        let mut nid = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: WM_TRAYICON,
            hIcon: icon,
            ..Default::default()
        };
        write_tip(
            &mut nid.szTip,
            &format!("Tell TX-48 · {active_badge} (Ctrl+Win)"),
        );

        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &nid).as_bool() {
                let _ = DestroyIcon(icon);
                return Err("Shell_NotifyIconW(NIM_ADD) failed".to_string());
            }
        }
        Ok(Self { hwnd, icon })
    }

    pub fn show_context_menu(&self, cfg: &AppConfig, models_dir: &Path) -> Option<TrayAction> {
        unsafe {
            let menu = CreatePopupMenu().ok()?;

            let header = to_wide(&format!(
                "Tell TX-48 Obsidian · [{}]",
                cfg.hotkeys.activation
            ));
            let _ = AppendMenuW(
                menu,
                MF_STRING | MF_DISABLED | MF_GRAYED,
                0,
                PCWSTR(header.as_ptr()),
            );
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

            // Quick FR <-> EN swap
            let swap_label = to_wide(&format!(
                "Basculer {} ↔ {} ({})",
                cfg.primary_language.to_ascii_uppercase(),
                cfg.secondary_language.to_ascii_uppercase(),
                cfg.hotkeys.swap_language
            ));
            let _ = AppendMenuW(menu, MF_STRING, CMD_SWAP_LANG, PCWSTR(swap_label.as_ptr()));

            // 75 Languages Submenu grouped cleanly so the menu never overflows vertically!
            let lang_root = CreatePopupMenu().ok()?;
            let groups: &[(&str, std::ops::Range<usize>)] = &[
                ("Français, Anglais & Majeures (13)", 0..13),
                ("Europe du Nord, Centrale & Est (24)", 13..37),
                ("Moyen-Orient, Caucase & Asie Centrale (16)", 37..53),
                ("Asie du Sud, Sud-Est & Afrique (21)", 53..LANGUAGES.len()),
            ];

            for (group_title, range) in groups {
                if let Ok(sub) = CreatePopupMenu() {
                    for idx in range.clone() {
                        let entry = &LANGUAGES[idx];
                        let cached = is_language_cached(models_dir, entry);
                        let is_active = cfg.primary_language.eq_ignore_ascii_case(entry.code);
                        let status_tag = if cached { "prêt" } else { "télécharger" };
                        let item_str = format!(
                            "{} [{}] — {} (~{} Mo, {})",
                            entry.display_name,
                            entry.badge,
                            entry.pack_id,
                            entry.approx_mb,
                            status_tag
                        );
                        let item_w = to_wide(&item_str);
                        let flags = if is_active {
                            MF_STRING | MF_CHECKED
                        } else {
                            MF_STRING | MF_UNCHECKED
                        };
                        let _ =
                            AppendMenuW(sub, flags, CMD_LANG_BASE + idx, PCWSTR(item_w.as_ptr()));
                    }
                    let gt_w = to_wide(group_title);
                    let _ = AppendMenuW(lang_root, MF_POPUP, sub.0 as usize, PCWSTR(gt_w.as_ptr()));
                }
            }

            let lang_menu_title = to_wide("Langue de dictée (75 langues TinyASR)");
            let _ = AppendMenuW(
                menu,
                MF_POPUP,
                lang_root.0 as usize,
                PCWSTR(lang_menu_title.as_ptr()),
            );

            // Memory Policy Submenu
            if let Ok(mem_menu) = CreatePopupMenu() {
                let items = [
                    (
                        CMD_MEM_SMART,
                        MemoryPolicy::Smart,
                        "Smart Hibernation — ~5 Mo RAM après 3 min (Recommandé)",
                    ),
                    (
                        CMD_MEM_ZERO,
                        MemoryPolicy::ZeroRam,
                        "Zéro-RAM Strict — libère immédiatement après chaque dictée",
                    ),
                    (
                        CMD_MEM_WARM,
                        MemoryPolicy::AlwaysWarm,
                        "Toujours Chaud — garde le pack actif en mémoire (~100 Mo)",
                    ),
                ];
                for (id, pol, label) in items {
                    let w = to_wide(label);
                    let flags = if cfg.memory_policy == pol {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING | MF_UNCHECKED
                    };
                    let _ = AppendMenuW(mem_menu, flags, id, PCWSTR(w.as_ptr()));
                }
                let mem_title = to_wide("Gestion RAM & Hibernation");
                let _ = AppendMenuW(
                    menu,
                    MF_POPUP,
                    mem_menu.0 as usize,
                    PCWSTR(mem_title.as_ptr()),
                );
            }

            // Position Submenu
            if let Ok(pos_menu) = CreatePopupMenu() {
                let br = to_wide("Bas-Droite de l'écran actif (Alt+Glisser pour ajuster)");
                let bc = to_wide("Bas-Centre de l'écran actif");
                let _ = AppendMenuW(
                    pos_menu,
                    if cfg.overlay_anchor == OverlayAnchor::BottomRight {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING
                    },
                    CMD_POS_BOTTOM_RIGHT,
                    PCWSTR(br.as_ptr()),
                );
                let _ = AppendMenuW(
                    pos_menu,
                    if cfg.overlay_anchor == OverlayAnchor::BottomCenter {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING
                    },
                    CMD_POS_BOTTOM_CENTER,
                    PCWSTR(bc.as_ptr()),
                );
                let pos_title = to_wide("Position du module TX-48");
                let _ = AppendMenuW(
                    menu,
                    MF_POPUP,
                    pos_menu.0 as usize,
                    PCWSTR(pos_title.as_ptr()),
                );
            }

            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());

            let cfg_w = to_wide("Ouvrir config.toml");
            let dict_w = to_wide("Ouvrir dictionary.toml (glossaire perso)");
            let quit_w = to_wide("Quitter Tell");
            let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN_CONFIG, PCWSTR(cfg_w.as_ptr()));
            let _ = AppendMenuW(menu, MF_STRING, CMD_OPEN_DICT, PCWSTR(dict_w.as_ptr()));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, CMD_QUIT, PCWSTR(quit_w.as_ptr()));

            let mut pt = POINT::default();
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(self.hwnd);

            let cmd = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
                pt.x,
                pt.y,
                0,
                self.hwnd,
                None,
            )
            .0 as usize;

            let _ = DestroyMenu(menu);

            match cmd {
                0 => None,
                CMD_SWAP_LANG => Some(TrayAction::SwapLanguages),
                CMD_MEM_SMART => Some(TrayAction::SetMemoryPolicy(MemoryPolicy::Smart)),
                CMD_MEM_ZERO => Some(TrayAction::SetMemoryPolicy(MemoryPolicy::ZeroRam)),
                CMD_MEM_WARM => Some(TrayAction::SetMemoryPolicy(MemoryPolicy::AlwaysWarm)),
                CMD_POS_BOTTOM_RIGHT => Some(TrayAction::ResetPosition(OverlayAnchor::BottomRight)),
                CMD_POS_BOTTOM_CENTER => {
                    Some(TrayAction::ResetPosition(OverlayAnchor::BottomCenter))
                }
                CMD_OPEN_CONFIG => Some(TrayAction::OpenConfigFile),
                CMD_OPEN_DICT => Some(TrayAction::OpenDictionaryFile),
                CMD_QUIT => Some(TrayAction::Quit),
                id if id >= CMD_LANG_BASE && (id - CMD_LANG_BASE) < LANGUAGES.len() => Some(
                    TrayAction::SelectLanguage(LANGUAGES[id - CMD_LANG_BASE].code),
                ),
                _ => None,
            }
        }
    }
}

impl Drop for SystemTray {
    fn drop(&mut self) {
        unsafe {
            let nid = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.hwnd,
                uID: 1,
                ..Default::default()
            };
            let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
            if !self.icon.0.is_null() {
                let _ = DestroyIcon(self.icon);
            }
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn write_tip(dst: &mut [u16; 128], text: &str) {
    for (slot, code) in dst.iter_mut().take(127).zip(text.encode_utf16()) {
        *slot = code;
    }
}

/// Generates a crisp 16×16 32-bpp BGRA hardware TX-48 Obsidian icon (`#131416` square + `#FF3B00` REC pixel + white matrix bars)
/// entirely in memory so no external `.ico` file dependency can ever fail.
fn create_tx48_tray_icon() -> Result<HICON, String> {
    let w = 16usize;
    let h = 16usize;
    let mut bgra = vec![0u32; w * h];

    for y in 1..15 {
        for x in 1..15 {
            let is_border = x == 1 || x == 14 || y == 1 || y == 14;
            let color = if is_border {
                0xFF28_2A30 // Machined anodized rim
            } else if (3..=5).contains(&x) && (3..=5).contains(&y) {
                0xFFFF_3B00 // Signal Vermilion #FF3B00 REC LED!
            } else if (x == 4 || x == 7 || x == 10 || x == 12) && y >= (7 + (x % 3)) && y <= 12 {
                0xFFF4_F3EF // Crisp OLED spectrum bars
            } else {
                0xFF13_1416 // Obsidian chassis
            };
            bgra[y * w + x] = color;
        }
    }

    let mask_bytes = [0u8; 32];
    unsafe {
        let hbm_color = CreateBitmap(w as i32, h as i32, 1, 32, Some(bgra.as_ptr().cast()));
        let hbm_mask = CreateBitmap(w as i32, h as i32, 1, 1, Some(mask_bytes.as_ptr().cast()));
        let info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let icon = CreateIconIndirect(&info).map_err(|e| format!("CreateIconIndirect: {e}"));
        let _ = DeleteObject(hbm_color);
        let _ = DeleteObject(hbm_mask);
        icon
    }
}
