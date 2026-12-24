use super::{is_recording_basename, HistoryManager};
use anyhow::Result;
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, Utc};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct HistoryWeekStats {
    /// monday in the device's local timezone, formatted as YYYY-MM-DD
    pub week_start: String,
    pub words: u64,
    pub recording_seconds: f64,
    /// raw transcript words per minute of saved audio after capture filtering
    pub recorded_wpm: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct HistoryStats {
    /// words in the final text, after cleanup when available
    pub total_words: u64,
    pub transcription_count: u64,
    pub recordings_with_duration: u64,
    pub recording_seconds: f64,
    /// raw transcript words per minute of saved audio after capture filtering
    pub recorded_wpm: Option<f64>,
    pub this_week_words: u64,
    pub previous_week_words: u64,
    /// current week to date compared with the full previous calendar week
    pub week_over_week_percent: Option<f64>,
    pub weeks: Vec<HistoryWeekStats>,
}

#[derive(Default)]
struct StatsBucket {
    words: u64,
    spoken_words_with_audio: u64,
    recording_seconds: f64,
}

impl StatsBucket {
    fn recorded_wpm(&self) -> Option<f64> {
        (self.recording_seconds > 0.0)
            .then(|| self.spoken_words_with_audio as f64 * 60.0 / self.recording_seconds)
    }
}

impl HistoryManager {
    /// statistics reflect retained history, since deleted entries cannot contribute
    pub fn get_stats(&self) -> Result<HistoryStats> {
        let conn = self.get_connection()?;
        Self::get_stats_with_conn(&conn, &self.recordings_dir, Local::now().date_naive())
    }

    pub(super) fn get_stats_with_conn(
        conn: &Connection,
        recordings_dir: &Path,
        today: NaiveDate,
    ) -> Result<HistoryStats> {
        let current_week_start =
            today - Duration::days(today.weekday().num_days_from_monday() as i64);
        let previous_week_start = current_week_start - Duration::days(7);
        let mut weeks: BTreeMap<NaiveDate, StatsBucket> = BTreeMap::new();
        let mut total = StatsBucket::default();
        let mut transcription_count = 0;
        let mut recordings_with_duration = 0;

        let mut stmt = conn.prepare(
            "SELECT file_name, timestamp, transcription_text, post_processed_text
             FROM transcription_history
             WHERE title NOT LIKE 'Lecture · %' AND title NOT LIKE 'Import · %'",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;

        for row in rows {
            let (file_name, timestamp, raw_text, processed_text) = row?;
            let final_text = processed_text.as_deref().unwrap_or(&raw_text);
            let words = count_words(final_text);
            if words == 0 {
                continue;
            }

            let Some(local_date) = DateTime::<Utc>::from_timestamp(timestamp, 0)
                .map(|time| time.with_timezone(&Local).date_naive())
            else {
                continue;
            };
            let week_start =
                local_date - Duration::days(local_date.weekday().num_days_from_monday() as i64);
            let week = weeks.entry(week_start).or_default();
            week.words += words;
            total.words += words;
            transcription_count += 1;

            // audio may be absent after manual cleanup or migration, so only read headers
            if let Some(seconds) = recording_duration_seconds(recordings_dir, &file_name) {
                let raw_words = count_words(&raw_text);
                if raw_words > 0 {
                    week.spoken_words_with_audio += raw_words;
                    week.recording_seconds += seconds;
                    total.spoken_words_with_audio += raw_words;
                    total.recording_seconds += seconds;
                    recordings_with_duration += 1;
                }
            }
        }

        let this_week_words = weeks.get(&current_week_start).map_or(0, |week| week.words);
        let previous_week_words = weeks.get(&previous_week_start).map_or(0, |week| week.words);
        let week_over_week_percent = (previous_week_words > 0).then(|| {
            (this_week_words as f64 - previous_week_words as f64) * 100.0
                / previous_week_words as f64
        });

        Ok(HistoryStats {
            total_words: total.words,
            transcription_count,
            recordings_with_duration,
            recording_seconds: total.recording_seconds,
            recorded_wpm: total.recorded_wpm(),
            this_week_words,
            previous_week_words,
            week_over_week_percent,
            weeks: weeks
                .into_iter()
                .map(|(week_start, bucket)| HistoryWeekStats {
                    week_start: week_start.to_string(),
                    words: bucket.words,
                    recording_seconds: bucket.recording_seconds,
                    recorded_wpm: bucket.recorded_wpm(),
                })
                .collect(),
        })
    }
}

pub(super) fn count_words(text: &str) -> u64 {
    text.split_whitespace()
        .filter(|part| part.chars().any(char::is_alphanumeric))
        .count() as u64
}

pub(super) fn recording_duration_seconds(recordings_dir: &Path, file_name: &str) -> Option<f64> {
    if !is_recording_basename(file_name) {
        return None;
    }

    let reader = hound::WavReader::open(recordings_dir.join(file_name)).ok()?;
    let sample_rate = reader.spec().sample_rate;
    (sample_rate > 0 && reader.duration() > 0)
        .then(|| reader.duration() as f64 / sample_rate as f64)
}
