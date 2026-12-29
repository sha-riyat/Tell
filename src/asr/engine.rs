use crate::audio::capture::ActiveMicCapture;
use crate::audio::dsp::{AtomicSpectrum14, PreRollBuffer};
use crate::config::{AppConfig, AppPaths, MemoryPolicy, UserDictionary};
use crate::context::window_probe::{AppProfile, ForegroundContext};
use crate::input::hotkey::GlobalKeyboardHook;
use crate::input::injector::inject_text;
use crate::models::catalog::{LanguageEntry, default_language, find_language};
use crate::models::downloader::ensure_language_pack_ready;
use crate::overlay::renderer::OverlayControl;
use crate::overlay::tx48_state::Tx48Phase;
use crate::postprocess::french_safe::{PostProcessOptions, postprocess_utterance};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::{Duration, Instant};
use windows::Win32::System::ProcessStatus::K32EmptyWorkingSet;
use windows::Win32::System::Threading::GetCurrentProcess;

pub enum EngineCommand {
    StartDictation {
        latched_hands_free: bool,
        target: ForegroundContext,
    },
    PromoteHandsFree,
    StopAndCommit,
    AbortCancel,
    SelectLanguage {
        lang_code: String,
    },
    SwapPrimarySecondaryLanguage,
    UpdateConfig {
        config: AppConfig,
        dictionary: UserDictionary,
    },
    PrewarmOrDownloadActive,
    Shutdown,
}

struct LoadedModelCache {
    pack_id: String,
    has_para: bool,
    models: tinyasr::Models,
}

pub struct AsrEngineHandle {
    tx: Sender<EngineCommand>,
}

impl AsrEngineHandle {
    pub fn spawn(
        paths: Arc<AppPaths>,
        initial_cfg: AppConfig,
        initial_dict: UserDictionary,
        spectrum: Arc<AtomicSpectrum14>,
        overlay: OverlayControl,
    ) -> Self {
        let (tx, rx) = mpsc::channel::<EngineCommand>();
        let tx_boot = tx.clone();

        thread::Builder::new()
            .name("tell-asr-engine".to_string())
            .spawn(move || {
                run_engine_worker(paths, initial_cfg, initial_dict, spectrum, overlay, rx);
            })
            .expect("Failed to spawn Tell ASR engine thread");

        // Ensure default language pack exists on disk on first launch (without keeping it in RAM if ZeroRam)
        let _ = tx_boot.send(EngineCommand::PrewarmOrDownloadActive);

        Self { tx }
    }

    pub fn send(&self, cmd: EngineCommand) {
        let _ = self.tx.send(cmd);
    }
}

