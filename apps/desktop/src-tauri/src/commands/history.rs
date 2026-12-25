use crate::actions::process_transcription_output;
use crate::managers::{
    history::{ArchiveExportSummary, HistoryManager, HistoryStats, PaginatedHistory},
    transcription::TranscriptionManager,
};
use crate::settings::SttSource;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::{AppHandle, State};

#[tauri::command]
#[specta::specta]
pub async fn get_history_entries(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    cursor: Option<i64>,
    limit: Option<usize>,
) -> Result<PaginatedHistory, String> {
    history_manager
        .get_history_entries(cursor, limit)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn get_history_stats(
    history_manager: State<'_, Arc<HistoryManager>>,
) -> Result<HistoryStats, String> {
    let manager = Arc::clone(&history_manager);
    tauri::async_runtime::spawn_blocking(move || manager.get_stats())
        .await
        .map_err(|error| format!("Could not calculate statistics: {error}"))?
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn suggest_dictionary_words(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
) -> Result<Vec<String>, String> {
    let settings = crate::settings::get_settings(&app);
    let mut known = settings.custom_words;
    known.extend(settings.dismissed_word_suggestions);
    let manager = Arc::clone(&history_manager);
    tauri::async_runtime::spawn_blocking(move || manager.suggest_words(&known))
        .await
        .map_err(|error| format!("Could not look for word suggestions: {error}"))?
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub fn dismiss_dictionary_suggestion(app: AppHandle, word: String) -> Result<(), String> {
    let mut settings = crate::settings::get_settings(&app);
    if !settings.dismissed_word_suggestions.contains(&word) {
        settings.dismissed_word_suggestions.push(word);
        crate::settings::write_settings(&app, settings);
    }
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn export_history_archive(
    history_manager: State<'_, Arc<HistoryManager>>,
    destination: String,
) -> Result<ArchiveExportSummary, String> {
    let destination = PathBuf::from(destination);
    if !destination.is_absolute() {
        return Err("Choose a folder and file name for the export.".to_string());
    }
    let manager = Arc::clone(&history_manager);
    tauri::async_runtime::spawn_blocking(move || manager.export_archive(&destination))
        .await
        .map_err(|_| {
            "The export stopped before it finished. Your history is unchanged. Try again."
                .to_string()
        })?
        .map_err(|error| error.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn toggle_history_entry_saved(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
) -> Result<(), String> {
    history_manager
        .toggle_saved_status(id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn get_audio_file_path(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    file_name: String,
) -> Result<String, String> {
    let path = history_manager
        .get_audio_file_path(&file_name)
        .map_err(|e| e.to_string())?;
    path.to_str()
        .ok_or_else(|| "Invalid file path".to_string())
        .map(|s| s.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn delete_history_entry(
    _app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    id: i64,
) -> Result<(), String> {
    history_manager
        .delete_entry(id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
#[specta::specta]
pub async fn retry_history_entry_transcription(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    transcription_manager: State<'_, Arc<TranscriptionManager>>,
    id: i64,
) -> Result<(), String> {
    let work = history_manager
        .begin_entry_work(id)
        .map_err(|error| error.to_string())?;
    let entry = history_manager
        .get_entry_by_id(id)
        .map_err(|e| e.to_string())?
        .ok_or_else(|| {
            format!(
                "Dictation {} is no longer in History. Reopen History to refresh the list.",
                id
            )
        })?;

    let audio_path = history_manager
        .get_audio_file_path(&entry.file_name)
        .map_err(|e| e.to_string())?;
    if entry.file_name.starts_with("lecture-") {
        return super::lectures::retry_lecture_transcription(
            &app,
            &history_manager,
            &transcription_manager,
            entry,
            &audio_path,
            work,
        )
        .await;
    }
    let settings = crate::settings::get_settings(&app);
    let samples = crate::audio_toolkit::read_wav_samples(&audio_path)
        .map_err(|error| format!("Could not read the saved recording ({error}). The file may have been moved or deleted."))?;
    if samples.is_empty() {
        return Err("This recording is empty, so there is nothing to turn into text.".into());
    }
    let transcription = if settings.stt_source == SttSource::Endpoint {
        let key = crate::cloud_stt::stored_api_key(&settings.stt_base_url).await;
        let language =
            (settings.selected_language != "auto").then_some(settings.selected_language.as_str());
        crate::cloud_stt::transcribe_samples(
            &settings.stt_base_url,
            &settings.stt_model,
            &key,
            &samples,
            language,
        )
        .await
        .map(crate::managers::transcription::Recognition::from)
        .map_err(|error| error.to_string())?
    } else {
        transcription_manager.initiate_model_load();
        let tm = Arc::clone(&transcription_manager);
        tauri::async_runtime::spawn_blocking(move || tm.transcribe(samples))
            .await
            .map_err(|e| {
                format!(
                    "Murmur hit a fault while making the text ({}). Restart it, then try again.",
                    e
                )
            })?
            .map_err(|e| e.to_string())?
    };

    if transcription.raw.trim().is_empty() {
        return Err(
            "No speech was found in this recording. Play it to check, then dictate again."
                .to_string(),
        );
    }

    let processed =
        process_transcription_output(&app, &transcription, entry.post_process_requested).await;
    let result = history_manager
        .update_after_retry(
            entry,
            transcription.raw,
            processed.post_processed_text,
            processed.post_process_prompt,
            processed.cleanup_succeeded,
        )
        .map_err(|e| e.to_string());
    drop(work);
    history_manager.prune_after_work();
    result
}

#[tauri::command]
#[specta::specta]
pub async fn update_history_limit(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    limit: usize,
) -> Result<(), String> {
    let mut settings = crate::settings::get_settings(&app);
    settings.history_limit = limit;
    crate::settings::write_settings(&app, settings);

    history_manager
        .cleanup_old_entries()
        .map_err(|e| e.to_string())?;

    Ok(())
}

#[tauri::command]
#[specta::specta]
pub async fn update_recording_retention_period(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    period: String,
) -> Result<(), String> {
    use crate::settings::RecordingRetentionPeriod;

    let retention_period = match period.as_str() {
        "never" => RecordingRetentionPeriod::Never,
        "preserve_limit" => RecordingRetentionPeriod::PreserveLimit,
        "days_3" | "days3" => RecordingRetentionPeriod::Days3,
        "weeks_2" | "weeks2" => RecordingRetentionPeriod::Weeks2,
        "months_3" | "months3" => RecordingRetentionPeriod::Months3,
        _ => return Err(format!("Invalid retention period: {}", period)),
    };

    let mut settings = crate::settings::get_settings(&app);
    settings.recording_retention_period = retention_period;
    crate::settings::write_settings(&app, settings);

    history_manager
        .cleanup_old_entries()
        .map_err(|e| e.to_string())?;

    Ok(())
}
