mod cleanup;

use self::cleanup::{is_blank_transcription, post_process_transcription};
use crate::audio_feedback::{play_feedback_sound, play_feedback_sound_bounded, SoundType};
use crate::audio_toolkit::{is_microphone_access_denied, is_no_input_device_error, VadPolicy};
#[cfg(target_os = "linux")]
use crate::linux_modifier_guard::ModifierReadiness;
use crate::llm_client::CleanupFailure;
use crate::managers::audio::AudioRecordingManager;
use crate::managers::history::HistoryManager;
use crate::managers::model::ModelManager;
use crate::managers::transcription::{Recognition, StreamWorkKind, TranscriptionManager};
use crate::settings::{get_settings, AppSettings, OverlayStyle, SttSource};
use crate::shortcut;
use crate::tray::{set_tray_state, TrayIconState};
use crate::utils::{
    self, show_processing_overlay, show_recording_overlay, show_transcribing_overlay,
};
use crate::TranscriptionCoordinator;
use ferrous_opencc::{config::BuiltinConfig, OpenCC};
use log::{debug, error, warn};
use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::Manager;
use tauri::{AppHandle, Emitter};

const CANCELLATION_POLL_INTERVAL: Duration = Duration::from_millis(25);
/// The bundled start cues run about 0.6s, plus player startup and output latency.
const START_CUE_MAX_WAIT: Duration = Duration::from_millis(1000);
static NEXT_RECORDING_FILE_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, serde::Serialize)]
struct RecordingErrorEvent {
    error_type: String,
    detail: Option<String>,
}

/// finishes the pipeline even when transcription exits early
struct FinishGuard(AppHandle, Arc<TranscriptionManager>);
impl Drop for FinishGuard {
    fn drop(&mut self) {
        self.1.maybe_unload_immediately("transcription session");
        if let Some(c) = self.0.try_state::<TranscriptionCoordinator>() {
            c.notify_processing_finished();
        }
        // The pipeline just freed its large transient buffers (captured PCM,
        // WAV copy, engine scratch); hand the cached pages back to the OS so
        // they don't sit in malloc arenas until they get swapped out (#1792).
        crate::memory::trim_freed_memory();
    }
}

pub trait ShortcutAction: Send + Sync {
    fn start(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str);
    fn stop(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str);
}

/// The text around the cursor, read while the user is still speaking.
type NearbyText = tauri::async_runtime::JoinHandle<Option<String>>;

struct TranscribeAction {
    sessions_by_binding: Mutex<HashMap<String, (AppSettings, Option<NearbyText>)>>,
}

async fn complete_unless_cancelled<F, C>(operation: F, is_cancelled: C) -> Option<F::Output>
where
    F: Future,
    C: Fn() -> bool,
{
    tokio::pin!(operation);

    loop {
        if is_cancelled() {
            return None;
        }

        if let Ok(result) =
            tokio::time::timeout(CANCELLATION_POLL_INTERVAL, operation.as_mut()).await
        {
            return Some(result);
        }
    }
}

fn should_use_streaming_overlay(style: OverlayStyle, is_streaming: bool) -> bool {
    style == OverlayStyle::Live && is_streaming
}

async fn maybe_convert_chinese_variant(
    effective_language: &str,
    transcription: &str,
) -> Option<String> {
    // Gate on the language the model actually transcribed in (the effective
    // language), not the persisted intent. A leftover zh-Hans/zh-Hant intent
    // from a previously selected model must not run OpenCC S2T/T2S over output a
    // non-Chinese model produced — that would silently rewrite any shared CJK
    // characters (e.g. Japanese kanji) in the result.
    let is_simplified = effective_language == "zh-Hans";
    let is_traditional = effective_language == "zh-Hant";

    if !is_simplified && !is_traditional {
        debug!("effective language is not Simplified or Traditional Chinese; skipping conversion");
        return None;
    }

    debug!(
        "Starting Chinese variant conversion using OpenCC for language: {}",
        effective_language
    );

    let config = if is_simplified {
        BuiltinConfig::Tw2sp
    } else {
        BuiltinConfig::S2tw
    };

    match OpenCC::from_config(config) {
        Ok(converter) => {
            let converted = converter.convert(transcription);
            debug!(
                "OpenCC translation completed. Input length: {}, Output length: {}",
                transcription.len(),
                converted.len()
            );
            Some(converted)
        }
        Err(e) => {
            error!("Failed to initialize OpenCC converter: {}. Falling back to original transcription.", e);
            None
        }
    }
}

