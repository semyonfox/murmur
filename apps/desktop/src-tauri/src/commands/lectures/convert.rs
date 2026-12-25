use rodio::{Decoder, Source};
use std::{
    fs::File,
    io::{BufReader, Read, Seek},
    path::Path,
};

fn check_wav_length(source: &Path) -> Result<bool, String> {
    let Ok(reader) = hound::WavReader::open(source) else {
        return Ok(false);
    };
    // rodio ends quietly at a truncated file. bits / 8 undercounts padded samples, so complete files pass. streamed wavs declare u32::MAX
    let declared = u64::from(reader.len()) * u64::from(reader.spec().bits_per_sample.div_ceil(8));
    if declared == u64::from(u32::MAX) {
        return Ok(true);
    }
    let mut data = reader.into_inner();
    let start = data.stream_position().map_err(|error| {
        format!("Could not read the audio file ({error}). Check it plays in another app.")
    })?;
    let size = data
        .get_ref()
        .metadata()
        .map_err(|error| {
            format!("Could not read the audio file ({error}). Check it plays in another app.")
        })?
        .len();
    if size < start + declared {
        return Err(
            "This WAV file is cut short. Copy or export it again, then import the new file.".into(),
        );
    }
    Ok(true)
}

fn check_ogg(source: &Path) -> Result<(), String> {
    let file = File::open(source).map_err(|error| {
        format!(
            "Could not open the audio file ({error}). Check it still exists and you can read it."
        )
    })?;
    let size = file
        .metadata()
        .map_err(|error| {
            format!("Could not read the audio file ({error}). Check it plays in another app.")
        })?
        .len();
    let mut reader = BufReader::new(file);
    let mut header = [0u8; 27];
    let mut lacing = [0u8; 255];
    let mut position = 0;
    let mut streams = 0;
    // rodio stops at a chain boundary or a cut page and mixes multiplexed tracks. every stream opens with a beginning page
    while position < size {
        match reader.read_exact(&mut header) {
            Ok(()) if header.starts_with(b"OggS") => {}
            Err(_) if position > 0 => return Err(
                "This Ogg file is cut short. Copy or export it again, then import the new file."
                    .into(),
            ),
            _ => return Ok(()),
        }
        if header[5] & 0x02 != 0 {
            streams += 1;
            if streams > 1 {
                return Err("Audio file has several Ogg streams. Export it as one stream and import it again".into());
            }
        }
        let lacing = &mut lacing[..usize::from(header[26])];
        if reader.read_exact(lacing).is_err() {
            return Err(
                "This Ogg file is cut short. Copy or export it again, then import the new file."
                    .into(),
            );
        }
        let body: u64 = lacing.iter().map(|size| u64::from(*size)).sum();
        position += 27 + lacing.len() as u64 + body;
        if position > size {
            return Err(
                "This Ogg file is cut short. Copy or export it again, then import the new file."
                    .into(),
            );
        }
        reader.seek_relative(body as i64).map_err(|error| {
            format!("Could not read the audio file ({error}). Check it plays in another app.")
        })?;
    }
    Ok(())
}

pub(super) fn convert_audio(source: &Path, destination: &Path) -> Result<(), String> {
    let wav_checked = check_wav_length(source)?;
    check_ogg(source)?;
    let file = File::open(source).map_err(|error| {
        format!(
            "Could not open the audio file ({error}). Check it still exists and you can read it."
        )
    })?;
    let decoder =
        Decoder::try_from(file).map_err(|error| format!("Murmur can't read this kind of audio ({error}). Convert it to WAV or MP3, then import that."))?;
    let channels = decoder.channels() as usize;
    let sample_rate = decoder.sample_rate() as usize;
    if channels == 0 || sample_rate == 0 {
        return Err(
            "This file's audio settings make no sense. Convert it to WAV or MP3, then import that."
                .into(),
        );
    }
    // flac, mp3 with a xing header and mp4 keep their declared length when cut. hound already checked wav, whose streamed placeholder would look endless here
    let declared = if wav_checked {
        None
    } else {
        decoder.total_duration()
    };
    let mut frames = 0usize;
    let mut writer = hound::WavWriter::create(
        destination,
        hound::WavSpec {
            channels: 1,
            sample_rate: 16_000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        },
    )
    .map_err(|error| format!("Could not create the recording file ({error}). Check there is free disk space, then try again."))?;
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
            frames += 1;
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
        .map_err(|error| format!("Could not finish the recording file ({error}). Check there is free disk space, then try again."))?;
    if let Some(error) = write_error {
        return Err(format!(
            "Could not save the audio ({error}). Check there is free disk space, then try again."
        ));
    }
    if written == 0 {
        return Err("This audio file is empty. Choose another file.".into());
    }
    if declared
        .is_some_and(|length| frames as f64 / sample_rate as f64 + 1.0 < length.as_secs_f64())
    {
        return Err(
            "This audio file is cut short. Copy or export it again, then import the new file."
                .into(),
        );
    }
    Ok(())
}
