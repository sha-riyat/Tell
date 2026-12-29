use crate::context::window_probe::AppProfile;

pub const MATRIX_COLS: usize = 14;
pub const MATRIX_ROWS: usize = 9;
pub const PEAK_HOLD_SECS: f32 = 0.220;
pub const PEAK_GRAVITY_CELLS_PER_SEC: f32 = 17.5;

/// Hardware lifecycle phase rendered by the TX-48 Obsidian CNC micro-instrument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tx48Phase {
    /// Overlay hidden, render loop completely suspended at 0% CPU/GPU.
    Hidden,
    /// `0..90ms` top-to-bottom 1px scanline boot wipe + `#FF3B00` origin ping.
    Boot,
    /// Active live dictation (1-bit quantized spectrum + `#FF3B00` peak-hold gravity).
    Speaking,
    /// Silence > 350ms: TX-6 `AUTO` dotted perimeter box + `#FFB800` `||` pause glyph; timer freezes.
    VadArmed,
    /// Second-pass `beam=4` refinement (`#00A8FF` cyan horizontal sweep gauge).
    DecodingB4,
    /// `180ms` commit confirmation: 1-frame negative polarity flash -> `#00E070` `✓` + `+NW` badge.
    Committing { word_count: usize },
    /// `140ms` abort (`Esc`): `#FF3B00` `×` strike -> CRT horizontal line collapse.
    Cancelling,
    /// First-run Hugging Face pack download progress (`0..=100%`) directly on the TX-48 matrix.
    Downloading { percent: u8 },
}

/// Exact color role of an individual pixel cell in the `14×9` recessed OLED well.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellPixel {
    DimGrid,
    CoolWhite,
    DitherWhite,
    SignalVermilion,
    AmberVad,
    DecodeCyan,
    EmeraldCommit,
    EmeraldInvertBg,
}

#[derive(Debug, Clone)]
pub struct Tx48State {
    pub phase: Tx48Phase,
    pub phase_elapsed: f32,
    pub active_speech_secs: f32,
    pub locked_hands_free: bool,
    pub lang_badge: String,
    pub app_profile: AppProfile,
    pub col_heights: [f32; MATRIX_COLS],
    pub peak_row: [f32; MATRIX_COLS],
    pub peak_hold_timer: [f32; MATRIX_COLS],
    dither_tick: u32,
}

impl Default for Tx48State {
    fn default() -> Self {
        Self {
            phase: Tx48Phase::Hidden,
            phase_elapsed: 0.0,
            active_speech_secs: 0.0,
            locked_hands_free: false,
            lang_badge: "FR".to_string(),
            app_profile: AppProfile::Text,
            col_heights: [1.0; MATRIX_COLS],
            peak_row: [0.0; MATRIX_COLS],
            peak_hold_timer: [0.0; MATRIX_COLS],
            dither_tick: 0,
        }
    }
}

impl Tx48State {
    pub fn start_session(&mut self, lang_badge: &str, profile: AppProfile, locked: bool) {
        self.phase = Tx48Phase::Boot;
        self.phase_elapsed = 0.0;
        self.active_speech_secs = 0.0;
        self.locked_hands_free = locked;
        self.lang_badge = lang_badge.to_ascii_uppercase();
        self.app_profile = profile;
        self.col_heights = [1.0; MATRIX_COLS];
        self.peak_row = [0.0; MATRIX_COLS];
        self.peak_hold_timer = [0.0; MATRIX_COLS];
    }

    pub fn set_phase(&mut self, next: Tx48Phase) {
        if self.phase != next {
            self.phase = next;
            self.phase_elapsed = 0.0;
        }
    }

