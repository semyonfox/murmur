#![allow(dead_code, unused_imports)]

#[path = "."]
mod audio_toolkit {
    #[path = "../../../../apps/desktop/src-tauri/src/audio_toolkit/constants.rs"]
    pub mod constants;

    #[path = "."]
    pub mod audio {
        #[path = "../../../../apps/desktop/src-tauri/src/audio_toolkit/audio/resampler.rs"]
        pub mod resampler;
        #[path = "../../../../apps/desktop/src-tauri/src/audio_toolkit/audio/utils.rs"]
        pub mod utils;
    }

    #[path = "../../../../apps/desktop/src-tauri/src/audio_toolkit/lang_id.rs"]
    pub mod lang_id;

    #[path = "../../../../apps/desktop/src-tauri/src/audio_toolkit/text.rs"]
    pub mod text;

    #[path = "."]
    pub mod vad {
        #[path = "../../../../apps/desktop/src-tauri/src/audio_toolkit/vad/earshot.rs"]
        pub mod earshot;
        #[path = "../../../../apps/desktop/src-tauri/src/audio_toolkit/vad/smoothed.rs"]
        pub mod smoothed;

        use crate::audio_toolkit::constants;
        use anyhow::Result;

        pub const VAD_PREFILL_MS: u64 = 450;
        pub const VAD_OFFLINE_HANGOVER_MS: u64 = 450;
        pub const VAD_ONSET_MS: u64 = 60;

        pub const fn frames_for_duration_ms(duration_ms: u64, frame_samples: usize) -> usize {
            let numerator = duration_ms * constants::WHISPER_SAMPLE_RATE as u64;
            let denominator = frame_samples as u64 * 1000;
            numerator.div_ceil(denominator) as usize
        }

        pub enum VadFrame<'a> {
            Speech(&'a [f32]),
            Noise,
        }

        impl<'a> VadFrame<'a> {
            #[inline]
            pub fn is_speech(&self) -> bool {
                matches!(self, VadFrame::Speech(_))
            }
        }

        pub trait VoiceActivityDetector: Send + Sync {
            fn push_frame<'a>(&'a mut self, frame: &'a [f32]) -> Result<VadFrame<'a>>;
            fn frame_samples(&self) -> usize;
            fn is_voice(&mut self, frame: &[f32]) -> Result<bool> {
                Ok(self.push_frame(frame)?.is_speech())
            }
            fn set_hangover_frames(&mut self, _frames: usize) {}
            fn tail_report(&self) -> Option<VadTailReport> {
                None
            }
            fn reset(&mut self) {}
        }

        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
        pub struct VadTailReport {
            pub withheld_frames: usize,
            pub withheld_voiced_frames: usize,
            pub in_speech: bool,
            pub onset_counter: usize,
            pub hangover_counter: usize,
        }
    }
}

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::hint::black_box;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use audio_toolkit::audio::resampler::FrameResampler;
use audio_toolkit::audio::utils::{quietest_cut, read_wav_samples, save_wav_file};
use audio_toolkit::lang_id::detect_output_language;
use audio_toolkit::text::{apply_custom_words, normalize_transcription_output};
use audio_toolkit::vad::earshot::{EarshotVad, EARSHOT_FRAME_SAMPLES};
use audio_toolkit::vad::smoothed::SmoothedVad;
use audio_toolkit::vad::{
    frames_for_duration_ms, VoiceActivityDetector, VAD_OFFLINE_HANGOVER_MS, VAD_ONSET_MS,
    VAD_PREFILL_MS,
};
use serde::Deserialize;
use serde_json::{json, Map, Value};

#[derive(Deserialize)]
struct CleanupFixture {
    raw: String,
    #[serde(default)]
    vocabulary: Vec<String>,
}

struct Stats {
    min_ms: f64,
    p50_ms: f64,
    p95_ms: f64,
    max_ms: f64,
    mean_ms: f64,
    cpu_min_ms: f64,
    cpu_p50_ms: f64,
    cpu_mean_ms: f64,
    n: usize,
}

impl Stats {
    fn to_map(&self) -> Map<String, Value> {
        let mut m = Map::new();
        m.insert("min_ms".into(), json!(self.min_ms));
        m.insert("p50_ms".into(), json!(self.p50_ms));
        m.insert("p95_ms".into(), json!(self.p95_ms));
        m.insert("max_ms".into(), json!(self.max_ms));
        m.insert("mean_ms".into(), json!(self.mean_ms));
        m.insert("cpu_min_ms".into(), json!(self.cpu_min_ms));
        m.insert("cpu_p50_ms".into(), json!(self.cpu_p50_ms));
        m.insert("cpu_mean_ms".into(), json!(self.cpu_mean_ms));
        m.insert("n".into(), json!(self.n));
        m
    }
}

fn thread_cpu_ns() -> u64 {
    #[cfg(unix)]
    unsafe {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        if libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) == 0 {
            return (ts.tv_sec as u64) * 1_000_000_000 + (ts.tv_nsec as u64);
        }
    }
    0
}

