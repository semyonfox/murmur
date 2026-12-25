use super::stats::{count_words, recording_duration_seconds};
use super::*;
use chrono::{NaiveDate, TimeZone};
use hound::{SampleFormat, WavSpec, WavWriter};
use rusqlite::config::DbConfig;

#[test]
fn lecture_retry_keeps_successful_cleanup_when_retry_fails_and_raw_matches() {
    let raw = "[00:00] first part\n\n[02:00] second part";
    let previous_text = "[00:00] First part.\n\n[02:00] Second part.";
    let previous = HistoryEntry {
        id: 1,
        file_name: "lecture-1.wav".into(),
        timestamp: 0,
        saved: false,
        title: "Lecture".into(),
        transcription_text: raw.into(),
        post_processed_text: Some(previous_text.into()),
        post_process_prompt: Some("Previous prompt".into()),
        post_process_requested: false,
        cleanup_succeeded: Some(true),
    };

    let failed = previous
        .clone()
        .with_retry(raw.into(), None, None, Some(false));
    assert_eq!(failed.final_text(), previous_text);
    assert_eq!(
        failed.post_process_prompt.as_deref(),
        Some("Previous prompt")
    );
    assert_eq!(failed.cleanup_succeeded, Some(true));

    let mixed_text = "[00:00] First part!\n\n[02:00] second part";
    let mixed = previous.clone().with_retry(
        raw.into(),
        Some(mixed_text.into()),
        Some("New prompt".into()),
        Some(false),
    );
    assert_eq!(mixed.final_text(), previous_text);
    assert_eq!(
        mixed.post_process_prompt.as_deref(),
        Some("Previous prompt")
    );
    assert_eq!(mixed.cleanup_succeeded, Some(true));

    let previous_partial = HistoryEntry {
        post_processed_text: Some("[00:00] first part\n\n[02:00] Second part.".into()),
        cleanup_succeeded: Some(false),
        ..previous.clone()
    };
    let mixed_after_partial = previous_partial.with_retry(
        raw.into(),
        Some(mixed_text.into()),
        Some("New prompt".into()),
        Some(false),
    );
    assert_eq!(mixed_after_partial.final_text(), mixed_text);
    assert_eq!(mixed_after_partial.cleanup_succeeded, Some(false));

    let changed_raw = "[00:00] first part";
    let changed = previous.with_retry(changed_raw.into(), None, None, Some(false));
    assert_eq!(changed.final_text(), changed_raw);
    assert_eq!(changed.cleanup_succeeded, Some(false));
}

#[test]
fn startup_preserves_unreadable_database_and_opens_an_empty_history() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.db");
    let contents = b"This is not SQLite";
    fs::write(&path, contents).unwrap();

    let backup = HistoryManager::prepare_database(&path).unwrap().unwrap();

    assert_eq!(fs::read(backup.join("history.db")).unwrap(), contents);
    let conn = Connection::open(path).unwrap();
    let rows: i64 = conn
        .query_row("SELECT count(*) FROM transcription_history", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(rows, 0);
}

#[test]
fn startup_leaves_newer_database_and_wal_in_place() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.db");
    let wal = path.with_extension("db-wal");
    let conn = Connection::open(&path).unwrap();
    conn.set_db_config(DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true)
        .unwrap();
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA user_version = 500;")
        .unwrap();
    drop(conn);
    let before = fs::read(&path).unwrap();
    let wal_before = fs::read(&wal).unwrap();

    let error = HistoryManager::prepare_database(&path).unwrap_err();

    let newer_database = error.downcast_ref::<UnsupportedHistoryVersion>().unwrap();
    assert_eq!(newer_database.path, path);
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(fs::read(&wal).unwrap(), wal_before);
}

pub(super) fn setup_conn() -> Connection {
    let conn = Connection::open_in_memory().expect("open in-memory db");
    conn.execute_batch(
        "CREATE TABLE transcription_history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                file_name TEXT NOT NULL,
                timestamp INTEGER NOT NULL,
                saved BOOLEAN NOT NULL DEFAULT 0,
                title TEXT NOT NULL,
                transcription_text TEXT NOT NULL,
                post_processed_text TEXT,
                post_process_prompt TEXT,
                post_process_requested BOOLEAN NOT NULL DEFAULT 0,
                cleanup_succeeded BOOLEAN
            );",
    )
    .expect("create transcription_history table");
    conn
}

