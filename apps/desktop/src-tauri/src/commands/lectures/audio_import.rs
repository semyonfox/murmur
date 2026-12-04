use crate::audio_toolkit::audio::FrameResampler;
use std::{fs::File, io::ErrorKind, path::Path, time::Duration};
use symphonia::core::{
    errors::Error,
    formats::{probe::Hint, well_known::FORMAT_ID_WAVE, TrackType},
    io::MediaSourceStream,
};
use symphonia::default::{get_codecs, get_probe};

pub(super) fn convert_audio(source: &Path, destination: &Path) -> Result<(), String> {
    let file = File::open(source).map_err(|error| format!("Could not open audio: {error}"))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = source.extension().and_then(|extension| extension.to_str()) {
        hint.with_extension(extension);
    }
    let mut format = get_probe()
        .probe(&hint, stream, Default::default(), Default::default())
        .map_err(|error| format!("Unsupported audio file: {error}"))?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or("Audio file has no audio track")?;
    let track_id = track.id;
    let wav_without_length =
        format.format_info().format == FORMAT_ID_WAVE && track.num_frames.is_none();
    let codec = track
        .codec_params
        .as_ref()
        .and_then(|params| params.audio())
        .ok_or("Audio file has no supported codec")?;
    let mut decoder = get_codecs()
        .make_audio_decoder(codec, &Default::default())
        .map_err(|error| format!("Unsupported audio codec: {error}"))?;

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
    let mut write_result = Ok(());
    let mut write = |samples: &[f32]| {
        if write_result.is_ok() {
            write_result = samples.iter().try_for_each(|sample| {
                writer.write_sample((sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)
            });
        }
    };
    let mut audio = None;
    let mut interleaved = Vec::<f32>::new();
    let mut mono = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(Error::IoError(error))
                if wav_without_length && error.kind() == ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(error) => return Err(format!("Could not read audio: {error}")),
        };
        if packet.track_id != track_id {
            continue;
        }
        let decoded = decoder
            .decode(&packet)
            .map_err(|error| format!("Could not decode audio: {error}"))?;
        if decoded.frames() == 0 {
            continue;
        }
        let spec = decoded.spec();
        let channels = decoded.num_planes();
        if spec.rate() == 0 || channels == 0 {
            return Err("Invalid audio format".into());
        }
        let (initial_spec, resampler) = audio.get_or_insert_with(|| {
            (
                spec.clone(),
                FrameResampler::new(spec.rate() as usize, 16_000, Duration::from_millis(20)),
            )
        });
        if *initial_spec != *spec {
            return Err("Audio format changed during import".into());
        }
        decoded.copy_to_vec_interleaved(&mut interleaved);
        mono.clear();
        mono.extend(
            interleaved
                .chunks_exact(channels)
                .map(|frame| frame.iter().sum::<f32>() / channels as f32),
        );
        resampler.push(&mono, &mut write);
    }
    let (_, mut resampler) = audio.ok_or("Audio file is empty")?;
    resampler.finish(&mut write);
    write_result.map_err(|error| format!("Could not save audio: {error}"))?;
    if writer.duration() == 0 {
        return Err("Audio file is empty".into());
    }
    writer
        .finalize()
        .map_err(|error| format!("Could not finish recording: {error}"))
}