    /// Advances TX-48 hardware physics by `dt` seconds with live 14-band normalized energies `[0.0..1.0]`.
    /// Returns `true` while the overlay should remain visible and keep VSync ticking.
    pub fn step(&mut self, dt: f32, spectrum_14: &[f32; MATRIX_COLS]) -> bool {
        let dt = dt.clamp(0.0, 0.25);
        self.phase_elapsed += dt;
        self.dither_tick = self.dither_tick.wrapping_add(1);

        match self.phase {
            Tx48Phase::Hidden => return false,
            Tx48Phase::Boot => {
                if self.phase_elapsed >= 0.090 {
                    self.phase = Tx48Phase::Speaking;
                    self.phase_elapsed = 0.0;
                }
            }
            Tx48Phase::Speaking => {
                self.active_speech_secs = (self.active_speech_secs + dt).min(5999.9);
                let attack_k = 1.0 - (-dt * 26.0).exp();
                let release_k = 1.0 - (-dt * 12.0).exp();
                for c in 0..MATRIX_COLS {
                    let target = 1.0 + spectrum_14[c].clamp(0.0, 1.0) * (MATRIX_ROWS as f32 - 1.0);
                    let k = if target > self.col_heights[c] {
                        attack_k
                    } else {
                        release_k
                    };
                    self.col_heights[c] += (target - self.col_heights[c]) * k;

                    if self.col_heights[c] >= self.peak_row[c] {
                        self.peak_row[c] = self.col_heights[c];
                        self.peak_hold_timer[c] = PEAK_HOLD_SECS;
                    } else if self.peak_hold_timer[c] > 0.0 {
                        self.peak_hold_timer[c] = (self.peak_hold_timer[c] - dt).max(0.0);
                    } else {
                        // Quadratic acceleration feeling via steady hardware gravity step
                        let drop = PEAK_GRAVITY_CELLS_PER_SEC * dt;
                        self.peak_row[c] = (self.peak_row[c] - drop).max(0.0);
                    }
                }
            }
            Tx48Phase::VadArmed => {
                // Timer intentionally stays frozen on last spoken tenth of a second!
                for c in 0..MATRIX_COLS {
                    self.col_heights[c] = 1.0 + (self.col_heights[c] - 1.0) * (-dt * 18.0).exp();
                    self.peak_row[c] = (self.peak_row[c] - PEAK_GRAVITY_CELLS_PER_SEC * dt).max(0.0);
                }
            }
            Tx48Phase::DecodingB4 | Tx48Phase::Downloading { .. } => {}
            Tx48Phase::Committing { .. } => {
                if self.phase_elapsed >= 0.180 {
                    self.phase = Tx48Phase::Hidden;
                    return false;
                }
            }
            Tx48Phase::Cancelling => {
                if self.phase_elapsed >= 0.150 {
                    self.phase = Tx48Phase::Hidden;
                    return false;
                }
            }
        }
        true
    }

    /// Evaluates the exact pixel state at `(col, row)` where `row = 0` is top and `row = 8` is bottom.
    pub fn sample_cell(&self, col: usize, row: usize) -> CellPixel {
        match self.phase {
            Tx48Phase::Hidden => CellPixel::DimGrid,
            Tx48Phase::Boot => {
                let scan_row = ((self.phase_elapsed / 0.090) * MATRIX_ROWS as f32).floor() as usize;
                if row == scan_row.min(MATRIX_ROWS - 1) {
                    if col == 0 {
                        CellPixel::SignalVermilion
                    } else {
                        CellPixel::CoolWhite
                    }
                } else {
                    CellPixel::DimGrid
                }
            }
            Tx48Phase::Speaking => {
                let inv_r = MATRIX_ROWS - 1 - row;
                let active_h = (self.col_heights[col].round() as usize).clamp(1, MATRIX_ROWS);
                let p_row = (self.peak_row[col].floor() as usize).min(MATRIX_ROWS - 1);

                if inv_r == p_row && p_row > 1 {
                    CellPixel::SignalVermilion
                } else if inv_r < active_h {
                    let is_tail = inv_r + 1 == active_h && active_h > 3;
                    if is_tail && ((col as u32 + self.dither_tick / 2) % 2 == 0) {
                        CellPixel::DitherWhite
                    } else {
                        CellPixel::CoolWhite
                    }
                } else {
                    CellPixel::DimGrid
                }
            }
            Tx48Phase::VadArmed => {
                let is_border = (row == 0
                    || row == MATRIX_ROWS - 1
                    || col == 0
                    || col == MATRIX_COLS - 1)
                    && ((row + col) % 2 == 0);
                let mid = MATRIX_COLS / 2;
                let is_pause_bar =
                    (col == mid - 2 || col == mid + 1) && (2..=MATRIX_ROWS - 3).contains(&row);
                if is_pause_bar {
                    CellPixel::AmberVad
                } else if is_border {
                    CellPixel::DitherWhite
                } else {
                    CellPixel::DimGrid
                }
            }
            Tx48Phase::DecodingB4 => {
                let lead = (self.phase_elapsed * 26.0) % (MATRIX_COLS as f32);
                let mid_r = MATRIX_ROWS / 2;
                let dist = (col as f32 - lead).abs();
                if row.abs_diff(mid_r) <= 1 && dist < 3.0 {
                    if dist < 0.9 {
                        CellPixel::CoolWhite
                    } else {
                        CellPixel::DecodeCyan
                    }
                } else if row == mid_r {
                    CellPixel::DitherWhite
                } else {
                    CellPixel::DimGrid
                }
            }
            Tx48Phase::Committing { .. } => {
                // First 28ms: crisp negative-polarity emerald flash
                if self.phase_elapsed < 0.028 {
                    return CellPixel::EmeraldInvertBg;
                }
                const CHECK_GLYPH: &[(usize, usize)] = &[
                    (3, 5),
                    (4, 6),
                    (5, 7),
                    (6, 6),
                    (7, 5),
                    (8, 4),
                    (9, 3),
                    (10, 2),
                ];
                if CHECK_GLYPH.contains(&(col, row)) {
                    CellPixel::EmeraldCommit
                } else {
                    CellPixel::DimGrid
                }
            }
            Tx48Phase::Cancelling => {
                let p = (self.phase_elapsed / 0.150).clamp(0.0, 1.0);
                let mid_r = MATRIX_ROWS / 2;
                let mid_c = MATRIX_COLS / 2;
                if p < 0.45 {
                    let dc = col.abs_diff(mid_c);
                    let dr = row.abs_diff(mid_r);
                    if dc == dr && dr <= 3 {
                        return CellPixel::SignalVermilion;
                    }
                } else if row == mid_r {
                    let half_span = ((1.0 - p) * MATRIX_COLS as f32) as usize;
                    if col.abs_diff(mid_c) <= half_span {
                        return CellPixel::CoolWhite;
                    }
                }
                CellPixel::DimGrid
            }
            Tx48Phase::Downloading { percent } => {
                let filled_cols =
                    ((percent.min(100) as usize * MATRIX_COLS) / 100).clamp(0, MATRIX_COLS);
                if (3..=5).contains(&row) && col < filled_cols {
                    CellPixel::DecodeCyan
                } else {
                    CellPixel::DimGrid
                }
            }
        }
    }