pub(crate) struct ProcessedTranscription {
    pub final_text: String,
    pub post_processed_text: Option<String>,
    pub post_process_prompt: Option<String>,
    pub cleanup_succeeded: Option<bool>,
}

/// Resolve the persisted language *intent* into the language the currently-loaded
/// model will actually use — the same capability-aware coercion the transcription
/// paths apply (see [`crate::managers::model::effective_language`]). Post-processing
/// resolves it independently so it agrees with the language the transcription ran
/// in, without threading a value through the pipeline.
fn resolve_effective_language(app: &AppHandle, settings: &AppSettings) -> String {
    if settings.stt_source == SttSource::Endpoint {
        return settings.selected_language.clone();
    }
    let tm = app.state::<Arc<TranscriptionManager>>();
    let model_manager = app.state::<Arc<ModelManager>>();
    let active_model = tm
        .get_current_model()
        .unwrap_or_else(|| settings.selected_model.clone());
    match model_manager.get_model_info(&active_model) {
        Some(info) => crate::managers::model::effective_language(
            &settings.selected_language,
            &info.supported_languages,
            info.supports_language_detection,
        ),
        None => settings.selected_language.clone(),
    }
}

pub(crate) async fn process_transcription_output(
    app: &AppHandle,
    transcription: &Recognition,
    post_process: bool,
) -> ProcessedTranscription {
    let settings = get_settings(app);
    process_transcription_output_with_settings(app, &settings, transcription, post_process, None)
        .await
}

async fn process_transcription_output_with_settings(
    app: &AppHandle,
    settings: &AppSettings,
    transcription: &Recognition,
    post_process: bool,
    nearby: Option<NearbyText>,
) -> ProcessedTranscription {
    let mut final_text = transcription.text().to_string();
    let mut post_process_prompt = None;
    let mut cleanup_succeeded = None;

    // Resolve the language the transcription actually ran in (the persisted
    // intent coerced against the loaded model's capabilities) so OpenCC keys off
    // the effective language rather than a possibly-stale intent.
    let effective_language = resolve_effective_language(app, settings);
    if let Some(converted_text) =
        maybe_convert_chinese_variant(&effective_language, &final_text).await
    {
        final_text = converted_text;
    }

    if let Some(text) = crate::snippets::find(&settings.snippets, &final_text) {
        final_text = text.to_string();
    } else if post_process && !is_blank_transcription(&final_text) {
        let nearby = match nearby {
            Some(reading) => reading.await.ok().flatten(),
            None => None,
        };
        let cleaned = post_process_transcription(settings, &final_text, nearby.as_deref()).await;
        let failure = match cleaned {
            Ok((text, prompt)) => {
                final_text = text;
                post_process_prompt = prompt;
                post_process_prompt
                    .is_none()
                    .then_some(CleanupFailure::InvalidOutput)
            }
            Err(failure) => Some(failure),
        };
        cleanup_succeeded = Some(failure.is_none());
        if let Some(failure) = failure {
            warn!("{failure}");
            let _ = app.emit("cleanup-error", failure);
        }
    }

    ProcessedTranscription {
        post_processed_text: (final_text != transcription.raw).then(|| final_text.clone()),
        final_text,
        post_process_prompt,
        cleanup_succeeded,
    }
}

/// Opens the connections this dictation will need while the user is still
/// speaking, so neither the upload nor the cleanup request pays for a handshake.
fn open_connections_while_recording(settings: &AppSettings) {
    let speech =
        (settings.stt_source == SttSource::Endpoint).then_some(settings.stt_base_url.as_str());
    let cleanup = settings
        .post_process_enabled
        .then(|| settings.active_post_process_provider())
        .flatten()
        .map(|provider| provider.base_url.as_str());
    crate::http_client::warm_up(speech.into_iter().chain(cleanup));
}

