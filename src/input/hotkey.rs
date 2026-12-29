use std::sync::OnceLock;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_CONTROL, VK_ESCAPE, VK_F8, VK_F9, VK_L, VK_LCONTROL, VK_LWIN, VK_RCONTROL, VK_RWIN,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HHOOK, KBDLLHOOKSTRUCT, SetWindowsHookExW, UnhookWindowsHookEx,
    WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DictationTriggerEvent {
    /// Start Push-to-Talk (`[PTT]`, transitions to `[LCK]` if double-tapped).
    StartHold,
    /// Promote or start in Hands-Free Locked mode (`[LCK]`).
    LatchHandsFree,
    /// Stop active dictation and commit remaining words immediately.
    StopAndCommit,
    /// Abort active dictation (`Esc`) without injecting text.
    AbortCancel,
    /// Hot-swap primary and secondary language (`Ctrl + Win + L`).
    SwapLanguage,
}

/// Pure, deterministic "Hold & Latch" state machine testable completely independently of Win32 hooks.
#[derive(Debug)]
pub struct HoldLatchMachine {
    hold_threshold: Duration,
    double_tap_window: Duration,
    chord_down: bool,
    press_started_at: Option<Instant>,
    last_short_tap_at: Option<Instant>,
    active_recording: bool,
    latched_hands_free: bool,
    stop_on_release: bool,
}

impl HoldLatchMachine {
    pub fn new(hold_threshold_ms: u64, double_tap_ms: u64) -> Self {
        Self {
            hold_threshold: Duration::from_millis(hold_threshold_ms),
            double_tap_window: Duration::from_millis(double_tap_ms),
            chord_down: false,
            press_started_at: None,
            last_short_tap_at: None,
            active_recording: false,
            latched_hands_free: false,
            stop_on_release: false,
        }
    }

    #[cfg(test)]
    pub fn is_active(&self) -> bool {
        self.active_recording
    }

    #[cfg(test)]
    pub fn is_latched(&self) -> bool {
        self.latched_hands_free
    }

    /// Force external reset (e.g. when session completes or errors).
    pub fn notify_session_closed(&mut self) {
        self.active_recording = false;
        self.latched_hands_free = false;
        self.stop_on_release = false;
    }

    pub fn on_chord_pressed(&mut self, now: Instant) -> Option<DictationTriggerEvent> {
        if self.chord_down {
            return None;
        }
        self.chord_down = true;
        self.press_started_at = Some(now);

        // Case 1: Already latched in Hands-Free -> tapping chord stops and commits cleanly!
        if self.active_recording && self.latched_hands_free {
            self.stop_on_release = true;
            return None;
        }

        // Case 2: Second tap within `double_tap_window` -> latch Hands-Free `[LCK]`!
        if let Some(prev_tap) = self.last_short_tap_at
            && now.saturating_duration_since(prev_tap) <= self.double_tap_window
        {
            self.last_short_tap_at = None;
            self.active_recording = true;
            self.latched_hands_free = true;
            self.stop_on_release = false;
            return Some(DictationTriggerEvent::LatchHandsFree);
        }

        // Case 3: Fresh press -> immediately start pre-roll & Push-to-Talk (`[PTT]`)!
        self.active_recording = true;
        self.latched_hands_free = false;
        self.stop_on_release = false;
        Some(DictationTriggerEvent::StartHold)
    }