fn synthetic_audio(sample_rate: usize, seconds: usize) -> Vec<f32> {
    let total = sample_rate * seconds;
    let mut out = Vec::with_capacity(total);
    for i in 0..total {
        let t = i as f32 / sample_rate as f32;
        let speech_gate = if ((t * 0.5) as usize).is_multiple_of(2) {
            1.0
        } else {
            0.02
        };
        let wave = (2.0 * std::f32::consts::PI * 220.0 * t).sin() * 0.35
            + (2.0 * std::f32::consts::PI * 440.0 * t).sin() * 0.15;
        out.push(wave * speech_gate);
    }
    out
}

fn encode_wav_memory(samples: &[f32]) -> Vec<u8> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: 16_000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cursor = Cursor::new(Vec::with_capacity(44 + samples.len() * 2));
    {
        let mut writer = hound::WavWriter::new(&mut cursor, spec).expect("wav writer");
        for &s in samples {
            let v = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            writer.write_sample(v).expect("write sample");
        }
        writer.finalize().expect("finalize wav");
    }
    cursor.into_inner()
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn summarize(mut samples: Vec<f64>) -> (f64, f64, f64, f64, f64) {
    samples.sort_by(|a, b| a.total_cmp(b));
    let n = samples.len();
    let min = samples[0];
    let max = samples[n - 1];
    let p50 = samples[n / 2];
    let p95_idx = ((n as f64 * 0.95).ceil() as usize)
        .saturating_sub(1)
        .min(n - 1);
    let p95 = samples[p95_idx];
    let mean = samples.iter().sum::<f64>() / n as f64;
    (
        round3(min),
        round3(p50),
        round3(p95),
        round3(max),
        round3(mean),
    )
}

fn measure<F: FnMut()>(warmup: usize, iters: usize, mut f: F) -> Stats {
    for _ in 0..warmup {
        f();
    }
    let mut wall = Vec::with_capacity(iters);
    let mut cpu = Vec::with_capacity(iters);
    for _ in 0..iters {
        let c0 = thread_cpu_ns();
        let t0 = Instant::now();
        f();
        let elapsed_wall = t0.elapsed().as_secs_f64() * 1000.0;
        let c1 = thread_cpu_ns();
        let elapsed_cpu = c1.saturating_sub(c0) as f64 / 1_000_000.0;
        wall.push(elapsed_wall);
        cpu.push(elapsed_cpu);
    }
    let (min_ms, p50_ms, p95_ms, max_ms, mean_ms) = summarize(wall);
    let (cpu_min_ms, cpu_p50_ms, _, _, cpu_mean_ms) = summarize(cpu);
    Stats {
        min_ms,
        p50_ms,
        p95_ms,
        max_ms,
        mean_ms,
        cpu_min_ms,
        cpu_p50_ms,
        cpu_mean_ms,
        n: iters,
    }
}

fn peak_rss_kb() -> u64 {
    if let Ok(status) = fs::read_to_string("/proc/self/status") {
        for line in status.lines() {
            if let Some(rest) = line.strip_prefix("VmHWM:") {
                if let Some(val) = rest.split_whitespace().next() {
                    if let Ok(kb) = val.parse::<u64>() {
                        return kb;
                    }
                }
            }
        }
    }
    #[cfg(unix)]
    unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        if libc::getrusage(libc::RUSAGE_SELF, &mut usage) == 0 {
            #[cfg(target_os = "macos")]
            return (usage.ru_maxrss as u64) / 1024;
            #[cfg(not(target_os = "macos"))]
            return usage.ru_maxrss as u64;
        }
    }
    0
}

