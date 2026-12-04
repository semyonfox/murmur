use crate::actions::process_transcription_output;
use crate::audio_toolkit::quietest_cut;
use crate::managers::{
    audio::AudioRecordingManager,
    history::{HistoryEntry, HistoryManager, HistoryWork},
    transcription::TranscriptionManager,
};
use crate::settings::SttSource;
use chrono::Local;
use rodio::{Decoder, Source};
use std::{
    fs::File,
    io::Seek,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex, MutexGuard, PoisonError,
    },
};
use tauri::{AppHandle, Emitter, State};

#[derive(Clone, serde::Serialize, specta::Type)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum LectureStatus {
    Idle,
    Recording { started_at: i64 },
    Working { progress: Option<LectureProgress> },
}

#[derive(Clone, serde::Serialize, specta::Type)]
pub struct LectureProgress {
    completed: usize,
    total: usize,
}

struct LectureRecording {
    id: i64,
    path: PathBuf,
    started_at: i64,
    work: HistoryWork,
}

enum LectureSession {
    Idle,
    Recording(LectureRecording),
    Working(Option<LectureProgress>),
}

impl LectureSession {
    fn status(&self) -> LectureStatus {
        match self {
            Self::Idle => LectureStatus::Idle,
            Self::Recording(recording) => LectureStatus::Recording {
                started_at: recording.started_at,
            },
            Self::Working(progress) => LectureStatus::Working {
                progress: progress.clone(),
            },
        }
    }
}

pub(crate) const BINDING: &str = "lecture";
const CHUNK_SAMPLES: usize = 16_000 * 120;
// each part ends at the quietest moment of its last ten seconds
const CUT_SEARCH_SAMPLES: usize = 16_000 * 10;
static SESSION: Mutex<LectureSession> = Mutex::new(LectureSession::Idle);
static FILE_SEQUENCE: AtomicU64 = AtomicU64::new(0);

fn lecture_session() -> MutexGuard<'static, LectureSession> {
    SESSION.lock().unwrap_or_else(PoisonError::into_inner)
}

struct LectureJob {
    app: AppHandle,
    reset_on_drop: bool,
}

impl LectureJob {
    fn begin(app: &AppHandle) -> Result<Self, String> {
        let mut session = lecture_session();
        if !matches!(*session, LectureSession::Idle) {
            return Err("A lecture operation is already in progress".into());
        }
        *session = LectureSession::Working(None);
        let _ = app.emit("lecture-status", session.status());
        Ok(Self::new(app))
    }

    fn new(app: &AppHandle) -> Self {
        Self {
            app: app.clone(),
            reset_on_drop: true,
        }
    }

    fn into_recording(mut self, recording: LectureRecording) {
        self.reset_on_drop = false;
        let mut session = lecture_session();
        *session = LectureSession::Recording(recording);
        let _ = self.app.emit("lecture-status", session.status());
    }
}

impl Drop for LectureJob {
    fn drop(&mut self) {
        if self.reset_on_drop {
            let mut session = lecture_session();
            *session = LectureSession::Idle;
            let _ = self.app.emit("lecture-status", session.status());
        }
    }
}

fn report_progress(app: &AppHandle, completed: usize, total: usize) {
    let mut session = lecture_session();
    *session = LectureSession::Working(Some(LectureProgress { completed, total }));
    let _ = app.emit("lecture-status", session.status());
}

fn new_file_name() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "lecture-{nanos}-{}.wav",
        FILE_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    )
}

#[tauri::command]
#[specta::specta]
pub fn start_lecture_recording(
    app: AppHandle,
    recording_manager: State<'_, Arc<AudioRecordingManager>>,
    history_manager: State<'_, Arc<HistoryManager>>,
) -> Result<i64, String> {
    let job = LectureJob::begin(&app)?;
    let name = new_file_name();
    let path = history_manager
        .get_audio_file_path(&name)
        .map_err(|e| e.to_string())?;
    recording_manager.try_start_recording_to_file(BINDING, &path)?;
    let started = Local::now();
    let title = format!("Lecture · {}", started.format("%e %b %Y, %H:%M"));
    match history_manager.save_long_entry(name, title, started.timestamp()) {
        Ok((entry, work)) => {
            job.into_recording(LectureRecording {
                id: entry.id,
                path,
                started_at: started.timestamp_millis(),
                work,
            });
            Ok(entry.id)
        }
        Err(error) => {
            let _ = recording_manager.stop_recording_file(BINDING);
            let _ = std::fs::remove_file(path);
            Err(format!("Could not save lecture: {error}"))
        }
    }
}

