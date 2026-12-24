use super::HistoryManager;
use anyhow::{Context, Result};
use log::{debug, error, info};
use rusqlite::{config::DbConfig, Connection};
use rusqlite_migration::{Migrations, M};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

/// Database migrations for transcription history.
/// Each migration is applied in order. The library tracks which migrations
/// have been applied using SQLite's user_version pragma.
///
/// Note: For users upgrading from tauri-plugin-sql, initialisation
/// converts the old _sqlx_migrations table tracking to the user_version pragma,
/// ensuring migrations don't re-run on existing databases.
static MIGRATIONS: &[M] = &[
    M::up(
        "CREATE TABLE IF NOT EXISTS transcription_history (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            file_name TEXT NOT NULL,
            timestamp INTEGER NOT NULL,
            saved BOOLEAN NOT NULL DEFAULT 0,
            title TEXT NOT NULL,
            transcription_text TEXT NOT NULL
        );",
    ),
    M::up("ALTER TABLE transcription_history ADD COLUMN post_processed_text TEXT;"),
    M::up("ALTER TABLE transcription_history ADD COLUMN post_process_prompt TEXT;"),
    M::up("ALTER TABLE transcription_history ADD COLUMN post_process_requested BOOLEAN NOT NULL DEFAULT 0;"),
    M::up("ALTER TABLE transcription_history ADD COLUMN cleanup_succeeded BOOLEAN;"),
];

#[derive(Debug)]
pub(crate) struct UnsupportedHistoryVersion {
    version: i32,
    pub(crate) path: PathBuf,
}

impl std::fmt::Display for UnsupportedHistoryVersion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "History database version {} is newer than supported",
            self.version
        )
    }
}

impl std::error::Error for UnsupportedHistoryVersion {}

impl HistoryManager {
    pub(super) fn prepare_database(db_path: &Path) -> Result<Option<PathBuf>> {
        match Self::init_database(db_path) {
            Ok(()) => Ok(None),
            Err(error) if is_unusable_history_database(&error) => {
                let directory = db_path
                    .parent()
                    .context("History database has no directory")?;
                let backup = move_history_database_aside(directory)
                    .context("Could not preserve the existing history database")?;
                log::warn!(
                    "Preserved unreadable history database in {}: {error}",
                    backup.display()
                );
                Self::init_database(db_path)?;
                Ok(Some(backup))
            }
            Err(error) => Err(error),
        }
    }

    fn init_database(db_path: &Path) -> Result<()> {
        info!("Initializing database at {:?}", db_path);

        let mut conn = Connection::open(db_path)?;

        // don't checkpoint a newer database when the connection closes
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)?;
        let version_before: i32 =
            conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
        if version_before > MIGRATIONS.len() as i32 {
            return Err(UnsupportedHistoryVersion {
                version: version_before,
                path: db_path.to_path_buf(),
            }
            .into());
        }
        let legacy_version = Self::legacy_database_version(&conn, version_before)?;
        let version_before = if legacy_version > 0 {
            legacy_version
        } else {
            version_before
        };
        if version_before > MIGRATIONS.len() as i32 {
            return Err(UnsupportedHistoryVersion {
                version: version_before,
                path: db_path.to_path_buf(),
            }
            .into());
        }
        conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, false)?;
        if legacy_version > 0 {
            conn.pragma_update(None, "user_version", legacy_version)?;
            info!("Converted tauri-plugin-sql migration tracking at version {legacy_version}");
        }
        debug!("Database version before migration: {}", version_before);

        // Create migrations object and run to latest version
        let migrations = Migrations::new(MIGRATIONS.to_vec());

        // Validate migrations in debug builds
        #[cfg(debug_assertions)]
        migrations.validate().expect("Invalid migrations");

        // Apply any pending migrations
        migrations.to_latest(&mut conn)?;

        // Get version after migration
        let version_after: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;

        if version_after > version_before {
            info!(
                "Database migrated from version {} to {}",
                version_before, version_after
            );
        } else {
            debug!("Database already at latest version {}", version_after);
        }

        Ok(())
    }

    fn legacy_database_version(conn: &Connection, current_version: i32) -> Result<i32> {
        let has_sqlx_migrations: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name='_sqlx_migrations'",
            [],
            |row| row.get(0),
        )?;

        if !has_sqlx_migrations || current_version > 0 {
            return Ok(0);
        }

        Ok(conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM _sqlx_migrations WHERE success = 1",
                [],
                |row| row.get(0),
            )
            .unwrap_or(0))
    }
}

fn is_unusable_history_database(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        cause
            .downcast_ref::<rusqlite::Error>()
            .is_some_and(|error| {
                matches!(
                    error.sqlite_error_code(),
                    Some(rusqlite::ErrorCode::DatabaseCorrupt | rusqlite::ErrorCode::NotADatabase)
                )
            })
    })
}

fn move_history_database_aside(directory: &Path) -> std::io::Result<PathBuf> {
    let backup = tempfile::Builder::new()
        .prefix("history-recovery-")
        .tempdir_in(directory)?
        .keep();
    let mut moved = Vec::new();
    // move the database last so a sidecar failure can leave the main file in place
    for name in [
        "history.db-wal",
        "history.db-shm",
        "history.db-journal",
        "history.db",
    ] {
        if let Err(error) = fs::rename(directory.join(name), backup.join(name)) {
            if name != "history.db" && error.kind() == ErrorKind::NotFound {
                continue;
            }
            for moved_name in moved {
                if let Err(rollback) =
                    fs::rename(backup.join(moved_name), directory.join(moved_name))
                {
                    error!(
                        "Could not restore {moved_name} from {}: {rollback}",
                        backup.display()
                    );
                }
            }
            return Err(error);
        }
        moved.push(name);
    }
    Ok(backup)
}