pub(super) fn insert_entry(
    conn: &Connection,
    timestamp: i64,
    text: &str,
    post_processed: Option<&str>,
) {
    conn.execute(
        "INSERT INTO transcription_history (
                file_name,
                timestamp,
                saved,
                title,
                transcription_text,
                post_processed_text,
                post_process_prompt,
                post_process_requested
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            format!("handy-{}.wav", timestamp),
            timestamp,
            false,
            format!("Recording {}", timestamp),
            text,
            post_processed,
            Option::<String>::None,
            false,
        ],
    )
    .expect("insert history entry");
}

#[test]
fn get_latest_entry_returns_none_when_empty() {
    let conn = setup_conn();
    let entry = HistoryManager::get_latest_entry_with_conn(&conn).expect("fetch latest entry");
    assert!(entry.is_none());
}

#[test]
fn get_latest_entry_returns_newest_entry() {
    let conn = setup_conn();
    insert_entry(&conn, 100, "first", None);
    insert_entry(&conn, 200, "second", Some("processed"));

    let entry = HistoryManager::get_latest_entry_with_conn(&conn)
        .expect("fetch latest entry")
        .expect("entry exists");

    assert_eq!(entry.timestamp, 200);
    assert_eq!(entry.transcription_text, "second");
    assert_eq!(entry.post_processed_text.as_deref(), Some("processed"));
}

#[test]
fn get_latest_completed_entry_skips_empty_entries() {
    let conn = setup_conn();
    insert_entry(&conn, 100, "completed", None);
    insert_entry(&conn, 200, "", None);
    insert_entry(&conn, 300, "uh", Some(""));
    insert_entry(&conn, 400, "um", Some("\t\n\u{a0}"));

    let entry = HistoryManager::get_latest_completed_entry_with_conn(&conn)
        .expect("fetch latest completed entry")
        .expect("completed entry exists");

    assert_eq!(entry.timestamp, 100);
    assert_eq!(entry.transcription_text, "completed");
}

fn local_noon_timestamp(year: i32, month: u32, day: u32) -> i64 {
    let date = NaiveDate::from_ymd_opt(year, month, day).expect("valid date");
    Local
        .from_local_datetime(&date.and_hms_opt(12, 0, 0).expect("valid time"))
        .single()
        .expect("local noon")
        .timestamp()
}

pub(super) fn write_wav(path: &Path, seconds: u32) {
    let spec = WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: SampleFormat::Int,
    };
    let mut writer = WavWriter::create(path, spec).expect("create wav");
    for _ in 0..(seconds * spec.sample_rate) {
        writer.write_sample(0_i16).expect("write sample");
    }
    writer.finalize().expect("finalize wav");
}

