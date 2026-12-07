//! Audio file input/output for the tools: WAV (hound) and MP3 (the core decoder).

use std::fs::File;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use audioid_core::dsp::resample::Resampler;

pub struct Audio {
    pub samples: Vec<f32>,
    pub rate: u32,
}

impl Audio {
    pub fn seconds(&self) -> f32 {
        self.samples.len() as f32 / self.rate.max(1) as f32
    }

    /// Resampled copy at `rate` (the microphone rate for simulations).
    pub fn at_rate(&self, rate: u32) -> Result<Vec<f32>> {
        if self.rate == rate {
            return Ok(self.samples.clone());
        }
        resample(&self.samples, self.rate, rate)
    }
}

pub fn resample(x: &[f32], from: u32, to: u32) -> Result<Vec<f32>> {
    let mut r = Resampler::new(from, to)?;
    let mut out = Vec::with_capacity((x.len() as u64 * to as u64 / from as u64) as usize + 16);
    for chunk in x.chunks(1 << 16) {
        r.push(chunk, &mut out);
    }
    r.finish(&mut out);
    Ok(out)
}

pub fn is_audio(path: &Path) -> bool {
    matches!(ext(path).as_str(), "mp3" | "wav")
}

fn ext(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn load(path: &Path) -> Result<Audio> {
    match ext(path).as_str() {
        "wav" => load_wav(path),
        "mp3" => {
            let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
            let len = file.metadata()?.len();
            let (samples, rate) = audioid_core::decode::decode_mp3_mono(file, Some(len))?;
            Ok(Audio { samples, rate })
        }
        other => bail!("unsupported file type '.{other}' ({})", path.display()),
    }
}

fn load_wav(path: &Path) -> Result<Audio> {
    let reader =
        hound::WavReader::open(path).with_context(|| format!("open {}", path.display()))?;
    wav_from_reader(reader)
}

/// Mono `f32` samples of any WAV reader (files and file descriptors).
pub fn wav_from_reader<R: std::io::Read>(mut reader: hound::WavReader<R>) -> Result<Audio> {
    let spec = reader.spec();
    let channels = spec.channels.max(1) as usize;
    let interleaved: Vec<f32> = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Float, 32) => reader
            .samples::<f32>()
            .collect::<std::result::Result<_, _>>()?,
        (hound::SampleFormat::Int, bits) if (8..=32).contains(&bits) => {
            let scale = 1.0 / (1u64 << (bits - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<std::result::Result<_, _>>()?
        }
        (fmt, bits) => bail!("unsupported WAV format {fmt:?}/{bits} bit"),
    };
    let samples = if channels == 1 {
        interleaved
    } else {
        interleaved
            .chunks_exact(channels)
            .map(|f| f.iter().sum::<f32>() / channels as f32)
            .collect()
    };
    Ok(Audio {
        samples,
        rate: spec.sample_rate,
    })
}

pub fn save_wav(path: &Path, samples: &[f32], rate: u32) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(path, spec)
        .with_context(|| format!("create {}", path.display()))?;
    for &s in samples {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
    }
    w.finalize()?;
    Ok(())
}

/// Files and directories (recursively) → audio files, sorted for reproducible ids.
pub fn expand_inputs(inputs: &[PathBuf]) -> Result<Vec<PathBuf>> {
    fn walk(p: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
        if p.is_dir() {
            for e in std::fs::read_dir(p)? {
                walk(&e?.path(), out)?;
            }
        } else if is_audio(p) {
            out.push(p.to_path_buf());
        }
        Ok(())
    }
    let mut out = Vec::new();
    for p in inputs {
        if !p.exists() {
            bail!("{} does not exist", p.display());
        }
        walk(p, &mut out)?;
    }
    out.sort();
    out.dedup();
    Ok(out)
}