    pub fn on_chord_released(&mut self, now: Instant) -> Option<DictationTriggerEvent> {
        if !self.chord_down {
            return None;
        }
        self.chord_down = false;
        let held_dur = self
            .press_started_at
            .map(|t| now.saturating_duration_since(t))
            .unwrap_or_default();
        self.press_started_at = None;

        if self.stop_on_release {
            self.stop_on_release = false;
            self.active_recording = false;
            self.latched_hands_free = false;
            return Some(DictationTriggerEvent::StopAndCommit);
        }

        if self.latched_hands_free {
            // Stay recording in Hands-Free mode after second tap release!
            return None;
        }

        if held_dur >= self.hold_threshold {
            // Standard Push-to-Talk hold finished -> commit!
            self.active_recording = false;
            self.last_short_tap_at = None;
            return Some(DictationTriggerEvent::StopAndCommit);
        }

        // Short tap (< hold_threshold): record timestamp for potential double-tap Latch,
        // and gracefully cancel/close the transient empty pre-roll if no speech happened yet.
        self.last_short_tap_at = Some(now);
        self.active_recording = false;
        Some(DictationTriggerEvent::AbortCancel)
    }

    pub fn on_escape_pressed(&mut self) -> Option<DictationTriggerEvent> {
        if self.active_recording {
            self.active_recording = false;
            self.latched_hands_free = false;
            self.stop_on_release = false;
            self.last_short_tap_at = None;
            Some(DictationTriggerEvent::AbortCancel)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActivationBinding {
    CtrlWin,
    RightCtrl,
    F8,
    F9,
}

impl ActivationBinding {
    fn parse(raw: &str) -> Self {
        let norm = raw.trim().to_ascii_lowercase().replace(' ', "");
        match norm.as_str() {
            "rightctrl" | "rctrl" | "ctrldroit" => Self::RightCtrl,
            "f8" => Self::F8,
            "f9" => Self::F9,
            _ => Self::CtrlWin,
        }
    }
}

struct HookContext {
    binding: ActivationBinding,
    ctrl_down: bool,
    rctrl_down: bool,
    win_down: bool,
    f8_down: bool,
    f9_down: bool,
    machine: HoldLatchMachine,
    tx: Sender<DictationTriggerEvent>,
}

static HOOK_STATE: OnceLock<std::sync::Mutex<HookContext>> = OnceLock::new();

pub struct GlobalKeyboardHook {
    hhook: HHOOK,
}

impl GlobalKeyboardHook {
    pub fn install(
        activation: &str,
        hold_ms: u64,
        double_tap_ms: u64,
        tx: Sender<DictationTriggerEvent>,
    ) -> Result<Self, String> {
        let _ = HOOK_STATE.set(std::sync::Mutex::new(HookContext {
            binding: ActivationBinding::parse(activation),
            ctrl_down: false,
            rctrl_down: false,
            win_down: false,
            f8_down: false,
            f9_down: false,
            machine: HoldLatchMachine::new(hold_ms, double_tap_ms),
            tx,
        }));

        let hhook = unsafe {
            SetWindowsHookExW(WH_KEYBOARD_LL, Some(low_level_kbd_proc), None, 0)
                .map_err(|e| format!("SetWindowsHookExW failed: {e}"))?
        };
        Ok(Self { hhook })
    }

    pub fn reset_active_session() {
        if let Some(lock) = HOOK_STATE.get()
            && let Ok(mut ctx) = lock.lock()
        {
            ctx.machine.notify_session_closed();
        }
    }
}

impl Drop for GlobalKeyboardHook {
    fn drop(&mut self) {
        if !self.hhook.0.is_null() {
            unsafe {
                let _ = UnhookWindowsHookEx(self.hhook);
            }
        }
    }
}

unsafe extern "system" fn low_level_kbd_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 && lparam.0 != 0 {
        let kb = unsafe { *(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let is_down = msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN;
        let is_up = msg == WM_KEYUP || msg == WM_SYSKEYUP;

        // Ignore synthetic keystrokes injected by Tell's own SendInput (`LLKHF_INJECTED == 0x10`)
        let is_injected = (kb.flags.0 & 0x10) != 0;

        if !is_injected
            && (is_down || is_up)
            && let Some(mutex) = HOOK_STATE.get()
            && let Ok(mut ctx) = mutex.lock()
        {
            let vk = kb.vkCode as u16;
            match vk {
                x if x == VK_LCONTROL.0 || x == VK_CONTROL.0 => ctx.ctrl_down = is_down,
                x if x == VK_RCONTROL.0 => {
                    ctx.rctrl_down = is_down;
                    ctx.ctrl_down = is_down;
                }
                x if x == VK_LWIN.0 || x == VK_RWIN.0 => ctx.win_down = is_down,
                x if x == VK_F8.0 => ctx.f8_down = is_down,
                x if x == VK_F9.0 => ctx.f9_down = is_down,
                _ => {}
            }

            // `Ctrl + Win + L` language hot-swap
            if is_down && vk == VK_L.0 && (ctx.ctrl_down || ctx.rctrl_down) && ctx.win_down {
                let _ = ctx.tx.send(DictationTriggerEvent::SwapLanguage);
                return LRESULT(1);
            }

            // `Esc` during active dictation -> swallow key so target IDE modal doesn't close, and abort dictation!
            if is_down
                && vk == VK_ESCAPE.0
                && let Some(ev) = ctx.machine.on_escape_pressed()
            {
                let _ = ctx.tx.send(ev);
                return LRESULT(1);
            }

            let chord_active = match ctx.binding {
                ActivationBinding::CtrlWin => (ctx.ctrl_down || ctx.rctrl_down) && ctx.win_down,
                ActivationBinding::RightCtrl => ctx.rctrl_down,
                ActivationBinding::F8 => ctx.f8_down,
                ActivationBinding::F9 => ctx.f9_down,
            };

            let now = Instant::now();
            let ev = if chord_active {
                ctx.machine.on_chord_pressed(now)
            } else {
                ctx.machine.on_chord_released(now)
            };

            if let Some(trigger) = ev {
                let _ = ctx.tx.send(trigger);
            }
        }
    }

    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hold_triggers_ptt_and_commits_on_release() {
        let mut m = HoldLatchMachine::new(220, 270);
        let t0 = Instant::now();
        assert_eq!(
            m.on_chord_pressed(t0),
            Some(DictationTriggerEvent::StartHold)
        );
        assert!(m.is_active());
        assert!(!m.is_latched());

        // Hold for 600ms -> release commits!
        assert_eq!(
            m.on_chord_released(t0 + Duration::from_millis(600)),
            Some(DictationTriggerEvent::StopAndCommit)
        );
        assert!(!m.is_active());
    }

    #[test]
    fn double_tap_latches_hands_free_and_next_tap_stops() {
        let mut m = HoldLatchMachine::new(220, 270);
        let t0 = Instant::now();

        // Tap 1 (80ms)
        assert_eq!(
            m.on_chord_pressed(t0),
            Some(DictationTriggerEvent::StartHold)
        );
        assert_eq!(
            m.on_chord_released(t0 + Duration::from_millis(80)),
            Some(DictationTriggerEvent::AbortCancel)
        );

        // Tap 2 (120ms later) -> latches Hands-Free [LCK]!
        let t2 = t0 + Duration::from_millis(190);
        assert_eq!(
            m.on_chord_pressed(t2),
            Some(DictationTriggerEvent::LatchHandsFree)
        );
        assert_eq!(m.on_chord_released(t2 + Duration::from_millis(70)), None);
        assert!(m.is_active());
        assert!(m.is_latched());

        // Tap 3 (5 seconds later) -> stops and commits!
        let t3 = t2 + Duration::from_secs(5);
        assert_eq!(m.on_chord_pressed(t3), None);
        assert_eq!(
            m.on_chord_released(t3 + Duration::from_millis(60)),
            Some(DictationTriggerEvent::StopAndCommit)
        );
        assert!(!m.is_active());
        assert!(!m.is_latched());
    }

    #[test]
    fn escape_aborts_any_active_mode() {
        let mut m = HoldLatchMachine::new(220, 270);
        let t0 = Instant::now();
        m.on_chord_pressed(t0);
        assert_eq!(
            m.on_escape_pressed(),
            Some(DictationTriggerEvent::AbortCancel)
        );
        assert!(!m.is_active());
    }
}