/// The endpoint to transcribe live pieces with, or `None` to upload the whole
/// take after stop. Pieces need the voice detector to find pauses. They also
/// need a chosen language: a server asked to detect it guesses again for every
/// piece, and a few seconds of accented speech can come back in the wrong one.
fn live_endpoint(
    settings: &AppSettings,
    vad_policy: VadPolicy,
) -> Option<crate::live_stt::Endpoint> {
    (settings.stt_source == SttSource::Endpoint
        && vad_policy == VadPolicy::Offline
        && settings.selected_language != "auto")
        .then(|| {
            crate::live_stt::Endpoint::new(
                settings.stt_base_url.clone(),
                settings.stt_model.clone(),
                Some(settings.selected_language.clone()),
            )
        })
}

#[cfg(target_os = "linux")]
fn read_nearby_text(app: Option<String>) -> Option<NearbyText> {
    app.map(|app| tauri::async_runtime::spawn(crate::nearby_text::read(app)))
}

#[cfg(not(target_os = "linux"))]
fn read_nearby_text(_app: Option<String>) -> Option<NearbyText> {
    None
}

impl ShortcutAction for TranscribeAction {
    fn start(&self, app: &AppHandle, binding_id: &str, _shortcut_str: &str) {
        let start_time = Instant::now();
        debug!("TranscribeAction::start called for binding: {}", binding_id);

        let mut settings = get_settings(app);
        let nearby_app = crate::app_modes::apply_to_focused_app(&mut settings);

        let tm = app.state::<Arc<TranscriptionManager>>();
        let rm = app.state::<Arc<AudioRecordingManager>>();

        let kickoff_started = Instant::now();
        if settings.stt_source == SttSource::Local {
            tm.initiate_model_load();
        }
        let rm_clone = Arc::clone(&rm);
        std::thread::spawn(move || {
            if let Err(e) = rm_clone.preload_vad() {
                debug!("VAD pre-load failed: {}", e);
            }
        });
        let kickoff_elapsed = kickoff_started.elapsed();

        let binding_id = binding_id.to_string();
        let tray_started = Instant::now();
        set_tray_state(app, TrayIconState::Recording);
        let tray_elapsed = tray_started.elapsed();

        let plan_started = Instant::now();
        let is_always_on = settings.always_on_microphone;
        let selected_model_info = app
            .state::<Arc<ModelManager>>()
            .get_model_info(&settings.selected_model);

        // Use the app-facing model capability as the single pre-recording source
        // for live streaming decisions. Unknown support is represented as false
        // until the model registry is updated by discovery or runtime load.
        let model_supports_streaming = settings.stt_source == SttSource::Local
            && selected_model_info
                .as_ref()
                .map(|m| m.supports_streaming)
                .unwrap_or(false);
        let vad_policy = if !settings.vad_enabled {
            VadPolicy::Disabled
        } else if model_supports_streaming {
            VadPolicy::Streaming
        } else {
            VadPolicy::Offline
        };
        if model_supports_streaming {
            tm.start_stream();
        }
        open_connections_while_recording(&settings);
        if let Some(endpoint) = live_endpoint(&settings, vad_policy) {
            crate::live_stt::live().begin(endpoint);
        }
        let plan_elapsed = plan_started.elapsed();

        // Sizing the overlay follows the same advertised capability. A model that
        // doesn't stream (or whose capability is not known yet) gets the compact
        // pill instead of an oversized transparent live window.
        let overlay_started = Instant::now();
        match settings.overlay_style {
            OverlayStyle::Live if model_supports_streaming => utils::show_streaming_overlay(app),
            OverlayStyle::Live | OverlayStyle::Minimal => show_recording_overlay(app),
            OverlayStyle::None => {}
        }
        // Everything above runs before capture can begin, so each span here is
        // added keypress->capture latency.
        debug!(
            "start-path pre-recording steps: model_kickoff={:?} tray={:?} settings+stream_plan={:?} overlay={:?}",
            kickoff_elapsed,
            tray_elapsed,
            plan_elapsed,
            overlay_started.elapsed()
        );
        debug!("Microphone mode - always_on: {}", is_always_on);

        let mut recording_error: Option<String> = None;
        let recording_start_time = Instant::now();
        let audio_feedback = settings.audio_feedback;
        match rm.try_start_recording(&binding_id, vad_policy, settings.audio_feedback) {
            Ok(readiness) => {
                self.sessions_by_binding
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert(binding_id.clone(), (settings, read_nearby_text(nearby_app)));
                debug!(
                    "Recording request accepted in {:?}; waiting for first microphone samples",
                    recording_start_time.elapsed()
                );
                let generation = readiness.generation();
                let app_clone = app.clone();
                let rm_clone = Arc::clone(&rm);
                std::thread::spawn(move || {
                    // asked while the microphone warms up, so it costs no time
                    let cue_stays_out_of_microphone =
                        audio_feedback && crate::audio_feedback::output_is_private();
                    if !readiness.wait() {
                        debug!("Microphone readiness wait ended without receiving samples");
                        return;
                    }

                    // Development-only preview hook for evaluating the brief
                    // arming animation on hardware that normally starts too fast
                    // to make it visible.
                    #[cfg(debug_assertions)]
                    if let Ok(delay_ms) = std::env::var("MURMUR_DEBUG_MIC_READY_DELAY_MS")
                        .unwrap_or_default()
                        .parse::<u64>()
                    {
                        let delay_ms = delay_ms.min(10_000);
                        if delay_ms > 0 {
                            debug!("Delaying microphone-ready cue by {delay_ms}ms for UI preview");
                            std::thread::sleep(Duration::from_millis(delay_ms));
                        }
                    }

                    if !rm_clone.is_recording_readiness_current(generation) {
                        debug!("Microphone became ready for an inactive recording");
                        return;
                    }

                    if cue_stays_out_of_microphone {
                        // on headphones the microphone cannot hear the cue, so capture
                        // opens now and words spoken over the cue are kept
                        let Some(resumed) = rm_clone.resume_recording_after_feedback(generation)
                        else {
                            return;
                        };
                        if resumed.recv().is_err() {
                            return;
                        }
                        debug!("Output is private; recording through the start cue");
                        utils::emit_recording_ready(&app_clone);
                        rm_clone.quiet_other_audio(generation);
                        play_feedback_sound(&app_clone, SoundType::Start);
                        return;
                    }

                    // pausing media before the cue keeps the cue audible, a
                    // system mute would swallow it so that waits until after
                    if cfg!(target_os = "linux") {
                        rm_clone.quiet_other_audio(generation);
                    }

                    if audio_feedback {
                        // warm the microphone without saving audio while the cue plays.
                        // the wait is bounded: a Bluetooth output switching profile
                        // can stall playback for seconds and must not hold capture
                        play_feedback_sound_bounded(
                            &app_clone,
                            SoundType::Start,
                            START_CUE_MAX_WAIT,
                        );
                        std::thread::sleep(Duration::from_millis(60));
                        let Some(resumed) = rm_clone.resume_recording_after_feedback(generation)
                        else {
                            return;
                        };
                        if resumed.recv().is_err() {
                            return;
                        }
                    }

                    if !rm_clone.is_recording_readiness_current(generation) {
                        return;
                    }
                    debug!("Microphone is receiving samples; recording is ready");
                    utils::emit_recording_ready(&app_clone);

                    if !cfg!(target_os = "linux") {
                        rm_clone.quiet_other_audio(generation);
                    }
                });
            }
            Err(e) => {
                debug!("Failed to start recording: {}", e);
                recording_error = Some(e);
            }
        }

        if recording_error.is_none() {
            // Dynamically register the cancel shortcut in a separate task to avoid deadlock
            shortcut::register_cancel_shortcut(app);
        } else {
            // Starting failed (for example due to blocked microphone permissions).
            // Revert UI state so we don't stay stuck in the recording overlay.
            tm.cancel_stream();
            crate::live_stt::live().cancel();
            utils::hide_recording_overlay(app);
            set_tray_state(app, TrayIconState::Idle);
            if let Some(err) = recording_error {
                let error_type = if is_microphone_access_denied(&err) {
                    "microphone_permission_denied"
                } else if is_no_input_device_error(&err) {
                    "no_input_device"
                } else {
                    "unknown"
                };
                let _ = app.emit(
                    "recording-error",
                    RecordingErrorEvent {
                        error_type: error_type.to_string(),
                        detail: Some(err),
                    },
                );
            }
        }

        debug!(
            "TranscribeAction::start completed in {:?}",
            start_time.elapsed()
        );
    }