#[tauri::command]
#[specta::specta]
pub fn get_active_lecture() -> Result<LectureStatus, String> {
    Ok(lecture_session().status())
}

#[tauri::command]
#[specta::specta]
pub async fn finish_lecture_recording(
    app: AppHandle,
    recording_manager: State<'_, Arc<AudioRecordingManager>>,
    history_manager: State<'_, Arc<HistoryManager>>,
    transcription_manager: State<'_, Arc<TranscriptionManager>>,
) -> Result<i64, String> {
    let LectureRecording { id, path, work, .. } = {
        let mut session = lecture_session();
        match std::mem::replace(&mut *session, LectureSession::Working(None)) {
            LectureSession::Recording(recording) => {
                let _ = app.emit("lecture-status", session.status());
                recording
            }
            previous => {
                *session = previous;
                return Err("No lecture is recording".into());
            }
        }
    };
    let _job = LectureJob::new(&app);
    let result = match recording_manager.stop_recording_file(BINDING) {
        Ok(samples) if samples > 0 => {
            transcribe_long_audio(
                &app,
                &history_manager,
                &transcription_manager,
                id,
                &path,
                None,
            )
            .await
        }
        Ok(_) => Err("The recording contains no audio".into()),
        Err(error) => Err(error),
    };
    drop(work);
    history_manager.prune_after_work();
    match result {
        Ok(()) => Ok(id),
        Err(error) => Err(error_with_recovery(&history_manager, id, &path, error)),
    }
}

#[tauri::command]
#[specta::specta]
pub async fn import_lecture_audio(
    app: AppHandle,
    history_manager: State<'_, Arc<HistoryManager>>,
    transcription_manager: State<'_, Arc<TranscriptionManager>>,
    source: String,
) -> Result<i64, String> {
    let _job = LectureJob::begin(&app)?;
    let source = PathBuf::from(source);
    if !source.is_absolute() || !source.is_file() {
        return Err("Choose an audio file".into());
    }
    let name = new_file_name();
    let destination = history_manager
        .get_audio_file_path(&name)
        .map_err(|e| e.to_string())?;
    let input = source.clone();
    let output = destination.clone();
    let conversion = tauri::async_runtime::spawn_blocking(move || convert_audio(&input, &output))
        .await
        .map_err(|error| format!("Could not import audio: {error}"))
        .and_then(|result| result);
    if let Err(error) = conversion {
        let _ = std::fs::remove_file(&destination);
        return Err(error);
    }
    let title = source
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("Imported audio");
    let title = format!("Import · {}", title.chars().take(80).collect::<String>());
    let (entry, work) = match history_manager.save_long_entry(name, title, Local::now().timestamp())
    {
        Ok(saved) => saved,
        Err(error) => {
            let _ = std::fs::remove_file(&destination);
            return Err(format!("Could not save imported audio: {error}"));
        }
    };
    let result = transcribe_long_audio(
        &app,
        &history_manager,
        &transcription_manager,
        entry.id,
        &destination,
        None,
    )
    .await;
    drop(work);
    history_manager.prune_after_work();
    result
        .map(|()| entry.id)
        .map_err(|error| error_with_recovery(&history_manager, entry.id, &destination, error))
}

fn error_with_recovery(history: &HistoryManager, id: i64, path: &Path, error: String) -> String {
    if hound::WavReader::open(path).is_ok_and(|reader| reader.duration() > 0)
        && history
            .get_entry_by_id(id)
            .is_ok_and(|entry| entry.is_some())
    {
        format!("Recording saved. Retry transcription from History. {error}")
    } else {
        error
    }
}

pub async fn retry_lecture_transcription(
    app: &AppHandle,
    history: &HistoryManager,
    transcription: &Arc<TranscriptionManager>,
    previous: HistoryEntry,
    path: &Path,
    work: HistoryWork,
) -> Result<(), String> {
    let _job = LectureJob::begin(app)?;
    let result = transcribe_long_audio(
        app,
        history,
        transcription,
        previous.id,
        path,
        Some(previous),
    )
    .await;
    drop(work);
    history.prune_after_work();
    result
}

fn check_wav_length(source: &Path) -> Result<(), String> {
    let Ok(reader) = hound::WavReader::open(source) else {
        return Ok(());
    };
    // rodio ends quietly at a truncated file. bits / 8 undercounts padded samples, so complete files pass
    let declared = u64::from(reader.len()) * u64::from(reader.spec().bits_per_sample.div_ceil(8));
    let mut data = reader.into_inner();
    let start = data
        .stream_position()
        .map_err(|error| format!("Could not read audio: {error}"))?;
    let size = data
        .get_ref()
        .metadata()
        .map_err(|error| format!("Could not read audio: {error}"))?
        .len();
    if size < start + declared {
        return Err("Audio file is an incomplete WAV".into());
    }
    Ok(())
}

