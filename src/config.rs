use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// Memory lifecycle policy for TinyASR model weights.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemoryPolicy {
    /// Keep warm during active bursts; release weights & trim OS working set after `hibernation_timeout_secs`.
    Smart,
    /// Unload weights immediately after every dictation session (~5 MiB constant idle RAM).
    ZeroRam,
    /// Keep active language pack resident in RAM permanently for 0 ms disk reload.
    AlwaysWarm,
}

impl Default for MemoryPolicy {
    fn default() -> Self {
        Self::Smart
    }
}

/// Default anchor corner when no custom coordinates have been dragged by the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverlayAnchor {
    BottomRight,
    BottomCenter,
    Custom,
}

impl Default for OverlayAnchor {
    fn default() -> Self {
        Self::BottomRight
    }
}

/// Global hotkey trigger chord configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyConfig {
    /// Primary activation chord: "Ctrl+Win", "RightCtrl", "F8", "Ctrl+Space", etc.
    pub activation: String,
    /// Quick language hot-swap chord between `primary_language` and `secondary_language`.
    pub swap_language: String,
    /// Minimum hold duration (ms) to treat a press as Push-to-Talk rather than a tap.
    pub hold_threshold_ms: u64,
    /// Maximum interval (ms) between two taps to latch Hands-Free continuous mode (`[LCK]`).
    pub double_tap_ms: u64,
}

impl Default for HotkeyConfig {
    fn default() -> Self {
        Self {
            activation: "Ctrl+Win".to_string(),
            swap_language: "Ctrl+Win+L".to_string(),
            hold_threshold_ms: 220,
            double_tap_ms: 270,
        }
    }
}

/// Persistent user settings stored in `%APPDATA%\Tell\config.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub primary_language: String,
    pub secondary_language: String,
    pub memory_policy: MemoryPolicy,
    pub hibernation_timeout_secs: u64,
    pub overlay_anchor: OverlayAnchor,
    pub custom_pos_x: Option<i32>,
    pub custom_pos_y: Option<i32>,
    /// Silent by default (`false`). When `true`, plays a dry 4ms hardware tactile micro-click.
    pub sound_feedback: bool,
    /// Prune French/English hesitation fillers ("euh", "hum", immediate word stutters).
    pub remove_disfluencies: bool,
    /// Apply clean French punctuation spacing in prose apps (automatically disabled in IDEs/Terminals).
    pub smart_french_typography: bool,
    /// Enable `tinypar` automatic paragraph segmentation on long dictations (> 300 chars) in prose apps.
    pub auto_paragraphs: bool,
    /// Number of CPU threads for TinyASR INT4 SIMD inference (2-4 optimal on desktop).
    pub inference_threads: usize,
    pub hotkeys: HotkeyConfig,
    /// Voice command / phrase replacements (case-insensitive trigger -> injected replacement).
    pub snippets: BTreeMap<String, String>,
}

impl Default for AppConfig {
    fn default() -> Self {
        let mut snippets = BTreeMap::new();
        snippets.insert("à la ligne".to_string(), "\n".to_string());
        snippets.insert("nouvelle ligne".to_string(), "\n".to_string());
        snippets.insert("nouveau paragraphe".to_string(), "\n\n".to_string());

        Self {
            primary_language: "fr".to_string(),
            secondary_language: "en".to_string(),
            memory_policy: MemoryPolicy::Smart,
            hibernation_timeout_secs: 180,
            overlay_anchor: OverlayAnchor::BottomRight,
            custom_pos_x: None,
            custom_pos_y: None,
            sound_feedback: false,
            remove_disfluencies: true,
            smart_french_typography: true,
            auto_paragraphs: true,
            inference_threads: 4,
            hotkeys: HotkeyConfig::default(),
            snippets,
        }
    }
}

/// Custom vocabulary & `ContextGraph` biasing phrases stored in `%APPDATA%\Tell\dictionary.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct UserDictionary {
    /// Always-active custom names, brands, acronyms, and personal jargon.
    pub global_terms: Vec<String>,
    /// Extra developer & English technical terms activated automatically when an IDE or Terminal is focused (`CODE`).
    pub code_terms: Vec<String>,
}

impl Default for UserDictionary {
    fn default() -> Self {
        Self {
            global_terms: vec![
                "TinyASR".to_string(),
                "Telegram".to_string(),
                "GitHub".to_string(),
                "Windows".to_string(),
                "Markdown".to_string(),
            ],
            code_terms: vec![
                "Rust".to_string(),
                "Cargo".to_string(),
                "commit".to_string(),
                "branch".to_string(),
                "merge".to_string(),
                "pull request".to_string(),
                "refactor".to_string(),
                "async".to_string(),
                "struct".to_string(),
                "trait".to_string(),
                "shader".to_string(),
                "DirectComposition".to_string(),
                "Direct2D".to_string(),
                "WASAPI".to_string(),
                "localhost".to_string(),
                "TypeScript".to_string(),
                "Python".to_string(),
            ],
        }
    }
}

pub struct AppPaths {
    pub config_dir: PathBuf,
    pub config_file: PathBuf,
    pub dictionary_file: PathBuf,
    pub models_dir: PathBuf,
}

impl AppPaths {
    pub fn resolve() -> Self {
        let appdata = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        let local_appdata = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| appdata.clone());

        let config_dir = appdata.join("Tell");
        let models_dir = local_appdata.join("Tell").join("models");

        Self {
            config_file: config_dir.join("config.toml"),
            dictionary_file: config_dir.join("dictionary.toml"),
            config_dir,
            models_dir,
        }
    }

    pub fn ensure_dirs(&self) -> io::Result<()> {
        fs::create_dir_all(&self.config_dir)?;
        fs::create_dir_all(&self.models_dir)?;
        Ok(())
    }
}

impl AppConfig {
    pub fn load_or_create(path: &Path) -> Self {
        if let Ok(raw) = fs::read_to_string(path)
            && let Ok(cfg) = toml::from_str::<Self>(&raw)
        {
            return cfg;
        }
        let cfg = Self::default();
        let _ = cfg.save(path);
        cfg
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let serialized = toml::to_string_pretty(self)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.to_string()))?;
        let tmp = path.with_extension("toml.tmp");
        fs::write(&tmp, serialized)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

impl UserDictionary {
    pub fn load_or_create(path: &Path) -> Self {
        if let Ok(raw) = fs::read_to_string(path)
            && let Ok(dict) = toml::from_str::<Self>(&raw)
        {
            return dict;
        }
        let dict = Self::default();
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(serialized) = toml::to_string_pretty(&dict) {
            let _ = fs::write(path, serialized);
        }
        dict
    }
}