fn load_fixtures(repo_root: &Path) -> Vec<CleanupFixture> {
    let path = repo_root.join("evals").join("cleanup.jsonl");
    let content = fs::read_to_string(&path).expect("read evals/cleanup.jsonl");
    content
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("parse fixture"))
        .collect()
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.iter().any(|a| a == "--startup-only") {
        return;
    }

    let repo_root = env::var("MURMUR_REPO_ROOT")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.."));

    let fixtures = load_fixtures(&repo_root);
    let prompt = fs::read_to_string(repo_root.join("evals").join("benchmark-prompt.txt"))
        .unwrap_or_else(|_| "Clean up the transcript.".to_string());

    let audio_48k_30s = synthetic_audio(48_000, 30);
    let audio_16k_30s = synthetic_audio(16_000, 30);
    let audio_16k_120s = synthetic_audio(16_000, 120);

    let mut scenarios: BTreeMap<String, Value> = BTreeMap::new();

    let s = measure(2, 10, || {
        let mut resampler = FrameResampler::new(48_000, 16_000, Duration::from_millis(16));
        let mut out_samples = 0usize;
        resampler.push(&audio_48k_30s, |frame| {
            out_samples += frame.len();
        });
        resampler.finish(|frame| {
            out_samples += frame.len();
        });
        black_box(out_samples);
    });
    let mut m = s.to_map();
    m.insert(
        "throughput_x_realtime".into(),
        json!(round3(30_000.0 / s.p50_ms.max(0.001))),
    );
    scenarios.insert("audio_resample_48k_to_16k_30s".into(), Value::Object(m));

    let mut encoded_bytes = 0usize;
    let s = measure(2, 10, || {
        let wav = encode_wav_memory(&audio_16k_30s);
        encoded_bytes = wav.len();
        black_box(wav);
    });
    let mut m = s.to_map();
    m.insert("bytes".into(), json!(encoded_bytes));
    scenarios.insert("audio_wav_encode_30s".into(), Value::Object(m));

    let tmp = tempfile::NamedTempFile::new().expect("temp wav");
    save_wav_file(tmp.path(), &audio_16k_30s).expect("save wav");
    let s = measure(2, 10, || {
        let decoded = read_wav_samples(tmp.path()).expect("read wav");
        black_box(decoded.len());
    });
    scenarios.insert("audio_wav_decode_30s".into(), Value::Object(s.to_map()));

    let s = measure(5, 30, || {
        let cut = quietest_cut(&audio_16k_120s, 16_000 * 10);
        black_box(cut);
    });
    scenarios.insert("audio_quietest_cut_120s".into(), Value::Object(s.to_map()));

    let s = measure(2, 10, || {
        let inner = EarshotVad::new(0.5).expect("earshot");
        let frame_samples = inner.frame_samples();
        let mut vad = SmoothedVad::new(
            Box::new(inner),
            frames_for_duration_ms(VAD_PREFILL_MS, frame_samples),
            frames_for_duration_ms(VAD_OFFLINE_HANGOVER_MS, frame_samples),
            frames_for_duration_ms(VAD_ONSET_MS, frame_samples),
        );
        let mut voiced = 0usize;
        for chunk in audio_16k_30s.as_chunks::<EARSHOT_FRAME_SAMPLES>().0 {
            if vad.push_frame(chunk).expect("vad").is_speech() {
                voiced += 1;
            }
        }
        black_box(voiced);
    });
    let mut m = s.to_map();
    m.insert(
        "throughput_x_realtime".into(),
        json!(round3(30_000.0 / s.p50_ms.max(0.001))),
    );
    scenarios.insert("audio_vad_earshot_smoothed_30s".into(), Value::Object(m));

    let fixture_count = fixtures.len();
    let s = measure(5, 30, || {
        let mut total_len = 0usize;
        for f in &fixtures {
            let cleaned = normalize_transcription_output(&f.raw);
            let with_vocab = if f.vocabulary.is_empty() {
                cleaned
            } else {
                apply_custom_words(&cleaned, &f.vocabulary, 0.3)
            };
            total_len += with_vocab.len();
        }
        black_box(total_len);
    });
    let mut m = s.to_map();
    m.insert(
        "per_fixture_us".into(),
        json!(round3((s.p50_ms * 1000.0) / fixture_count.max(1) as f64)),
    );
    m.insert("fixtures".into(), json!(fixture_count));
    scenarios.insert("pipeline_text_cleanup_35_fixtures".into(), Value::Object(m));

    let big_vocab: Vec<String> = (0..100).map(|i| format!("MurmurTerm{i}")).collect();
    let sample_text = fixtures
        .iter()
        .map(|f| f.raw.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    let s = measure(2, 10, || {
        let out = apply_custom_words(&sample_text, &big_vocab, 0.3);
        black_box(out.len());
    });
    scenarios.insert(
        "pipeline_custom_words_100".into(),
        Value::Object(s.to_map()),
    );

    let supported_langs: Vec<String> = ["en", "de", "fr", "es", "ru", "zh", "ja"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let s = measure(5, 30, || {
        let mut detected = 0usize;
        for f in &fixtures {
            if detect_output_language(&f.raw, &supported_langs).is_some() {
                detected += 1;
            }
        }
        black_box(detected);
    });
    scenarios.insert(
        "pipeline_lang_id_35_fixtures".into(),
        Value::Object(s.to_map()),
    );

    let s = measure(5, 30, || {
        let mut total_bytes = 0usize;
        for f in &fixtures {
            let req = json!({
                "model": "qwen/qwen3.7-flash",
                "messages": [
                    { "role": "system", "content": prompt },
                    { "role": "user", "content": json!({ "transcript": f.raw, "vocabulary": f.vocabulary }).to_string() }
                ],
                "temperature": 0,
                "max_tokens": 1200,
                "reasoning": { "enabled": false },
            });
            let serialized = serde_json::to_vec(&req).expect("serialize");
            let parsed: Value = serde_json::from_slice(&serialized).expect("parse");
            total_bytes += serialized.len() + parsed.is_object() as usize;
        }
        black_box(total_bytes);
    });
    scenarios.insert(
        "pipeline_cleanup_payload_serde".into(),
        Value::Object(s.to_map()),
    );

    scenarios.insert(
        "memory".into(),
        json!({
            "peak_rss_kb": peak_rss_kb(),
        }),
    );

    println!(
        "{}",
        serde_json::to_string_pretty(&scenarios).expect("json")
    );
}