    fn stop(&self, app: &AppHandle, binding_id: &str, _shortcut_str: &str) {
        // Prevent a slow microphone from emitting a ready event or start chime
        // after the user has already requested stop.
        app.state::<Arc<AudioRecordingManager>>()
            .invalidate_recording_readiness();

        shortcut::unregister_cancel_shortcut(app);

        let stop_time = Instant::now();
        debug!("TranscribeAction::stop called for binding: {}", binding_id);

        let ah = app.clone();
        let rm = Arc::clone(&app.state::<Arc<AudioRecordingManager>>());
        let tm = Arc::clone(&app.state::<Arc<TranscriptionManager>>());
        let hm = Arc::clone(&app.state::<Arc<HistoryManager>>());

        set_tray_state(app, TrayIconState::Transcribing);
        // Stop should give immediate visual feedback. Live streaming can keep
        // the larger panel, but it still switches from listening to a working
        // spinner while the stream finalizes. Non-streaming paths use the
        // compact transcribing pill (None no-ops in show_*).
        let binding_id = binding_id.to_string();
        let session = self
            .sessions_by_binding
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .remove(&binding_id);
        let settings_missing = session.is_none();
        let (session_settings, nearby) = session.unwrap_or_else(|| (get_settings(app), None));
        let use_endpoint = session_settings.stt_source == SttSource::Endpoint;
        let post_process = session_settings.post_process_enabled;
        let style = session_settings.overlay_style;
        // Capture this before finalizing the stream so every later working state
        // targets the same overlay that was shown for this transcription.
        let use_streaming_overlay = should_use_streaming_overlay(style, tm.is_streaming());
        if use_streaming_overlay {
            tm.emit_stream_working(StreamWorkKind::Transcribing);
        } else {
            show_transcribing_overlay(app);
        }

        let cancel_generation = rm.cancel_generation();

        tauri::async_runtime::spawn(async move {
            let _guard = FinishGuard(ah.clone(), Arc::clone(&tm));
            debug!(
                "Starting async transcription task for binding: {}",
                binding_id
            );

            let stop_recording_time = Instant::now();
            let samples = rm.stop_recording(&binding_id, cancel_generation);
            // the final drain has reached the live pieces, so the last one goes out
            // now. every early return below drops it, which stops its uploads
            let live_take = crate::live_stt::live().finish();
            // other audio resumes as soon as capture ends, not after transcription
            rm.restore_other_audio();
            if let Some(mut samples) = samples {
                debug!(
                    "Recording stopped and samples retrieved in {:?}, sample count: {}",
                    stop_recording_time.elapsed(),
                    samples.len()
                );

                if rm.was_cancelled_since(cancel_generation) {
                    debug!("Transcription operation cancelled after recording stop");
                    tm.cancel_stream();
                    utils::hide_recording_overlay(&ah);
                    set_tray_state(&ah, TrayIconState::Idle);
                    return;
                }

                // capture and its final drain are complete, so the stop cue cannot enter the WAV or stream
                if !samples.is_empty() {
                    play_feedback_sound(&ah, SoundType::Stop);
                }

                if samples.is_empty() {
                    debug!("Recording produced no audio samples; skipping persistence");
                    // Tear down any streaming worker so its channel doesn't leak
                    // and block the next start_stream.
                    tm.cancel_stream();
                    utils::hide_recording_overlay(&ah);
                    set_tray_state(&ah, TrayIconState::Idle);
                } else {
                    if settings_missing {
                        error!("Recording settings snapshot missing; discarding audio");
                        let _ = ah.emit(
                            "transcription-error",
                            "Murmur lost track of this recording's settings, so there is no text. Dictate it again.",
                        );
                        tm.cancel_stream();
                        utils::hide_recording_overlay(&ah);
                        set_tray_state(&ah, TrayIconState::Idle);
                        return;
                    }
                    let sample_count = samples.len();
                    let file_name = format!(
                        "murmur-{}-{}-{}.wav",
                        chrono::Utc::now().timestamp_micros(),
                        std::process::id(),
                        NEXT_RECORDING_FILE_ID.fetch_add(1, Ordering::Relaxed)
                    );
                    let wav_path = hm.recordings_dir().join(&file_name);
                    let samples_for_wav = samples.clone();
                    let wav_handle = tauri::async_runtime::spawn_blocking(move || {
                        let pending = tempfile::TempPath::try_from_path(wav_path)?;
                        crate::audio_toolkit::save_wav_file(&pending, &samples_for_wav)?;
                        crate::audio_toolkit::verify_wav_file(&pending, sample_count)?;
                        Ok::<_, anyhow::Error>(pending)
                    });

                    // Transcribe concurrently with WAV save. If a live stream was
                    // running, finalize it and use its text (all audio was already
                    // fed to the stream); otherwise batch-transcribe the samples.
                    let transcription_time = Instant::now();
                    let local_result = if use_endpoint {
                        None
                    } else {
                        Some(match tm.finalize_stream() {
                            // A finalized stream with usable text wins. An empty result
                            // (no active stream, produced nothing, or a finalize error
                            // after the engine was returned) falls back to a full batch
                            // transcription of the same audio. A finalize timeout is
                            // surfaced instead — the worker may still hold the engine,
                            // so a batch fallback would contend with it.
                            Ok(Some(result)) if !result.raw.trim().is_empty() => Ok(result),
                            Ok(_) => tm.transcribe(std::mem::take(&mut samples)),
                            Err(err) => Err(err),
                        })
                    };

                    let transcription_result = if let Some(result) = local_result {
                        result
                    } else {
                        let language = (session_settings.selected_language != "auto")
                            .then_some(session_settings.selected_language.as_str());
                        let endpoint_result = complete_unless_cancelled(
                            async {
                                if let Some(take) = live_take {
                                    if let Some(text) = take.text().await? {
                                        return Ok(text);
                                    }
                                }
                                let api_key = crate::cloud_stt::stored_api_key(
                                    &session_settings.stt_base_url,
                                )
                                .await;
                                if rm.was_cancelled_since(cancel_generation) {
                                    return Err(anyhow::anyhow!("Transcription cancelled"));
                                }
                                crate::cloud_stt::transcribe_samples(
                                    &session_settings.stt_base_url,
                                    &session_settings.stt_model,
                                    &api_key,
                                    &samples,
                                    language,
                                )
                                .await
                            },
                            || rm.was_cancelled_since(cancel_generation),
                        )
                        .await;
                        let Some(result) = endpoint_result else {
                            debug!("Transcription operation cancelled before endpoint completion");
                            utils::hide_recording_overlay(&ah);
                            set_tray_state(&ah, TrayIconState::Idle);
                            return;
                        };
                        result.map(Recognition::from)
                    };

                    if rm.was_cancelled_since(cancel_generation) {
                        debug!("Transcription operation cancelled before output handling");
                        utils::hide_recording_overlay(&ah);
                        set_tray_state(&ah, TrayIconState::Idle);
                        return;
                    }

                    let mut pending_wav = match wav_handle.await {
                        Ok(Ok(pending)) => Some(pending),
                        Ok(Err(error)) => {
                            error!("Could not save recording: {error}");
                            None
                        }
                        Err(error) => {
                            error!("Recording save task failed: {error}");
                            None
                        }
                    };
                    if rm.was_cancelled_since(cancel_generation) {
                        utils::hide_recording_overlay(&ah);
                        set_tray_state(&ah, TrayIconState::Idle);
                        return;
                    }

                    match transcription_result {
                        Ok(transcription) => {
                            debug!(
                                "Transcription completed in {:?}: '{}'",
                                transcription_time.elapsed(),
                                utils::redact_text(&transcription.raw)
                            );

                            if post_process {
                                if use_streaming_overlay {
                                    tm.emit_stream_working(StreamWorkKind::Polishing);
                                } else {
                                    show_processing_overlay(&ah);
                                }
                            }
                            let Some(processed) = complete_unless_cancelled(
                                process_transcription_output_with_settings(
                                    &ah,
                                    &session_settings,
                                    &transcription,
                                    post_process,
                                    nearby,
                                ),
                                || rm.was_cancelled_since(cancel_generation),
                            )
                            .await
                            else {
                                debug!("Transcription operation cancelled during output handling");
                                utils::hide_recording_overlay(&ah);
                                set_tray_state(&ah, TrayIconState::Idle);
                                return;
                            };

                            if rm.was_cancelled_since(cancel_generation) {
                                debug!("Transcription operation cancelled before paste");
                                utils::hide_recording_overlay(&ah);
                                set_tray_state(&ah, TrayIconState::Idle);
                                return;
                            }

                            if let Err(err) = hm.save_entry(
                                file_name,
                                transcription.raw,
                                post_process,
                                processed.post_processed_text.clone(),
                                processed.post_process_prompt.clone(),
                                processed.cleanup_succeeded,
                            ) {
                                error!("Failed to save history entry: {}", err);
                            } else if let Some(wav) = pending_wav.as_mut() {
                                wav.disable_cleanup(true);
                            }

                            if processed.final_text.is_empty() {
                                utils::hide_recording_overlay(&ah);
                                set_tray_state(&ah, TrayIconState::Idle);
                            } else {
                                let ah_clone = ah.clone();
                                let paste_time = Instant::now();
                                let final_text = processed.final_text;
                                let rm_for_paste = Arc::clone(&rm);
                                #[cfg(target_os = "linux")]
                                let modifier_readiness = if matches!(
                                    get_settings(&ah).paste_method,
                                    crate::settings::PasteMethod::Direct
                                        | crate::settings::PasteMethod::CtrlV
                                        | crate::settings::PasteMethod::CtrlShiftV
                                        | crate::settings::PasteMethod::ShiftInsert
                                        | crate::settings::PasteMethod::MatchApp
                                        | crate::settings::PasteMethod::InputMethod
                                ) {
                                    match tokio::task::spawn_blocking(|| {
                                        crate::linux_modifier_guard::wait_for_release(
                                            Duration::from_millis(750),
                                        )
                                    })
                                    .await
                                    {
                                        Ok(readiness) => readiness,
                                        Err(error) => {
                                            warn!("Modifier check failed: {error}");
                                            ModifierReadiness::Unavailable
                                        }
                                    }
                                } else {
                                    ModifierReadiness::Released
                                };
                                ah.run_on_main_thread(move || {
                                    if rm_for_paste.was_cancelled_since(cancel_generation) {
                                        debug!("Transcription operation cancelled before paste");
                                        utils::hide_recording_overlay(&ah_clone);
                                        set_tray_state(&ah_clone, TrayIconState::Idle);
                                        return;
                                    }

                                    #[cfg(target_os = "linux")]
                                    if modifier_readiness == ModifierReadiness::Held {
                                        match crate::clipboard::write_text_to_clipboard(
                                            &ah_clone,
                                            &final_text,
                                        ) {
                                            Ok(()) => warn!(
                                                "Shortcut modifier remained held; copied transcription to clipboard instead of injecting keys"
                                            ),
                                            Err(error) => error!(
                                                "Shortcut modifier remained held and clipboard recovery failed: {error}"
                                            ),
                                        }
                                        let _ = ah_clone.emit("paste-error", ());
                                        utils::hide_recording_overlay(&ah_clone);
                                        set_tray_state(&ah_clone, TrayIconState::Idle);
                                        return;
                                    }

                                    match utils::paste(final_text, ah_clone.clone()) {
                                        Ok(()) => debug!(
                                            "Text pasted successfully in {:?}",
                                            paste_time.elapsed()
                                        ),
                                        Err(e) => {
                                            error!("Failed to paste transcription: {}", e);
                                            let _ = ah_clone.emit("paste-error", ());
                                        }
                                    }
                                    utils::hide_recording_overlay(&ah_clone);
                                    set_tray_state(&ah_clone, TrayIconState::Idle);
                                })
                                .unwrap_or_else(|e| {
                                    error!("Failed to run paste on main thread: {:?}", e);
                                    utils::hide_recording_overlay(&ah);
                                    set_tray_state(&ah, TrayIconState::Idle);
                                });
                            }
                        }
                        Err(err) => {
                            if rm.was_cancelled_since(cancel_generation) {
                                debug!(
                                    "Transcription operation cancelled after transcription error"
                                );
                                utils::hide_recording_overlay(&ah);
                                set_tray_state(&ah, TrayIconState::Idle);
                                return;
                            }

                            error!("Transcription failed: {}", err);
                            // Surface the failure to the UI (toast). The full
                            // message is also in murmur.log via the line above.
                            let err_text = err.to_string();
                            let sep = if err_text.ends_with(['.', '!', '?']) {
                                " "
                            } else {
                                ". "
                            };
                            let _ = ah.emit(
                                "transcription-error",
                                if pending_wav.is_some() {
                                    format!("{err_text}{sep}Your recording is in History, where you can try it again.")
                                } else {
                                    format!("{err_text}{sep}Your recording was not saved, so dictate it again.")
                                },
                            );
                            // Save entry with empty text so user can retry
                            if let Some(wav) = pending_wav.as_mut() {
                                if let Err(save_err) = hm.save_entry(
                                    file_name,
                                    String::new(),
                                    post_process,
                                    None,
                                    None,
                                    None,
                                ) {
                                    error!("Failed to save failed history entry: {}", save_err);
                                } else {
                                    wav.disable_cleanup(true);
                                }
                            }
                            utils::hide_recording_overlay(&ah);
                            set_tray_state(&ah, TrayIconState::Idle);
                        }
                    }
                }
            } else {
                debug!("No samples retrieved from recording stop");
                // Tear down any streaming worker so its channel doesn't leak.
                tm.cancel_stream();
                utils::hide_recording_overlay(&ah);
                set_tray_state(&ah, TrayIconState::Idle);
            }
        });

        debug!(
            "TranscribeAction::stop completed in {:?}",
            stop_time.elapsed()
        );
    }
}

