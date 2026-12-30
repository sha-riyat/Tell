# Contributing to Tell

Thank you for your interest in contributing to **Tell**!

## Core Engineering Principles

1. **Zero Memory Bloat**: Tell must never bundle browser runtimes (`WebView2`, Electron) or heavy external inference runtimes (`onnxruntime.dll`). Idle memory in hibernated mode must remain under **~6 MiB**, and CPU/GPU usage when hidden must be **0.00%**.
2. **Pixel-Perfect Hardware Craft**: All UI rendering on the **TX-48 Obsidian CNC** micro-instrument must remain integer-snapped (`D2D1_ANTIALIAS_MODE_ALIASED` for 1px borders and the `14×9` OLED matrix) across all Windows DPI scales (100%–200%).
3. **Never Steal Focus or Pollute Clipboard History**: Keep `WS_EX_NOACTIVATE` + `MA_NOACTIVATE` invariants intact and always exclude transactional clipboard fallback payloads from Windows `Win+V` history.

## Local Verification Before Opening a PR

```powershell
cargo fmt --package tell -- --check
cargo clippy --package tell --all-targets -- -D warnings
cargo test --release --package tell
cargo build --release
```

## Dual Licensing

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in Tell by you shall be dual-licensed under `MIT OR Apache-2.0`, without any additional terms or conditions.
