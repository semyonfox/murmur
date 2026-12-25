use super::{is_recording_basename, HistoryEntry, HistoryManager, ENTRY_COLUMNS};
use anyhow::{anyhow, Context, Result};
use chrono::Utc;
use flate2::{write::GzEncoder, Compression};
use rusqlite::Connection;
use serde::Serialize;
use specta::Type;
use std::fs;
use std::io::{ErrorKind, Read, Seek, Write};
use std::path::Path;

#[derive(Clone, Debug, Default, Serialize, Type)]
pub struct ArchiveExportSummary {
    pub entries: u64,
    pub audio_included: u64,
    pub audio_missing: u64,
}

#[derive(Serialize)]
struct HistoryArchiveEntry<'a> {
    #[serde(flatten)]
    entry: &'a HistoryEntry,
    audio: HistoryArchiveAudio,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
enum HistoryArchiveAudio {
    Included { archive_path: String, bytes: u64 },
    Missing,
}

impl HistoryManager {
    /// exports retained rows and unchanged WAV bytes without deleting originals
    ///
    /// the gzip-compressed tar contains manifest.json and recordings/<entry-id>.wav
    /// manifest version 1 preserves every HistoryEntry field, uses Unix-second
    /// timestamps, and marks audio as included with its path/size or missing
    ///
    /// JSON and audio stream through temporary files; only a finished archive is
    /// published, and an existing destination is never replaced. Returns row and
    /// audio counts so callers can distinguish complete and partial archives
    ///
    /// rows come from one SQLite read snapshot. Audio is checked as it is read,
    /// so retention can leave a row marked missing. File checks do not protect
    /// against a hostile process swapping files between inspection and opening
    pub fn export_archive(&self, destination: &Path) -> Result<ArchiveExportSummary> {
        let conn = self.get_connection()?;
        Self::export_archive_with_conn(&conn, &self.recordings_dir, destination)
    }

    pub(super) fn export_archive_with_conn(
        conn: &Connection,
        recordings_dir: &Path,
        destination: &Path,
    ) -> Result<ArchiveExportSummary> {
        let recordings_metadata =
            fs::symlink_metadata(recordings_dir).context("Cannot access recordings directory")?;
        if !recordings_metadata.file_type().is_dir() {
            return Err(anyhow!("Recordings path is not a directory"));
        }
        if destination.file_name().is_none() {
            return Err(anyhow!("Choose a file name for the export."));
        }
        match fs::symlink_metadata(destination) {
            Ok(_) => {
                return Err(anyhow!(
                    "A file with that name already exists. Choose another name."
                ))
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(error).context("Could not write to that folder. Choose another one")
            }
        }

        let parent = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let mut temporary = tempfile::Builder::new()
            .prefix(".murmur-history-")
            .suffix(".tmp")
            .tempfile_in(parent)
            .context("Cannot create temporary history archive")?;
        let mut manifest =
            tempfile::tempfile_in(parent).context("Cannot create temporary history manifest")?;
        let exported_at = Utc::now().timestamp();
        manifest.write_all(
            b"{\"format\":\"murmur-history\",\"version\":1,\"timestamp_unit\":\"unix_seconds\",\"exported_at\":",
        )?;
        serde_json::to_writer(&mut manifest, &exported_at)?;
        manifest.write_all(b",\"entries\":[")?;

        let encoder = GzEncoder::new(temporary.as_file_mut(), Compression::default());
        let mut archive = tar::Builder::new(encoder);
        let mut statement = conn.prepare(&format!(
            "SELECT {ENTRY_COLUMNS}
             FROM transcription_history ORDER BY id ASC"
        ))?;
        let rows = statement.query_map([], Self::map_history_entry)?;
        let mut summary = ArchiveExportSummary::default();
        for row in rows {
            let entry = row?;
            let audio = match open_archive_audio(recordings_dir, &entry.file_name)
                .with_context(|| format!("Cannot export audio for history entry {}", entry.id))?
            {
                Some(mut file) => {
                    // archive paths use row IDs so source names never become members
                    let archive_path = format!("recordings/{}.wav", entry.id);
                    let bytes = append_archive_file(&mut archive, &archive_path, &mut file)
                        .with_context(|| format!("Cannot archive history entry {}", entry.id))?;
                    summary.audio_included += 1;
                    HistoryArchiveAudio::Included {
                        archive_path,
                        bytes,
                    }
                }
                None => {
                    summary.audio_missing += 1;
                    HistoryArchiveAudio::Missing
                }
            };
            if summary.entries > 0 {
                manifest.write_all(b",")?;
            }
            serde_json::to_writer(
                &mut manifest,
                &HistoryArchiveEntry {
                    entry: &entry,
                    audio,
                },
            )?;
            summary.entries += 1;
        }
        manifest.write_all(b"]}")?;
        manifest.rewind()?;
        append_archive_file(&mut archive, "manifest.json", &mut manifest)?;
        let encoder = archive
            .into_inner()
            .context("Cannot finish history tar archive")?;
        encoder
            .finish()
            .context("Cannot finish history gzip stream")?;
        temporary.as_file().sync_all()?;
        // persist_noclobber also refuses a destination created while exporting
        temporary
            .persist_noclobber(destination)
            .map_err(|error| anyhow!("Cannot publish history archive: {}", error.error))?;
        Ok(summary)
    }
}

fn open_archive_audio(recordings_dir: &Path, file_name: &str) -> Result<Option<fs::File>> {
    if !is_recording_basename(file_name) {
        return Err(anyhow!("Recording filename is not a safe WAV basename"));
    }

    let source = recordings_dir.join(file_name);
    let metadata = match fs::symlink_metadata(&source) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !metadata.file_type().is_file() {
        return Err(anyhow!(
            "Recording must be a regular file, not a link or directory"
        ));
    }
    let file = match fs::File::open(&source) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if !file.metadata()?.is_file() {
        return Err(anyhow!(
            "Recording changed while opening the archive source"
        ));
    }
    Ok(Some(file))
}

fn append_archive_file<W: Write>(
    archive: &mut tar::Builder<W>,
    member: &str,
    file: &mut fs::File,
) -> Result<u64> {
    let size = file.metadata()?.len();
    let mut header = tar::Header::new_gnu();
    header.set_entry_type(tar::EntryType::Regular);
    header.set_mode(0o600);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(0);
    header.set_size(size);
    let mut contents = file.take(size);
    archive.append_data(&mut header, member, &mut contents)?;
    if contents.limit() != 0 || contents.get_ref().metadata()?.len() != size {
        return Err(anyhow!("A recording changed during the export. Wait for any dictation to finish, then try again."));
    }
    Ok(size)
}

#[cfg(test)]
mod tests;
