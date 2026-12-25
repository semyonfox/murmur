mod archive;
mod database;
mod retention;
mod stats;
mod suggestions;

pub use archive::ArchiveExportSummary;
pub(crate) use database::UnsupportedHistoryVersion;
pub use stats::HistoryStats;

use anyhow::{anyhow, Result};
use chrono::{DateTime, Local, Utc};
use log::{debug, error};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use specta::Type;
use std::collections::HashSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use tauri::AppHandle;
use tauri_specta::Event;

/// The columns [`HistoryManager::map_history_entry`] reads.
const ENTRY_COLUMNS: &str = "id, file_name, timestamp, saved, title, transcription_text, \
    post_processed_text, post_process_prompt, post_process_requested, cleanup_succeeded";

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct PaginatedHistory {
    pub entries: Vec<HistoryEntry>,
    pub has_more: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
#[serde(tag = "action")]
pub enum HistoryUpdatePayload {
    #[serde(rename = "added")]
    Added { entry: HistoryEntry },
    #[serde(rename = "updated")]
    Updated { entry: HistoryEntry },
    #[serde(rename = "deleted")]
    Deleted { id: i64 },
    #[serde(rename = "toggled")]
    Toggled { id: i64 },
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct HistoryEntry {
    pub id: i64,
    pub file_name: String,
    pub timestamp: i64,
    pub saved: bool,
    pub title: String,
    pub transcription_text: String,
    pub post_processed_text: Option<String>,
    pub post_process_prompt: Option<String>,
    pub post_process_requested: bool,
    pub cleanup_succeeded: Option<bool>,
}

impl HistoryEntry {
    pub fn final_text(&self) -> &str {
        self.post_processed_text
            .as_deref()
            .unwrap_or(&self.transcription_text)
    }

    fn with_retry(
        mut self,
        raw: String,
        processed: Option<String>,
        prompt: Option<String>,
        cleanup_succeeded: Option<bool>,
    ) -> Self {
        // a lecture can have a successful part and still report a cleanup failure
        let keep_previous = cleanup_succeeded == Some(false)
            && raw.trim() == self.transcription_text.trim()
            && (self.cleanup_succeeded == Some(true)
                || (prompt.is_none()
                    && (self.post_process_prompt.is_some()
                        || self
                            .cleanup_succeeded
                            .unwrap_or(self.post_process_requested))
                    && self.post_processed_text.as_deref().is_some_and(|text| {
                        !text.trim().is_empty() && text.trim() != self.transcription_text.trim()
                    })));
        self.transcription_text = raw;
        if !keep_previous {
            self.post_processed_text = processed;
            self.post_process_prompt = prompt;
            self.cleanup_succeeded = cleanup_succeeded;
        }
        self
    }
}

pub struct HistoryManager {
    app_handle: AppHandle,
    recordings_dir: PathBuf,
    db_path: PathBuf,
    active_entries: Arc<Mutex<HashSet<i64>>>,
}

pub struct HistoryWork {
    id: i64,
    active_entries: Arc<Mutex<HashSet<i64>>>,
}

impl Drop for HistoryWork {
    fn drop(&mut self) {
        self.active_entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id);
    }
}

impl HistoryManager {
    pub fn new(app_handle: &AppHandle) -> Result<(Self, Option<PathBuf>)> {
        let app_data_dir = crate::portable::app_data_dir(app_handle)?;
        let recordings_dir = app_data_dir.join("recordings");
        let db_path = app_data_dir.join("history.db");

        if !recordings_dir.exists() {
            fs::create_dir_all(&recordings_dir)?;
            debug!("Created recordings directory: {:?}", recordings_dir);
        }

        let manager = Self {
            app_handle: app_handle.clone(),
            recordings_dir,
            db_path,
            active_entries: Arc::default(),
        };

        let backup = Self::prepare_database(&manager.db_path)?;
        manager.prune_after_work();
        Ok((manager, backup))
    }

    fn get_connection(&self) -> Result<Connection> {
        Ok(Connection::open(&self.db_path)?)
    }

    fn map_history_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
        Ok(HistoryEntry {
            id: row.get("id")?,
            file_name: row.get("file_name")?,
            timestamp: row.get("timestamp")?,
            saved: row.get("saved")?,
            title: row.get("title")?,
            transcription_text: row.get("transcription_text")?,
            post_processed_text: row.get("post_processed_text")?,
            post_process_prompt: row.get("post_process_prompt")?,
            post_process_requested: row.get("post_process_requested")?,
            cleanup_succeeded: row.get("cleanup_succeeded")?,
        })
    }

    pub fn recordings_dir(&self) -> &std::path::Path {
        &self.recordings_dir
    }

    /// Save a new history entry to the database.
    /// The WAV file should already have been written to the recordings directory.
    pub fn save_entry(
        &self,
        file_name: String,
        transcription_text: String,
        post_process_requested: bool,
        post_processed_text: Option<String>,
        post_process_prompt: Option<String>,
        cleanup_succeeded: Option<bool>,
    ) -> Result<HistoryEntry> {
        let timestamp = Utc::now().timestamp();
        let title = self.format_timestamp_title(timestamp);

        let conn = self.get_connection()?;
        conn.execute(
            "INSERT INTO transcription_history (
                file_name,
                timestamp,
                saved,
                title,
                transcription_text,
                post_processed_text,
                post_process_prompt,
                post_process_requested,
                cleanup_succeeded
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                &file_name,
                timestamp,
                false,
                &title,
                &transcription_text,
                &post_processed_text,
                &post_process_prompt,
                post_process_requested,
                cleanup_succeeded,
            ],
        )?;

        let entry = HistoryEntry {
            id: conn.last_insert_rowid(),
            file_name,
            timestamp,
            saved: false,
            title,
            transcription_text,
            post_processed_text,
            post_process_prompt,
            post_process_requested,
            cleanup_succeeded,
        };

        debug!("Saved history entry with id {}", entry.id);

        if let Err(e) = (HistoryUpdatePayload::Added {
            entry: entry.clone(),
        })
        .emit(&self.app_handle)
        {
            error!("Failed to emit history-updated event: {}", e);
        }

        if let Err(error) = self.cleanup_old_entries() {
            error!("Could not prune history after saving an entry: {error}");
        }

        Ok(entry)
    }

    pub fn begin_entry_work(&self, id: i64) -> Result<HistoryWork> {
        if !self
            .active_entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id)
        {
            return Err(anyhow!("This recording is already in use"));
        }
        Ok(HistoryWork {
            id,
            active_entries: Arc::clone(&self.active_entries),
        })
    }

    pub fn prune_after_work(&self) {
        if let Err(error) = self.cleanup_old_entries() {
            error!("Could not prune history: {error}");
        }
    }

    pub fn save_long_entry(
        &self,
        file_name: String,
        title: String,
        timestamp: i64,
    ) -> Result<(HistoryEntry, HistoryWork)> {
        let conn = self.get_connection()?;
        // retention must see the active id as soon as the row is visible
        let mut active = self
            .active_entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        conn.execute(
            "INSERT INTO transcription_history (file_name, timestamp, saved, title, transcription_text, post_process_requested) VALUES (?1, ?2, 0, ?3, '', 0)",
            params![&file_name, timestamp, &title],
        )?;
        let entry = HistoryEntry {
            id: conn.last_insert_rowid(),
            file_name,
            timestamp,
            saved: false,
            title,
            transcription_text: String::new(),
            post_processed_text: None,
            post_process_prompt: None,
            post_process_requested: false,
            cleanup_succeeded: None,
        };
        active.insert(entry.id);
        drop(active);
        let work = HistoryWork {
            id: entry.id,
            active_entries: Arc::clone(&self.active_entries),
        };
        if let Err(error) = (HistoryUpdatePayload::Added {
            entry: entry.clone(),
        })
        .emit(&self.app_handle)
        {
            log::error!("Failed to emit history event: {error}");
        }
        Ok((entry, work))
    }

    pub fn update_after_retry(
        &self,
        previous: HistoryEntry,
        raw: String,
        processed: Option<String>,
        prompt: Option<String>,
        cleanup_succeeded: Option<bool>,
    ) -> Result<()> {
        let updated = previous.with_retry(raw, processed, prompt, cleanup_succeeded);
        self.update_transcription(
            updated.id,
            updated.transcription_text,
            updated.post_processed_text,
            updated.post_process_prompt,
            updated.cleanup_succeeded,
        )
    }

    pub fn update_transcription(
        &self,
        id: i64,
        transcription_text: String,
        post_processed_text: Option<String>,
        post_process_prompt: Option<String>,
        cleanup_succeeded: Option<bool>,
    ) -> Result<()> {
        let conn = self.get_connection()?;
        let entry = conn
            .query_row(
                &format!(
                    "UPDATE transcription_history
             SET transcription_text = ?1,
                 post_processed_text = ?2,
                 post_process_prompt = ?3,
                 cleanup_succeeded = ?4
             WHERE id = ?5
             RETURNING {ENTRY_COLUMNS}"
                ),
                params![
                    transcription_text,
                    post_processed_text,
                    post_process_prompt,
                    cleanup_succeeded,
                    id
                ],
                Self::map_history_entry,
            )
            .optional()?
            .ok_or_else(|| anyhow!("History entry {id} not found"))?;

        if let Err(error) = (HistoryUpdatePayload::Updated { entry }).emit(&self.app_handle) {
            error!("Failed to emit history update: {error}");
        }
        Ok(())
    }

    pub async fn get_history_entries(
        &self,
        cursor: Option<i64>,
        limit: Option<usize>,
    ) -> Result<PaginatedHistory> {
        let conn = self.get_connection()?;
        let limit = limit.map(|l| l.min(100));

        let mut entries: Vec<HistoryEntry> = match (cursor, limit) {
            (Some(cursor_id), Some(lim)) => {
                let fetch_count = (lim + 1) as i64;
                let mut stmt = conn.prepare(&format!(
                    "SELECT {ENTRY_COLUMNS}
                     FROM transcription_history
                     WHERE id < ?1
                     ORDER BY id DESC
                     LIMIT ?2"
                ))?;
                let result = stmt
                    .query_map(params![cursor_id, fetch_count], Self::map_history_entry)?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                result
            }
            (None, Some(lim)) => {
                let fetch_count = (lim + 1) as i64;
                let mut stmt = conn.prepare(&format!(
                    "SELECT {ENTRY_COLUMNS}
                     FROM transcription_history
                     ORDER BY id DESC
                     LIMIT ?1"
                ))?;
                let result = stmt
                    .query_map(params![fetch_count], Self::map_history_entry)?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                result
            }
            (_, None) => {
                let mut stmt = conn.prepare(&format!(
                    "SELECT {ENTRY_COLUMNS}
                     FROM transcription_history
                     ORDER BY id DESC"
                ))?;
                let result = stmt
                    .query_map([], Self::map_history_entry)?
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                result
            }
        };

        let has_more = limit.is_some_and(|lim| entries.len() > lim);
        if has_more {
            entries.pop();
        }

        Ok(PaginatedHistory { entries, has_more })
    }

    #[cfg(test)]
    fn get_latest_entry_with_conn(conn: &Connection) -> Result<Option<HistoryEntry>> {
        let mut stmt = conn.prepare(&format!(
            "SELECT {ENTRY_COLUMNS}
             FROM transcription_history
             ORDER BY timestamp DESC
             LIMIT 1"
        ))?;

        let entry = stmt.query_row([], Self::map_history_entry).optional()?;
        Ok(entry)
    }

    /// Get the latest entry with non-blank final dictation text.
    pub fn get_latest_completed_entry(&self) -> Result<Option<HistoryEntry>> {
        let conn = self.get_connection()?;
        Self::get_latest_completed_entry_with_conn(&conn)
    }

    fn get_latest_completed_entry_with_conn(conn: &Connection) -> Result<Option<HistoryEntry>> {
        let mut stmt = conn.prepare(&format!(
            "SELECT {ENTRY_COLUMNS}
             FROM transcription_history
             WHERE COALESCE(post_processed_text, transcription_text) != ''
               AND title NOT LIKE 'Lecture · %' AND title NOT LIKE 'Import · %'
             ORDER BY timestamp DESC"
        ))?;

        let mut rows = stmt.query_map([], Self::map_history_entry)?;
        let entry = rows.find_map(|entry| match entry {
            Ok(entry) if entry.final_text().trim().is_empty() => None,
            entry => Some(entry),
        });
        Ok(entry.transpose()?)
    }

    pub async fn toggle_saved_status(&self, id: i64) -> Result<()> {
        let conn = self.get_connection()?;

        let current_saved: bool = conn.query_row(
            "SELECT saved FROM transcription_history WHERE id = ?1",
            params![id],
            |row| row.get("saved"),
        )?;

        let new_saved = !current_saved;

        conn.execute(
            "UPDATE transcription_history SET saved = ?1 WHERE id = ?2",
            params![new_saved, id],
        )?;

        debug!("Toggled saved status for entry {}: {}", id, new_saved);

        if let Err(e) = (HistoryUpdatePayload::Toggled { id }).emit(&self.app_handle) {
            error!("Failed to emit history-updated event: {}", e);
        }

        Ok(())
    }

    pub fn get_audio_file_path(&self, file_name: &str) -> Result<PathBuf> {
        if !is_recording_basename(file_name) {
            return Err(anyhow!("Recording filename is not a safe WAV basename"));
        }
        let path = self.recordings_dir.join(file_name);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if !metadata.file_type().is_file() => {
                Err(anyhow!("Recording must be a regular file"))
            }
            Ok(_) => Ok(path),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(path),
            Err(error) => Err(error.into()),
        }
    }

    pub fn get_entry_by_id(&self, id: i64) -> Result<Option<HistoryEntry>> {
        let conn = self.get_connection()?;
        let mut stmt = conn.prepare(&format!(
            "SELECT {ENTRY_COLUMNS}
             FROM transcription_history
             WHERE id = ?1"
        ))?;

        let entry = stmt.query_row([id], Self::map_history_entry).optional()?;

        Ok(entry)
    }

    pub async fn delete_entry(&self, id: i64) -> Result<()> {
        let conn = self.get_connection()?;
        let file_name: Option<String> = {
            let active = self
                .active_entries
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if active.contains(&id) {
                return Err(anyhow!("This recording is in use"));
            }
            conn.query_row(
                "DELETE FROM transcription_history WHERE id = ?1 RETURNING file_name",
                [id],
                |row| row.get(0),
            )
            .optional()?
        };
        if let Some(file_name) = file_name {
            self.finish_entry_deletion(id, &file_name);
        }
        Ok(())
    }

    fn finish_entry_deletion(&self, id: i64, file_name: &str) {
        if let Ok(path) = self.get_audio_file_path(file_name) {
            if let Err(error) = fs::remove_file(path) {
                if error.kind() != ErrorKind::NotFound {
                    error!("Could not delete recording {file_name}: {error}");
                }
            }
        }
        if let Err(error) = (HistoryUpdatePayload::Deleted { id }).emit(&self.app_handle) {
            error!("Failed to emit history deletion: {error}");
        }
    }

    fn format_timestamp_title(&self, timestamp: i64) -> String {
        if let Some(utc_datetime) = DateTime::from_timestamp(timestamp, 0) {
            let local_datetime = utc_datetime.with_timezone(&Local);
            local_datetime.format("%B %e, %Y - %l:%M%p").to_string()
        } else {
            format!("Recording {}", timestamp)
        }
    }
}

fn is_recording_basename(file_name: &str) -> bool {
    let path = Path::new(file_name);
    let mut components = path.components();
    matches!(
        (components.next(), components.next()),
        (Some(Component::Normal(_)), None)
    ) && !file_name
        .chars()
        .any(|character| character.is_control() || "/\\:<>\"|?*".contains(character))
        && path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("wav"))
}

#[cfg(test)]
mod tests;