struct CancelAction;

impl ShortcutAction for CancelAction {
    fn start(&self, app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {
        utils::cancel_current_operation(app);
    }

    fn stop(&self, _app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {
        // Nothing to do on stop for cancel
    }
}

struct PasteLastAction;

impl ShortcutAction for PasteLastAction {
    fn start(&self, app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {
        crate::paste_last::paste_last_transcript(app);
    }

    fn stop(&self, _app: &AppHandle, _binding_id: &str, _shortcut_str: &str) {}
}

struct TestAction;

impl ShortcutAction for TestAction {
    fn start(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str) {
        log::info!(
            "Shortcut ID '{}': Started - {} (App: {})",
            binding_id,
            shortcut_str,
            app.package_info().name
        );
    }

    fn stop(&self, app: &AppHandle, binding_id: &str, shortcut_str: &str) {
        log::info!(
            "Shortcut ID '{}': Stopped - {} (App: {})",
            binding_id,
            shortcut_str,
            app.package_info().name
        );
    }
}

pub static ACTION_MAP: Lazy<HashMap<String, Arc<dyn ShortcutAction>>> = Lazy::new(|| {
    let mut map = HashMap::new();
    map.insert(
        "transcribe".to_string(),
        Arc::new(TranscribeAction {
            sessions_by_binding: Mutex::new(HashMap::new()),
        }) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "cancel".to_string(),
        Arc::new(CancelAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "paste_last".to_string(),
        Arc::new(PasteLastAction) as Arc<dyn ShortcutAction>,
    );
    map.insert(
        "test".to_string(),
        Arc::new(TestAction) as Arc<dyn ShortcutAction>,
    );
    map
});

#[cfg(test)]
mod tests {
    use super::{complete_unless_cancelled, should_use_streaming_overlay, ACTION_MAP};
    use crate::settings::OverlayStyle;
    use std::future;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn recording_uses_one_transcription_action() {
        assert!(ACTION_MAP.contains_key("transcribe"));
        assert!(!ACTION_MAP.contains_key("transcribe_with_post_process"));
    }

    #[test]
    fn completed_operation_returns_its_output() {
        let result = tauri::async_runtime::block_on(complete_unless_cancelled(
            future::ready("done"),
            || false,
        ));

        assert_eq!(result, Some("done"));
    }

    #[test]
    fn pending_operation_stops_after_cancellation() {
        let cancelled = Arc::new(AtomicBool::new(false));
        let cancelled_for_thread = Arc::clone(&cancelled);
        let cancel_thread = thread::spawn(move || {
            thread::sleep(Duration::from_millis(10));
            cancelled_for_thread.store(true, Ordering::Release);
        });

        let result = tauri::async_runtime::block_on(complete_unless_cancelled(
            future::pending::<()>(),
            || cancelled.load(Ordering::Acquire),
        ));

        cancel_thread.join().unwrap();
        assert_eq!(result, None);
    }

    #[test]
    fn live_overlay_uses_streaming_states_only_for_streaming_models() {
        assert!(should_use_streaming_overlay(OverlayStyle::Live, true));
        assert!(!should_use_streaming_overlay(OverlayStyle::Live, false));
        assert!(!should_use_streaming_overlay(OverlayStyle::Minimal, true));
        assert!(!should_use_streaming_overlay(OverlayStyle::None, true));
    }
}
