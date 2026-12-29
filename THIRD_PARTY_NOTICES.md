# Third-Party Notices & Attributions

Tell is licensed under either the **MIT License** ([LICENSE-MIT](LICENSE-MIT)) or the **Apache License, Version 2.0** ([LICENSE-APACHE](LICENSE-APACHE)), at your option.

Tell integrates or downloads at runtime the following open-source models and libraries:

1. **Telegram TinyASR (`TelegramMessenger/TinyASR` & `dkaraush/tinyasr`)**
   - **Repository**: https://huggingface.co/TelegramMessenger/TinyASR & https://github.com/dkaraush/tinyasr
   - **License**: Apache License 2.0
   - **Training Data Attribution**: Models were primarily trained on the **YODAS v3** dataset (ESPnet, licensed under **CC BY 3.0**). The Uzbek language model was trained in collaboration with `kotib.ai`.

2. **Silero VAD (`silero_vad.onnx`)**
   - **Author**: Silero Team (`snakers4/silero-vad`)
   - **License**: MIT License

3. **Rust Crate Dependencies**
   - `windows` (Microsoft Corporation) — MIT OR Apache-2.0
   - `flate2` / `miniz_oxide` — MIT OR Apache-2.0
   - `sha2` (RustCrypto) — MIT OR Apache-2.0
   - `serde` & `toml` — MIT OR Apache-2.0
