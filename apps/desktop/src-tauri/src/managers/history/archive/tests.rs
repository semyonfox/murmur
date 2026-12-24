use super::*;
use crate::managers::history::tests::{insert_entry, setup_conn, write_wav};
use std::collections::BTreeMap;

fn read_archive(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let file = fs::File::open(path).expect("open history archive");
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    archive
        .entries()
        .expect("read tar entries")
        .map(|member| {
            let mut member = member.expect("read tar member");
            assert!(member.header().entry_type().is_file());
            let path = member
                .path()
                .expect("member path")
                .to_str()
                .expect("UTF-8 member path")
                .to_owned();
            let mut bytes = Vec::new();
            member
                .read_to_end(&mut bytes)
                .expect("read member contents");
            (path, bytes)
        })
        .collect()
}

#[test]
fn archive_preserves_all_history_fields_and_wav_bytes_and_marks_missing_audio() {
    let conn = setup_conn();
    let directory = tempfile::tempdir().expect("temporary export directory");
    let recordings = directory.path().join("recordings");
    fs::create_dir(&recordings).expect("create recordings directory");
    let raw = "um, Semyon said \"hello\"\nDia duit";
    insert_entry(&conn, 100, raw, Some("Semyon said hello.\nDia duit."));
    insert_entry(&conn, 200, "", None);
    conn.execute(
        "UPDATE transcription_history SET saved = 1, post_process_requested = 1,
             post_process_prompt = ?1 WHERE id = 1",
        ["preserve names, quotations and Unicode: é"],
    )
    .expect("set optional history fields");
    let wav = recordings.join("handy-100.wav");
    write_wav(&wav, 1);
    let original = fs::read(&wav).expect("read original WAV");
    let destination = directory.path().join("history.tar.gz");

    let summary = HistoryManager::export_archive_with_conn(&conn, &recordings, &destination)
        .expect("export history");

    assert_eq!(summary.entries, 2);
    assert_eq!(summary.audio_included, 1);
    assert_eq!(summary.audio_missing, 1);
    let members = read_archive(&destination);
    assert_eq!(members.len(), 2);
    assert_eq!(members["recordings/1.wav"], original);
    let manifest: serde_json::Value =
        serde_json::from_slice(&members["manifest.json"]).expect("valid JSON manifest");
    assert_eq!(manifest["version"], 1);
    assert_eq!(manifest["timestamp_unit"], "unix_seconds");
    let entries = manifest["entries"].as_array().expect("manifest entries");
    assert_eq!(entries.len(), 2);
    for exported in entries {
        let entry = conn
            .query_row(
                "SELECT * FROM transcription_history WHERE id = ?1",
                [exported["id"].as_i64().expect("entry ID")],
                HistoryManager::map_history_entry,
            )
            .expect("original retained entry");
        let expected = serde_json::to_value(entry).expect("serialize expected entry");
        for (key, value) in expected.as_object().expect("entry object") {
            assert_eq!(&exported[key], value, "field {key} must be lossless");
        }
    }
    assert_eq!(entries[0]["audio"]["status"], "included");
    assert_eq!(entries[0]["audio"]["archive_path"], "recordings/1.wav");
    assert_eq!(entries[0]["audio"]["bytes"], original.len() as u64);
    assert_eq!(entries[1]["audio"]["status"], "missing");
    assert!(entries[1]["audio"].get("archive_path").is_none());
    assert_eq!(fs::read(wav).expect("original WAV remains"), original);
    assert_eq!(
        fs::read_dir(directory.path())
            .expect("directory contents")
            .count(),
        2
    );
}

#[test]
fn archive_refuses_to_overwrite_existing_destination() {
    let conn = setup_conn();
    let directory = tempfile::tempdir().expect("temporary export directory");
    let destination = directory.path().join("history.tar.gz");
    fs::write(&destination, b"keep this existing file").expect("write existing destination");

    assert!(
        HistoryManager::export_archive_with_conn(&conn, directory.path(), &destination).is_err()
    );
    assert_eq!(
        fs::read(destination).expect("existing destination remains"),
        b"keep this existing file"
    );
    assert_eq!(
        fs::read_dir(directory.path())
            .expect("directory contents")
            .count(),
        1
    );
}

