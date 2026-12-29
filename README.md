# Tell

**Ultra-lightweight, system-wide Speech-to-Text for Windows** powered by [**Telegram TinyASR**](https://huggingface.co/TelegramMessenger/TinyASR) (INT4 quantized Zipformer/Zapformer in pure zero-dependency Rust), paired with a 120 fps **TX-48 Obsidian CNC** hardware micro-instrument overlay.

> 🇫🇷 **Guide complet en français disponible ici : [docs/GUIDE_FR.md](docs/GUIDE_FR.md)**

---

## Highlights

- **~5 MiB Idle RAM ("Smart Hibernation")**: Pure native Win32 + DirectComposition + Direct2D 1.1 + WASAPI single executable (`tell.exe`). Zero Electron, zero `WebView2`, zero `onnxruntime.dll`. Automatically unloads ASR weights and trims its OS working set after 3 minutes of inactivity while keeping a lock-free **500 ms audio pre-roll ring buffer** so waking up from SSD (`~20 ms`) never clips your first syllable.
- **TX-48 Obsidian CNC Overlay (`148×50 px`)**:
  - **Double-Rim CNC Chassis**: `#050506` outer ink perimeter + `#131416` matte anodized body + `1px` top-left specular chamfer (`rgba(255,255,255,0.14)`), guaranteeing razor-sharp legibility over both `#000000` dark IDEs and `#FFFFFF` white documents.
  - **Recessed Smoked-Glass `14×9` OLED Matrix**: Integer pixel-snapped (`D2D1_ANTIALIAS_MODE_ALIASED`) 1-bit quantized voice spectrum with checkerboard decay dithering, `#FF3B00` peak-hold pixels (`220 ms` latch + quadratic pixel gravity), `TX-6` style dotted `||` VAD pause frame, cyan `B4` decode sweep, negative-polarity `#00E070` `✓` commit flash, and CRT horizontal line collapse on `Esc`.
  - **Live 3-Row Hardware Telemetry**: `[PTT]` / `[LCK]` mode indicator, active speech timer (`00:06.4` → flashes `+14W` word count on commit), and live context profile (`FR · CODE` in `#00E070` inside IDEs/Terminals vs `FR · TXT` in prose apps).
  - **Click-Through Desk Module**: Non-activating (`WS_EX_NOACTIVATE`), click-through by default. Hold **`Alt`** to drag the TX-48 anywhere (saved automatically) or **`Alt + Click`** the language row to hot-swap languages (`FR ↔ EN`) without stealing keyboard focus.
- **75 Languages On-Demand**: First launch automatically downloads and verifies (`SHA-256`) your selected language pack (~32 MB INT4 `.tzf.gz`) + Silero VAD (1.9 MB) + `tinypar` (715 KB) directly from `TelegramMessenger/TinyASR` via native Windows `WinHTTP`. Hot-swapping languages uses strict *Drop-before-Load* so two models never sit in RAM together.
- **Zero-LLM Accuracy Pipeline**:
  - 70 Hz 2nd-order Butterworth high-pass filter + polyphase Kaiser-Sinc 16 kHz resampler.
  - Dynamic **`ContextGraph` beam biasing** driven by the focused application (`CODE` developer lexicon vs `TXT` prose) and your personal `%APPDATA%\Tell\dictionary.toml`.
  - Deterministic disfluency pruning (`euh`, `hum`, immediate word stutters), voice snippets, `tinypar` paragraphing, and **context-safe typography** (never injects `U+00A0` / `U+202F` non-breaking spaces into IDEs or Terminals).
- **Stealth Universal Injector**: Hybrid atomic Unicode `SendInput` + transactional clipboard fallback flagged with `ExcludeClipboardContentFromMonitorProcessing` and `CanIncludeInClipboardHistory = 0` so dictated blocks **never pollute Windows `Win+V` clipboard history**.

---

## Controls & Shortcuts

| Shortcut / Action | Behavior |
| :--- | :--- |
| **Hold `Ctrl + Win`** (`> 220 ms`) | **Push-to-Talk (`[PTT]`)** — records while held, commits and injects immediately on release. |
| **Double-tap `Ctrl + Win`** (`< 260 ms`) | **Hands-Free Lock (`[LCK]`)** — continuous dictation, injecting each sentence on natural pauses; tap `Ctrl + Win` once to finish. |
| **`Esc`** (during dictation) | **Abort (`CLR`)** — plays CRT collapse animation and discards current dictation without injecting text. |
| **`Ctrl + Win + L`** (or `Alt + Click` on `FR·...`) | **Hot-Swap Language** — instantly toggles between primary (`fr`) and secondary (`en`) language packs. |
| **`Alt + Drag`** on TX-48 | Moves the TX-48 Obsidian module on screen and saves its position to `config.toml`. |
| **System Tray Icon** (Right-click) | Switch/download any of the 75 TinyASR languages, select RAM hibernation mode, open `config.toml` / `dictionary.toml`, or quit. |

---

## Building from Source

Requires Windows 10/11 (`x86_64`) and **Rust 1.85+** (Edition 2024):

```powershell
git clone https://github.com/sha-riyat/Tell.git
cd Tell
cargo test --release
cargo build --release
```

The standalone portable binary is produced at `target\release\tell.exe`.

---

## Configuration Files

Tell creates human-readable configuration files on first run:
- **Settings**: `%APPDATA%\Tell\config.toml`
- **Custom Glossary & Hotwords**: `%APPDATA%\Tell\dictionary.toml`
- **Cached Decompressed Models**: `%LOCALAPPDATA%\Tell\models\`

---

## License

Dual-licensed under either **[MIT](LICENSE-MIT)** or **[Apache-2.0](LICENSE-APACHE)** at your option. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for attributions to Telegram TinyASR, Silero VAD, and YODAS.