    pub fn status_label(&self) -> &'static str {
        match self.phase {
            Tx48Phase::Hidden | Tx48Phase::Boot | Tx48Phase::Speaking => "REC",
            Tx48Phase::VadArmed => "VAD",
            Tx48Phase::DecodingB4 => "DEC",
            Tx48Phase::Committing { .. } => "INJ ↵",
            Tx48Phase::Cancelling => "CLR",
            Tx48Phase::Downloading { .. } => "SYNC",
        }
    }

    pub fn formatted_timer(&self) -> String {
        let mins = (self.active_speech_secs / 60.0).floor() as u32;
        let secs = self.active_speech_secs % 60.0;
        format!("{mins:02}:{secs:04.1}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_hold_latches_for_220ms_then_falls_and_vad_freezes_timer() {
        let mut st = Tx48State::default();
        st.start_session("fr", AppProfile::Code, false);
        assert_eq!(st.phase, Tx48Phase::Boot);

        // Complete 90ms boot scanline
        let silence = [0.0; MATRIX_COLS];
        assert!(st.step(0.095, &silence));
        assert_eq!(st.phase, Tx48Phase::Speaking);

        // Inject high speech burst on column 4
        let mut burst = [0.0; MATRIX_COLS];
        burst[4] = 1.0;
        st.step(0.050, &burst);
        let latched_peak = st.peak_row[4];
        assert!(latched_peak > 4.0);

        // Drop signal to 0 for 150ms (< 220ms hold): peak_row must stay latched!
        st.step(0.100, &silence);
        st.step(0.050, &silence);
        assert!((st.peak_row[4] - latched_peak).abs() < 1e-4);

        // Advance past 220ms hold: gravity must now pull peak_row downward
        st.step(0.100, &silence);
        st.step(0.100, &silence);
        assert!(st.peak_row[4] < latched_peak);

        // Enter VAD pause: timer must freeze strictly
        let frozen_t = st.active_speech_secs;
        st.set_phase(Tx48Phase::VadArmed);
        st.step(0.500, &silence);
        assert!((st.active_speech_secs - frozen_t).abs() < 1e-5);
    }

    #[test]
    fn commit_and_cancel_auto_hide_after_completion() {
        let mut st = Tx48State::default();
        st.start_session("fr", AppProfile::Text, true);
        st.set_phase(Tx48Phase::Committing { word_count: 14 });
        assert!(st.step(0.016, &[0.0; MATRIX_COLS]));
        assert_eq!(st.sample_cell(0, 0), CellPixel::EmeraldInvertBg);
        assert!(!st.step(0.100, &[0.0; MATRIX_COLS]) || !st.step(0.120, &[0.0; MATRIX_COLS]));
        assert_eq!(st.phase, Tx48Phase::Hidden);
    }
}
