use anyhow::Result;
use hound::{WavReader, WavSpec, WavWriter};
use log::debug;
use std::cell::Cell;
use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read};
use std::path::Path;
use std::rc::Rc;

struct CountingReader<R> {
    inner: R,
    bytes: Rc<Cell<u64>>,
}

impl<R: Read> Read for CountingReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.bytes.set(self.bytes.get() + n as u64);
        Ok(n)
    }
}

pub fn read_wav_samples<P: AsRef<Path>>(file_path: P) -> Result<Vec<f32>> {
    let bytes_read = Rc::new(Cell::new(0u64));
    let reader_in = CountingReader {
        inner: BufReader::with_capacity(64 * 1024, File::open(file_path.as_ref())?),
        bytes: Rc::clone(&bytes_read),
    };
    let mut reader = WavReader::new(reader_in)?;
    let spec = reader.spec();
    let total = reader.len() as usize;
    let mut samples = Vec::with_capacity(total);

    if total == 0 {
        return Ok(samples);
    }

    let before = bytes_read.get();
    let first = match reader.samples::<i16>().next() {
        Some(sample) => sample?,
        None => return Ok(samples),
    };
    let sample_width = bytes_read.get() - before;
    samples.push(first as f32 / i16::MAX as f32);

    if spec.sample_format == hound::SampleFormat::Int
        && spec.bits_per_sample == 16
        && sample_width == 2
    {
        let mut inner = reader.into_inner().inner;
        let mut remaining = total - 1;
        let mut chunk = [0u8; 16 * 1024];
        while remaining > 0 {
            let count = remaining.min(chunk.len() / 2);
            let byte_len = count * 2;
            inner.read_exact(&mut chunk[..byte_len])?;
            for &pair in chunk[..byte_len].as_chunks::<2>().0 {
                let v = i16::from_le_bytes(pair);
                samples.push(v as f32 / i16::MAX as f32);
            }
            remaining -= count;
        }
        return Ok(samples);
    }

    for sample in reader.into_samples::<i16>() {
        samples.push(sample? as f32 / i16::MAX as f32);
    }
    Ok(samples)
}

pub fn verify_wav_file<P: AsRef<Path>>(file_path: P, expected_samples: usize) -> Result<()> {
    let reader = WavReader::open(file_path.as_ref())?;
    let actual_samples = reader.len() as usize;
    if actual_samples != expected_samples {
        anyhow::bail!(
            "WAV sample count mismatch: expected {}, got {}",
            expected_samples,
            actual_samples
        );
    }
    Ok(())
}

pub fn save_wav_file<P: AsRef<Path>>(file_path: P, samples: &[f32]) -> Result<()> {
    let spec = WavSpec {
        channels: 1,
        sample_rate: 16000,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };

    let file = File::create(file_path.as_ref())?;
    let mut writer = WavWriter::new(BufWriter::with_capacity(64 * 1024, file), spec)?;

    for sample in samples {
        let sample_i16 = (sample * i16::MAX as f32) as i16;
        writer.write_sample(sample_i16)?;
    }

    writer.finalize()?;
    debug!("Saved WAV file: {:?}", file_path.as_ref());
    Ok(())
}

/// Where to cut 16 kHz audio so a word is not split: the middle of the
/// quietest 20 ms within the last `search` samples.
pub fn quietest_cut(samples: &[f32], search: usize) -> usize {
    const FRAME: usize = 320;
    let mut cut = samples.len();
    let mut quietest = f32::MAX;
    let earliest = samples.len().saturating_sub(search).max(FRAME);
    let mut frame = samples.len().saturating_sub(FRAME);
    while frame >= earliest {
        let energy: f32 = samples[frame..frame + FRAME].iter().map(|s| s * s).sum();
        if energy < quietest {
            quietest = energy;
            cut = frame + FRAME / 2;
        }
        frame -= FRAME;
    }
    cut
}

#[cfg(test)]
mod tests {
    use super::{quietest_cut, read_wav_samples, save_wav_file};
    use hound::WavReader;
    use std::fs::OpenOptions;

    #[test]
    fn cuts_in_the_quiet_stretch_before_the_end() {
        let mut samples = vec![0.5_f32; 16_000 * 30];
        samples[16_000 * 27..16_000 * 27 + 4_800].fill(0.0);
        let cut = quietest_cut(&samples, 16_000 * 5);
        assert!(
            (16_000 * 27..16_000 * 27 + 4_800).contains(&cut),
            "cut at {cut}"
        );
        assert_eq!(quietest_cut(&[0.1; 100], 16_000), 100);
    }

    #[test]
    fn read_wav_samples_matches_hound_decoder() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let input: Vec<f32> = (0..40_000)
            .map(|i| ((i as f32 * 0.03).sin() * 0.9).clamp(-1.0, 1.0))
            .collect();
        save_wav_file(tmp.path(), &input).unwrap();

        let fast = read_wav_samples(tmp.path()).unwrap();
        let reference: Vec<f32> = WavReader::open(tmp.path())
            .unwrap()
            .into_samples::<i16>()
            .map(|s| s.unwrap() as f32 / i16::MAX as f32)
            .collect();
        assert_eq!(fast, reference);
    }

    #[test]
    fn read_wav_samples_rejects_truncated_wav() {
        let tmp = tempfile::NamedTempFile::new().unwrap();
        let input = vec![0.25_f32; 16_000];
        save_wav_file(tmp.path(), &input).unwrap();
        let file = OpenOptions::new().write(true).open(tmp.path()).unwrap();
        file.set_len(1000).unwrap();
        assert!(read_wav_samples(tmp.path()).is_err());
    }
}