fn run_engine_worker(
    paths: Arc<AppPaths>,
    mut cfg: AppConfig,
    mut dict: UserDictionary,
    spectrum: Arc<AtomicSpectrum14>,
    overlay: OverlayControl,
    rx: Receiver<EngineCommand>,
) {
    let mut cache: Option<LoadedModelCache> = None;

    loop {
        let timeout = match (&cache, cfg.memory_policy) {
            (Some(_), MemoryPolicy::Smart) => {
                Duration::from_secs(cfg.hibernation_timeout_secs.max(15))
            }
            (Some(_), MemoryPolicy::ZeroRam) => Duration::from_millis(50),
            _ => Duration::from_secs(3600),
        };

        let cmd = match rx.recv_timeout(timeout) {
            Ok(c) => c,
            Err(RecvTimeoutError::Timeout) => {
                if cache.is_some() && cfg.memory_policy != MemoryPolicy::AlwaysWarm {
                    // Smart Hibernation: drop ~95 MiB ASR weights and trim OS Working Set down to ~5 MiB!
                    cache = None;
                    trim_process_working_set();
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };

        match cmd {
            EngineCommand::Shutdown => {
                drop(cache);
                break;
            }
            EngineCommand::UpdateConfig { config, dictionary } => {
                let lang_changed = !cfg
                    .primary_language
                    .eq_ignore_ascii_case(&config.primary_language);
                cfg = config;
                dict = dictionary;
                if cfg.memory_policy == MemoryPolicy::ZeroRam {
                    cache = None;
                    trim_process_working_set();
                } else if lang_changed {
                    let lang = resolve_lang(&cfg.primary_language);
                    if cache.as_ref().is_some_and(|c| c.pack_id != lang.pack_id) {
                        // Strict Drop-before-Load: never keep two models in RAM!
                        cache = None;
                        trim_process_working_set();
                    }
                }
            }
            EngineCommand::PrewarmOrDownloadActive => {
                let lang = resolve_lang(&cfg.primary_language);
                if !crate::models::downloader::is_language_cached(&paths.models_dir, lang) {
                    overlay.show_downloading(lang.badge, 1);
                    let res =
                        ensure_language_pack_ready(&paths.models_dir, lang, |pct| {
                            overlay.show_downloading(lang.badge, pct);
                        });
                    if res.is_ok() {
                        overlay.finish_with_phase(Tx48Phase::Committing { word_count: 0 });
                    } else {
                        overlay.finish_with_phase(Tx48Phase::Cancelling);
                    }
                } else if cfg.memory_policy == MemoryPolicy::AlwaysWarm && cache.is_none() {
                    let _ = ensure_model_loaded(&mut cache, &paths, lang, &cfg, &overlay);
                }
            }
            EngineCommand::SelectLanguage { lang_code } => {
                let lang = resolve_lang(&lang_code);
                cfg.primary_language = lang.code.to_string();
                let _ = cfg.save(&paths.config_file);
                // Strict Drop-before-Load hot-swap!
                if cache.as_ref().is_some_and(|c| c.pack_id != lang.pack_id) {
                    cache = None;
                    trim_process_working_set();
                }
                overlay.set_language_badge(lang.badge);
                if !crate::models::downloader::is_language_cached(&paths.models_dir, lang) {
                    overlay.show_downloading(lang.badge, 1);
                    let ok = ensure_language_pack_ready(&paths.models_dir, lang, |pct| {
                        overlay.show_downloading(lang.badge, pct);
                    })
                    .is_ok();
                    overlay.finish_with_phase(if ok {
                        Tx48Phase::Committing { word_count: 0 }
                    } else {
                        Tx48Phase::Cancelling
                    });
                }
            }
            EngineCommand::SwapPrimarySecondaryLanguage => {
                std::mem::swap(&mut cfg.primary_language, &mut cfg.secondary_language);
                let _ = cfg.save(&paths.config_file);
                let lang = resolve_lang(&cfg.primary_language);
                if cache.as_ref().is_some_and(|c| c.pack_id != lang.pack_id) {
                    cache = None;
                    trim_process_working_set();
                }
                overlay.flash_language_swap(lang.badge);
            }
            EngineCommand::StartDictation {
                latched_hands_free,
                target,
            } => {
                let lang = resolve_lang(&cfg.primary_language);

                // 1. Start WASAPI capture & TX-48 boot scanline IMMEDIATELY (< 2 ms) BEFORE loading model!
                // Any speech uttered during the ~20ms SSD load sits safely in `pcm_rx` / `PreRollBuffer`.
                let (pcm_tx, pcm_rx) = mpsc::channel::<Vec<f32>>();
                overlay.start_session(lang.badge, target.profile, latched_hands_free);
                if cfg.sound_feedback {
                    play_tactile_micro_click();
                }

                let mic_capture = match ActiveMicCapture::start(pcm_tx, Arc::clone(&spectrum)) {
                    Ok(cap) => cap,
                    Err(_) => {
                        overlay.finish_with_phase(Tx48Phase::Cancelling);
                        GlobalKeyboardHook::reset_active_session();
                        continue;
                    }
                };

                // 2. Wake model from Smart Hibernation (or download if missing) while mic buffers audio!
                if ensure_model_loaded(&mut cache, &paths, lang, &cfg, &overlay).is_err() {
                    drop(mic_capture);
                    overlay.finish_with_phase(Tx48Phase::Cancelling);
                    GlobalKeyboardHook::reset_active_session();
                    continue;
                }

                if let Some(loaded) = cache.as_ref() {
                    run_live_dictation_session(
                        &loaded.models,
                        lang,
                        &cfg,
                        &dict,
                        &target,
                        latched_hands_free,
                        mic_capture,
                        pcm_rx,
                        &rx,
                        &overlay,
                    );
                }

                if cfg.memory_policy == MemoryPolicy::ZeroRam {
                    cache = None;
                    trim_process_working_set();
                }
            }
            EngineCommand::PromoteHandsFree
            | EngineCommand::StopAndCommit
            | EngineCommand::AbortCancel => {}
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_live_dictation_session(
    models: &tinyasr::Models,
    lang: &LanguageEntry,
    cfg: &AppConfig,
    dict: &UserDictionary,
    target: &ForegroundContext,
    mut hands_free: bool,
    mic_capture: ActiveMicCapture,
    pcm_rx: Receiver<Vec<f32>>,
    cmd_rx: &Receiver<EngineCommand>,
    overlay: &OverlayControl,
) {
    let opts = tinyasr::Options {
        beam: tinyasr::DEFAULT_BEAM,
        ..Default::default()
    };
    let Ok(mut session) = tinyasr::Session::new(models, lang.code, opts) else {
        drop(mic_capture);
        overlay.finish_with_phase(Tx48Phase::Cancelling);
        GlobalKeyboardHook::reset_active_session();
        return;
    };

    // Dynamic ContextGraph biasing: personal dictionary + Code lexicon (if in IDE/Terminal) + window title tokens!
    let mut bias_phrases: Vec<&str> = dict.global_terms.iter().map(String::as_str).collect();
    if target.profile == AppProfile::Code {
        bias_phrases.extend(dict.code_terms.iter().map(String::as_str));
    }
    if !bias_phrases.is_empty() {
        session.set_context_phrases(&bias_phrases, 0.0);
    } else if !target.window_title.is_empty() {
        session.set_context(&[(target.window_title.as_str(), 1.0)], 0.0);
    }

    // Drain any pre-roll audio captured during hibernation wakeup (< 25ms) with zero dropped samples!
    let mut preroll = PreRollBuffer::new(16_000); // up to 1.0s safety pre-roll
    while let Ok(chunk) = pcm_rx.try_recv() {
        preroll.push_slice(&chunk);
    }
    let initial_audio = preroll.drain_to_vec();
    let mut ptt_committed_segments: Vec<String> = Vec::new();
    let mut total_injected_words: usize = 0;
    let mut injected_any_in_hands_free = false;
    let mut last_voice_activity = Instant::now();
    let mut in_vad_pause = false;

    if !initial_audio.is_empty() {
        for ev in session.push(&initial_audio) {
            handle_asr_event(
                ev,
                hands_free,
                lang,
                cfg,
                target,
                &mut ptt_committed_segments,
                &mut total_injected_words,
                &mut injected_any_in_hands_free,
            );
        }
    }

    let mut aborted = false;

    'session_loop: loop {
        // 1. Check high-priority user hotkey commands first
        while let Ok(cmd) = cmd_rx.try_recv() {
            match cmd {
                EngineCommand::PromoteHandsFree => {
                    hands_free = true;
                    overlay.set_locked_mode(true);
                }
                EngineCommand::StopAndCommit => {
                    break 'session_loop;
                }
                EngineCommand::AbortCancel => {
                    aborted = true;
                    break 'session_loop;
                }
                EngineCommand::StartDictation {
                    latched_hands_free, ..
                } => {
                    if latched_hands_free {
                        hands_free = true;
                        overlay.set_locked_mode(true);
                    }
                }
                EngineCommand::Shutdown => {
                    aborted = true;
                    break 'session_loop;
                }
                _ => {}
            }
        }

        // 2. Receive next ~20ms WASAPI 16 kHz audio chunk
        match pcm_rx.recv_timeout(Duration::from_millis(20)) {
            Ok(chunk) => {
                let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len().max(1) as f32)
                    .sqrt();
                if rms > 0.012 {
                    last_voice_activity = Instant::now();
                    if in_vad_pause {
                        in_vad_pause = false;
                        overlay.set_phase(Tx48Phase::Speaking);
                    }
                } else if !in_vad_pause
                    && last_voice_activity.elapsed() >= Duration::from_millis(360)
                {
                    in_vad_pause = true;
                    overlay.set_phase(Tx48Phase::VadArmed);
                }

                for ev in session.push(&chunk) {
                    handle_asr_event(
                        ev,
                        hands_free,
                        lang,
                        cfg,
                        target,
                        &mut ptt_committed_segments,
                        &mut total_injected_words,
                        &mut injected_any_in_hands_free,
                    );
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }

    // Stop microphone hardware immediately so Windows mic privacy indicator extinguishes at once
    mic_capture.stop();

    if aborted {
        overlay.finish_with_phase(Tx48Phase::Cancelling);
        GlobalKeyboardHook::reset_active_session();
        return;
    }

    // Enter crisp cyan `DEC` (`beam=4` final pass + `tinypar` paragraph formatting)
    overlay.set_phase(Tx48Phase::DecodingB4);

    // Append 240ms of clean silence tail so TDT decoder flushes final consonant/punctuation cleanly
    let mut final_events = session.push(&[0.0f32; 3840]);
    final_events.extend(session.finish());

    let mut replaced_full: Option<String> = None;
    for ev in final_events {
        match ev {
            tinyasr::Event::Commit(words) => {
                let seg = join_tinyasr_words(&words);
                if !seg.is_empty() {
                    if hands_free {
                        let (clean, wc) = postprocess_utterance(
                            &seg,
                            &PostProcessOptions {
                                lang_code: lang.code,
                                profile: target.profile,
                                remove_disfluencies: cfg.remove_disfluencies,
                                smart_french_typography: cfg.smart_french_typography,
                                prepend_space: injected_any_in_hands_free,
                                snippets: &cfg.snippets,
                            },
                        );
                        if !clean.is_empty() {
                            inject_text(&clean, target.is_terminal);
                            total_injected_words += wc;
                            injected_any_in_hands_free = true;
                        }
                    } else {
                        ptt_committed_segments.push(seg);
                    }
                }
            }
            tinyasr::Event::Replace(words) => {
                if !hands_free && cfg.auto_paragraphs && target.profile == AppProfile::Text {
                    replaced_full = Some(join_tinyasr_words(&words));
                }
            }
            _ => {}
        }
    }

    if !hands_free {
        let raw_combined = replaced_full.unwrap_or_else(|| ptt_committed_segments.join(" "));
        let (clean, wc) = postprocess_utterance(
            &raw_combined,
            &PostProcessOptions {
                lang_code: lang.code,
                profile: target.profile,
                remove_disfluencies: cfg.remove_disfluencies,
                smart_french_typography: cfg.smart_french_typography,
                prepend_space: false,
                snippets: &cfg.snippets,
            },
        );
        if !clean.is_empty() {
            inject_text(&clean, target.is_terminal);
            total_injected_words += wc;
        }
    }

    if cfg.sound_feedback && total_injected_words > 0 {
        play_tactile_micro_click();
    }

    overlay.finish_with_phase(Tx48Phase::Committing {
        word_count: total_injected_words,
    });
    GlobalKeyboardHook::reset_active_session();
}

#[allow(clippy::too_many_arguments)]
fn handle_asr_event(
    ev: tinyasr::Event,
    hands_free: bool,
    lang: &LanguageEntry,
    cfg: &AppConfig,
    target: &ForegroundContext,
    ptt_committed_segments: &mut Vec<String>,
    total_injected_words: &mut usize,
    injected_any_in_hands_free: &mut bool,
) {
    if let tinyasr::Event::Commit(words) = ev {
        let seg = join_tinyasr_words(&words);
        if seg.is_empty() {
            return;
        }
        if hands_free {
            let (clean, wc) = postprocess_utterance(
                &seg,
                &PostProcessOptions {
                    lang_code: lang.code,
                    profile: target.profile,
                    remove_disfluencies: cfg.remove_disfluencies,
                    smart_french_typography: cfg.smart_french_typography,
                    prepend_space: *injected_any_in_hands_free,
                    snippets: &cfg.snippets,
                },
            );
            if !clean.is_empty() {
                inject_text(&clean, target.is_terminal);
                *total_injected_words += wc;
                *injected_any_in_hands_free = true;
            }
        } else {
            ptt_committed_segments.push(seg);
        }
    }
}

pub fn join_tinyasr_words(words: &[tinyasr::Word]) -> String {
    let mut out = String::new();
    for (idx, w) in words.iter().enumerate() {
        if idx > 0 && !w.join && !out.is_empty() && !out.ends_with([' ', '\n']) {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out
}

fn ensure_model_loaded(
    cache: &mut Option<LoadedModelCache>,
    paths: &AppPaths,
    lang: &LanguageEntry,
    cfg: &AppConfig,
    overlay: &OverlayControl,
) -> Result<(), String> {
    let want_para = cfg.auto_paragraphs;
    if let Some(existing) = cache
        && existing.pack_id == lang.pack_id
        && existing.has_para == want_para
    {
        return Ok(());
    }

    // Strict Drop-before-Load invariant so two models never overlap in RAM!
    *cache = None;

    let needs_download = !crate::models::downloader::is_language_cached(&paths.models_dir, lang);
    let files = ensure_language_pack_ready(&paths.models_dir, lang, |pct| {
        if needs_download {
            overlay.show_downloading(lang.badge, pct);
        }
    })
    .map_err(|e| format!("Model download failed: {e}"))?;

    if needs_download {
        overlay.set_phase(Tx48Phase::Speaking);
    }

    // Stream `.tzf` tensors one by one directly from disk without holding raw file buffer in RAM
    let mut models = tinyasr::Models::load_file(&files.asr_tzf_path, &files.vad_onnx_path)
        .map_err(|e| format!("TinyASR load_file failed: {e}"))?;

    if want_para && files.tinypar_path.exists() {
        let _ = models.set_para_file(Some(&files.tinypar_path));
    }
    models.set_threads(cfg.inference_threads.clamp(1, 8));

    *cache = Some(LoadedModelCache {
        pack_id: lang.pack_id.to_string(),
        has_para: want_para,
        models,
    });
    Ok(())
}

fn resolve_lang(code: &str) -> &'static LanguageEntry {
    find_language(code).unwrap_or_else(default_language)
}

/// Immediately releases unused heap/decommitted pages back to Windows so hibernated Tell stays at ~5 MiB.
pub fn trim_process_working_set() {
    unsafe {
        let _ = K32EmptyWorkingSet(GetCurrentProcess());
    }
}

fn play_tactile_micro_click() {
    // Ultra-lightweight non-blocking 3.2 kHz 4ms dry mechanical tick via Win32 Beep on detached short call
    let _ = thread::Builder::new()
        .name("tell-tick".to_string())
        .spawn(|| unsafe {
            let _ = windows::Win32::System::Diagnostics::Debug::Beep(3200, 4);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_tinyasr_words_respecting_join_flag_and_newlines() {
        let words = vec![
            tinyasr::Word {
                text: "L'".to_string(),
                start: 0.0,
                end: 0.1,
                join: false,
            },
            tinyasr::Word {
                text: "architecture".to_string(),
                start: 0.1,
                end: 0.5,
                join: true,
            },
            tinyasr::Word {
                text: "fonctionne.".to_string(),
                start: 0.5,
                end: 0.9,
                join: false,
            },
        ];
        assert_eq!(join_tinyasr_words(&words), "L'architecture fonctionne.");
    }
}