#[test]
fn stats_count_final_words_and_use_raw_words_for_recorded_wpm() {
    let conn = setup_conn();
    let recordings = tempfile::tempdir().expect("temporary recordings directory");
    let today = NaiveDate::from_ymd_opt(2026, 9, 26).expect("valid date");
    let this_week = local_noon_timestamp(2026, 9, 22);
    let previous_week = local_noon_timestamp(2026, 9, 15);
    insert_entry(
        &conn,
        this_week,
        "hello world",
        Some("Hello, world and friends!"),
    );
    insert_entry(&conn, previous_week, "one two three four", None);
    insert_entry(&conn, local_noon_timestamp(2026, 9, 23), "", None);
    write_wav(&recordings.path().join(format!("handy-{this_week}.wav")), 1);
    write_wav(
        &recordings.path().join(format!("handy-{previous_week}.wav")),
        2,
    );

    let stats = HistoryManager::get_stats_with_conn(&conn, recordings.path(), today)
        .expect("history stats");
    assert_eq!(stats.total_words, 8);
    assert_eq!(stats.transcription_count, 2);
    assert_eq!(stats.recordings_with_duration, 2);
    assert_eq!(stats.this_week_words, 4);
    assert_eq!(stats.previous_week_words, 4);
    assert_eq!(stats.week_over_week_percent, Some(0.0));
    assert_eq!(stats.recording_seconds, 3.0);
    assert_eq!(stats.recorded_wpm, Some(120.0));
    assert_eq!(stats.weeks.len(), 2);
    assert_eq!(stats.weeks[1].week_start, "2026-09-21");
    assert_eq!(stats.weeks[1].recorded_wpm, Some(120.0));

    conn.execute(
        "DELETE FROM transcription_history WHERE timestamp = ?1",
        [previous_week],
    )
    .expect("delete older entry");
    let stats = HistoryManager::get_stats_with_conn(&conn, recordings.path(), today)
        .expect("history stats after deletion");
    assert_eq!(stats.total_words, 4);
    assert_eq!(stats.previous_week_words, 0);
    assert_eq!(stats.week_over_week_percent, None);
}

#[test]
fn stats_skip_missing_audio_and_invalid_file_names() {
    let conn = setup_conn();
    let recordings = tempfile::tempdir().expect("temporary recordings directory");
    let today = NaiveDate::from_ymd_opt(2026, 9, 26).expect("valid date");
    let timestamp = local_noon_timestamp(2026, 9, 22);
    insert_entry(&conn, timestamp, "hello world", None);
    let stats = HistoryManager::get_stats_with_conn(&conn, recordings.path(), today)
        .expect("history stats");
    assert_eq!(stats.total_words, 2);
    assert_eq!(stats.recordings_with_duration, 0);
    assert_eq!(stats.recorded_wpm, None);
    assert_eq!(stats.recording_seconds, 0.0);
    assert_eq!(
        recording_duration_seconds(recordings.path(), "../private.wav"),
        None
    );
}

#[test]
fn word_count_ignores_standalone_punctuation() {
    assert_eq!(count_words("  hello,   world! -- 42  "), 3);
    assert_eq!(count_words("... --"), 0);
}

#[test]
fn empty_final_text_does_not_count_as_dictation() {
    let conn = setup_conn();
    let recordings = tempfile::tempdir().expect("temporary recordings directory");
    let timestamp = local_noon_timestamp(2026, 9, 22);
    insert_entry(&conn, timestamp, "raw words", Some(""));
    let stats = HistoryManager::get_stats_with_conn(
        &conn,
        recordings.path(),
        NaiveDate::from_ymd_opt(2026, 9, 26).expect("valid date"),
    )
    .expect("history stats");
    assert_eq!(stats.total_words, 0);
    assert_eq!(stats.transcription_count, 0);
    assert_eq!(stats.recorded_wpm, None);
}

#[test]
fn suggests_only_terms_that_cleanup_keeps_correcting() {
    let conn = setup_conn();
    let rows = [
        ("ask nee of about it", "Ask Niamh about it."),
        ("then neve said yes", "Then Niamh said yes. Grand so."),
        ("open post gress and kitty", "Open PostgreSQL and Kitty."),
        (
            "restart post gress in kitty",
            "Restart PostgreSQL in Kitty.",
        ),
        ("only once in ora n more", "Only once in Oranmore."),
    ];
    for (index, (heard, corrected)) in rows.iter().enumerate() {
        insert_entry(&conn, index as i64, heard, Some(corrected));
    }
    conn.execute(
        "UPDATE transcription_history SET post_process_prompt = 'x'",
        [],
    )
    .expect("mark as cleaned");
    for index in 10..12 {
        insert_entry(&conn, index, "my address", Some("The Quays, Galway"));
    }

    let suggest = |known: &[String]| {
        HistoryManager::suggest_words_with_conn(&conn, known).expect("suggestions")
    };
    assert_eq!(suggest(&[]), ["Niamh", "PostgreSQL"]);
    assert_eq!(suggest(&["niamh".into()]), ["PostgreSQL"]);
}