#[test]
fn archive_rejects_unsafe_source_names_and_removes_partial_output() {
    let conn = setup_conn();
    let directory = tempfile::tempdir().expect("temporary export directory");
    insert_entry(&conn, 100, "retained transcript", None);
    let destination = directory.path().join("history.tar.gz");
    for name in [
        "../outside.wav",
        "sub/audio.wav",
        "..\\outside.wav",
        "C:\\outside.wav",
        "audio.wav:stream",
        "",
        ".",
        "audio.txt",
    ] {
        conn.execute("UPDATE transcription_history SET file_name = ?1", [name])
            .expect("set unsafe source name");
        assert!(
            HistoryManager::export_archive_with_conn(&conn, directory.path(), &destination)
                .is_err(),
            "accepted {name:?}"
        );
        assert!(!destination.exists());
        assert_eq!(
            fs::read_dir(directory.path())
                .expect("directory contents")
                .count(),
            0
        );
    }
    assert_eq!(
        conn.query_row("SELECT COUNT(*) FROM transcription_history", [], |row| row
            .get::<_, i64>(
            0
        ))
        .expect("retained row count"),
        1
    );
}

#[cfg(unix)]
#[test]
fn archive_rejects_recording_symlinks() {
    let conn = setup_conn();
    let directory = tempfile::tempdir().expect("temporary export directory");
    let recordings = directory.path().join("recordings");
    fs::create_dir(&recordings).expect("create recordings directory");
    let outside = directory.path().join("outside.wav");
    fs::write(&outside, b"must not enter the archive").expect("write outside file");
    std::os::unix::fs::symlink(&outside, recordings.join("handy-100.wav"))
        .expect("create recording symlink");
    insert_entry(&conn, 100, "retained transcript", None);
    let destination = directory.path().join("history.tar.gz");

    assert!(HistoryManager::export_archive_with_conn(&conn, &recordings, &destination).is_err());
    assert!(!destination.exists());
    assert_eq!(
        fs::read(outside).expect("outside file remains"),
        b"must not enter the archive"
    );
    assert_eq!(
        fs::read_dir(directory.path())
            .expect("directory contents")
            .count(),
        2
    );
}

#[test]
fn archive_handles_empty_retained_history() {
    let conn = setup_conn();
    let directory = tempfile::tempdir().expect("temporary export directory");
    let destination = directory.path().join("history.tar.gz");

    let summary = HistoryManager::export_archive_with_conn(&conn, directory.path(), &destination)
        .expect("export empty history");
    assert_eq!(summary.entries, 0);
    assert_eq!(summary.audio_included, 0);
    assert_eq!(summary.audio_missing, 0);
    let members = read_archive(&destination);
    assert_eq!(members.len(), 1);
    let manifest: serde_json::Value =
        serde_json::from_slice(&members["manifest.json"]).expect("valid manifest");
    assert_eq!(manifest["entries"], serde_json::json!([]));
}

#[test]
fn archive_refuses_missing_recordings_directory() {
    let conn = setup_conn();
    insert_entry(&conn, 100, "retained transcript", None);
    let directory = tempfile::tempdir().expect("temporary export directory");
    let recordings = directory.path().join("missing-recordings");
    let destination = directory.path().join("history.tar.gz");

    let error = HistoryManager::export_archive_with_conn(&conn, &recordings, &destination)
        .expect_err("missing recordings directory must fail export");

    assert!(error
        .to_string()
        .contains("Cannot access recordings directory"));
    assert!(!destination.exists());
    assert_eq!(
        fs::read_dir(directory.path())
            .expect("directory contents")
            .count(),
        0
    );
}

#[test]
fn archive_refuses_regular_file_as_recordings_directory() {
    let conn = setup_conn();
    let directory = tempfile::tempdir().expect("temporary export directory");
    let recordings = directory.path().join("recordings");
    fs::write(&recordings, b"preserve this file").expect("write invalid recordings path");
    let destination = directory.path().join("history.tar.gz");

    let error = HistoryManager::export_archive_with_conn(&conn, &recordings, &destination)
        .expect_err("non-directory recordings path must fail export");

    assert!(error.to_string().contains("not a directory"));
    assert!(!destination.exists());
    assert_eq!(
        fs::read(recordings).expect("original file remains"),
        b"preserve this file"
    );
    assert_eq!(
        fs::read_dir(directory.path())
            .expect("directory contents")
            .count(),
        1
    );
}

#[cfg(unix)]
#[test]
fn archive_refuses_symlink_as_recordings_directory() {
    let conn = setup_conn();
    let directory = tempfile::tempdir().expect("temporary export directory");
    let outside = tempfile::tempdir().expect("outside recordings directory");
    let recordings = directory.path().join("recordings");
    std::os::unix::fs::symlink(outside.path(), &recordings)
        .expect("create redirected recordings directory");
    let destination = directory.path().join("history.tar.gz");

    let error = HistoryManager::export_archive_with_conn(&conn, &recordings, &destination)
        .expect_err("redirected recordings directory must fail export");

    assert!(error.to_string().contains("not a directory"));
    assert!(!destination.exists());
    assert_eq!(
        fs::read_dir(directory.path())
            .expect("directory contents")
            .count(),
        1
    );
}