fn convert_audio(source: &Path, destination: &Path) -> Result<(), String> {
    check_wav_length(source)?;
    let file = File::open(source).map_err(|error| format!("Could not open audio: {error}"))?;
    let decoder =
        Decoder::try_from(file).map_err(|error| format!("Unsupported audio file: {error}"))?;
    let channels = decoder.channels() as usize;
    let sample_rate = decoder.sample_rate() as usize;
    if channels == 0 || sample_rate == 0 {
        return Err("Invalid audio format".into());
    }
    let mut writer = hound::WavWriter::create(
        destination,
        hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .map_err(|error| format!("Could not create recording: {error}"))?;
    let mut resampler = crate::audio_toolkit::audio::FrameResampler::new(
        sample_rate,
        16_000,
        std::time::Duration::from_millis(20),
    );
    let mut frame = Vec::with_capacity(channels);
    let mut mono_batch = Vec::with_capacity(4096);
    let mut write_error = None;
    let mut written = 0usize;
    let mut write = |samples: &[f32]| {
        for sample in samples {
            if write_error.is_none() {
                if let Err(error) =
                    writer.write_sample((sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
                {
                    write_error = Some(error.to_string());
                }
                written += 1;
            }
        }
    };
    for sample in decoder {
        frame.push(sample);
        if frame.len() == channels {
            let mono = frame.iter().sum::<f32>() / channels as f32;
            mono_batch.push(mono);
            if mono_batch.len() == 4096 {
                resampler.push(&mono_batch, &mut write);
                mono_batch.clear();
            }
            frame.clear();
        }
    }
    if !mono_batch.is_empty() {
        resampler.push(&mono_batch, &mut write);
    }
    resampler.finish(&mut write);
    drop(write);
    writer
        .finalize()
        .map_err(|error| format!("Could not finish recording: {error}"))?;
    if let Some(error) = write_error {
        return Err(format!("Could not save audio: {error}"));
    }
    if written == 0 {
        return Err("Audio file is empty".into());
    }
    Ok(())
}

async fn transcribe_long_audio(
    app: &AppHandle,
    history: &HistoryManager,
    transcription: &Arc<TranscriptionManager>,
    id: i64,
    path: &Path,
    previous: Option<HistoryEntry>,
) -> Result<(), String> {
    let settings = crate::settings::get_settings(app);
    let mut reader = hound::WavReader::open(path)
        .map_err(|error| format!("Could not open recording: {error}"))?;
    let spec = reader.spec();
    if spec.channels != 1 || spec.sample_rate != 16_000 || spec.bits_per_sample != 16 {
        return Err("Recording format is not 16 kHz mono WAV".into());
    }
    let total = (reader.duration() as usize).div_ceil(CHUNK_SAMPLES);
    let mut samples_iter = reader.samples::<i16>();
    report_progress(app, 0, total);
    let mut raw = String::new();
    let mut cleaned = String::new();
    let mut cleanup_succeeded = None;
    let mut prompt = None;
    let key = if settings.stt_source == SttSource::Endpoint {
        crate::cloud_stt::stored_api_key(&settings.stt_base_url).await
    } else {
        String::new()
    };
    if settings.stt_source != SttSource::Endpoint {
        transcription.initiate_model_load();
    }
    // audio after a cut, carried into the next part so no word is split
    let mut carried = Vec::new();
    let mut offset_samples = 0usize;
    for index in 0.. {
        let mut samples = std::mem::take(&mut carried);
        samples.reserve(CHUNK_SAMPLES.saturating_sub(samples.len()));
        while samples.len() < CHUNK_SAMPLES {
            match samples_iter.next() {
                Some(Ok(sample)) => samples.push(sample as f32 / i16::MAX as f32),
                Some(Err(error)) => return Err(format!("Could not read recording: {error}")),
                None => break,
            }
        }
        if samples.is_empty() {
            break;
        }
        if samples.len() == CHUNK_SAMPLES {
            carried = samples.split_off(quietest_cut(&samples, CUT_SEARCH_SAMPLES));
        }
        let part_offset = offset_samples;
        offset_samples += samples.len();
        let total = total.max(index + 1);
        let text = if settings.stt_source == SttSource::Endpoint {
            let bytes =
                crate::cloud_stt::encode_wav(&samples).map_err(|error| error.to_string())?;
            let language = (settings.selected_language != "auto")
                .then_some(settings.selected_language.as_str());
            crate::cloud_stt::transcribe_wav_piece(
                &settings.stt_base_url,
                &settings.stt_model,
                &key,
                bytes,
                language,
            )
            .await
            .map(crate::managers::transcription::Recognition::from)
            .map_err(|error| error.to_string())?
        } else {
            let manager = Arc::clone(transcription);
            tauri::async_runtime::spawn_blocking(move || manager.transcribe(samples))
                .await
                .map_err(|error| format!("Transcription task failed: {error}"))?
                .map_err(|error| error.to_string())?
        };
        if text.raw.trim().is_empty() {
            report_progress(app, index + 1, total);
            continue;
        }
        let timestamp = part_timestamp(part_offset);
        raw.push_str(&timestamp);
        raw.push_str(&text.raw);
        raw.push_str("\n\n");
        let output = process_transcription_output(app, &text, settings.post_process_enabled).await;
        cleaned.push_str(&timestamp);
        cleaned.push_str(&output.final_text);
        cleaned.push_str("\n\n");
        if let Some(succeeded) = output.cleanup_succeeded {
            cleanup_succeeded = Some(cleanup_succeeded.unwrap_or(true) && succeeded);
        }
        if output.post_process_prompt.is_some() {
            prompt = output.post_process_prompt;
        }
        if previous.is_none() {
            history
                .update_transcription(
                    id,
                    raw.clone(),
                    (cleaned != raw).then(|| cleaned.clone()),
                    prompt.clone(),
                    cleanup_succeeded,
                )
                .map_err(|error| error.to_string())?;
        }
        report_progress(app, index + 1, total);
    }
    if raw.is_empty() {
        return Err("The recording contains no speech".into());
    }
    if let Some(previous) = previous {
        let processed = (cleaned != raw).then_some(cleaned);
        history
            .update_after_retry(previous, raw, processed, prompt, cleanup_succeeded)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}

/// Where a part starts in the recording, as the `[mm:ss] ` stamp before its text.
fn part_timestamp(offset_samples: usize) -> String {
    let seconds = offset_samples / 16_000;
    format!("[{:02}:{:02}] ", seconds / 60, seconds % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_stereo_wav(path: &Path) {
        let mut writer = hound::WavWriter::create(
            path,
            hound::WavSpec {
                channels: 2,
                sample_rate: 16_000,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for _ in 0..16_000 {
            writer.write_sample(16_000i16).unwrap();
            writer.write_sample(0i16).unwrap();
        }
        writer.finalize().unwrap();
    }

    #[test]
    fn imported_stereo_wav_becomes_mono_16khz() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("input.wav");
        let output = directory.path().join("output.wav");
        write_stereo_wav(&input);
        convert_audio(&input, &output).unwrap();
        let mut reader = hound::WavReader::open(output).unwrap();
        assert_eq!(reader.spec().channels, 1);
        assert_eq!(reader.spec().sample_rate, 16_000);
        let samples: Vec<i16> = reader.samples().map(Result::unwrap).collect();
        assert!((samples.len() as i64 - 16_000).abs() <= 320);
        assert!(samples
            .iter()
            .take(100)
            .all(|sample| (*sample - 8_000).abs() < 10));
    }

    #[test]
    fn truncated_wav_fails_before_creating_output() {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("input.wav");
        let output = directory.path().join("output.wav");
        write_stereo_wav(&input);
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&input)
            .unwrap();
        file.set_len(file.metadata().unwrap().len() - 32_000)
            .unwrap();
        drop(file);

        let result = convert_audio(&input, &output);
        assert_eq!(result, Err("Audio file is an incomplete WAV".into()));
        assert!(!output.exists());
    }

    #[test]
    fn endpoint_chunk_has_valid_wav_header() {
        let bytes = crate::cloud_stt::encode_wav(&vec![0.0; CHUNK_SAMPLES]).unwrap();
        assert!(bytes.len() < 25_000_000);
        let reader = hound::WavReader::new(std::io::Cursor::new(bytes)).unwrap();
        assert_eq!(reader.duration() as usize, CHUNK_SAMPLES);
    }

    #[test]
    fn part_timestamps_follow_the_audio_offset() {
        assert_eq!(part_timestamp(0), "[00:00] ");
        assert_eq!(part_timestamp(16_000 * 117 + 8_000), "[01:57] ");
    }
}
