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
    assert_eq!(
        result,
        Err(
            "This WAV file is cut short. Copy or export it again, then import the new file.".into()
        )
    );
    assert!(!output.exists());
}

#[test]
fn streamed_wav_with_placeholder_length_imports() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("input.wav");
    let output = directory.path().join("output.wav");
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 24,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(&input, spec).unwrap();
    for _ in 0..16_000 {
        writer.write_sample(1_000_000i32).unwrap();
    }
    writer.finalize().unwrap();
    let mut bytes = std::fs::read(&input).unwrap();
    let data = bytes.windows(4).position(|tag| tag == b"data").unwrap();
    bytes[4..8].fill(0xff);
    bytes[data + 4..data + 8].fill(0xff);
    std::fs::write(&input, bytes).unwrap();

    convert_audio(&input, &output).unwrap();
    let reader = hound::WavReader::open(output).unwrap();
    assert!((reader.duration() as i64 - 16_000).abs() <= 320);
}

fn ogg_page(flags: u8, serial: u8) -> Vec<u8> {
    let mut page = b"OggS".to_vec();
    page.extend([0, flags]);
    page.extend([0; 8]);
    page.extend([serial, 0, 0, 0]);
    page.extend([0; 8]);
    page.extend([1, 30]);
    page.extend([0; 30]);
    page
}

#[test]
fn ogg_with_several_streams_fails_before_creating_output() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("input.ogg");
    let output = directory.path().join("output.wav");
    let chained = [(2, 1), (0, 1), (4, 1), (2, 2), (0, 2), (4, 2)];
    let multiplexed = [(2, 1), (2, 2), (0, 1), (0, 2), (4, 1), (4, 2)];
    for pages in [chained, multiplexed] {
        let bytes: Vec<u8> = pages
            .into_iter()
            .flat_map(|(flags, serial)| ogg_page(flags, serial))
            .collect();
        std::fs::write(&input, bytes).unwrap();

        let result = convert_audio(&input, &output);
        assert_eq!(
            result,
            Err(
                "Audio file has several Ogg streams. Export it as one stream and import it again"
                    .into()
            )
        );
        assert!(!output.exists());
    }
}

#[test]
fn cut_ogg_fails_before_creating_output() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("input.ogg");
    let output = directory.path().join("output.wav");
    let mut bytes: Vec<u8> = [2, 0, 4]
        .into_iter()
        .flat_map(|flags| ogg_page(flags, 1))
        .collect();
    bytes.truncate(bytes.len() - 10);
    std::fs::write(&input, bytes).unwrap();

    let result = convert_audio(&input, &output);
    assert_eq!(
        result,
        Err(
            "This Ogg file is cut short. Copy or export it again, then import the new file.".into()
        )
    );
    assert!(!output.exists());
}

fn mulaw_wav(declared_seconds: u32, stored_seconds: u32) -> Vec<u8> {
    let frames = declared_seconds * 16_000;
    let mut bytes = b"RIFF".to_vec();
    bytes.extend((4 + 26 + 12 + 8 + frames).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(18u32.to_le_bytes());
    bytes.extend([7, 0, 1, 0]);
    bytes.extend(16_000u32.to_le_bytes());
    bytes.extend(16_000u32.to_le_bytes());
    bytes.extend([1, 0, 8, 0, 0, 0]);
    bytes.extend(b"fact");
    bytes.extend(4u32.to_le_bytes());
    bytes.extend(frames.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(frames.to_le_bytes());
    bytes.resize(bytes.len() + stored_seconds as usize * 16_000, 0x80);
    bytes
}

#[test]
fn audio_shorter_than_its_declared_length_fails() {
    let directory = tempfile::tempdir().unwrap();
    let input = directory.path().join("input.wav");
    let output = directory.path().join("output.wav");
    std::fs::write(&input, mulaw_wav(3, 3)).unwrap();
    convert_audio(&input, &output).unwrap();
    let reader = hound::WavReader::open(&output).unwrap();
    assert!((reader.duration() as i64 - 48_000).abs() <= 320);

    std::fs::write(&input, mulaw_wav(3, 1)).unwrap();
    let result = convert_audio(&input, &output);
    assert_eq!(
        result,
        Err(
            "This audio file is cut short. Copy or export it again, then import the new file."
                .into()
        )
    );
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
