//! `--trace FILE` of `eval` / `eval-fp`: records what the matcher sees, so that any thresholds can
//! be replayed offline instead of running the engine again for each candidate.
//!
//! The pipeline is the one `ListenEngine` runs (the same `Fingerprinter` in query mode, 100 ms
//! blocks, one `evaluate` after each block once 3 s are listened), but every threshold is zero:
//! the matcher then reports its best candidate at every block, whether or not a preset would
//! accept it. A vote state depends only on the audio and the window, never on how often it was
//! evaluated, so a replay with an interval of 100 ms × k reads every k-th row.
//!
//! File: per clip a header `cond u32, track i64, rows u32`, then per 100 ms block six 32-bit
//! words (little endian): `canonical track i32 (-1 = no votes), offset i32, v1, v2, span_ms,
//! buckets`.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use audioid_core::fp::{Fingerprinter, FpConfig, FpMode};
use audioid_core::index::PostingSource;
use audioid_core::matcher::Matcher;
use audioid_core::params::{Preset, MIC_RATE, MIN_LISTEN_MS};

/// Microphone block of the Android recorder, in samples.
const BLOCK: usize = (MIC_RATE / 10) as usize;

pub struct Tracer {
    out: BufWriter<File>,
    index: Arc<dyn PostingSource>,
    fp: FpConfig,
    window_frames: u32,
}

impl Tracer {
    pub fn create(
        path: &Path,
        index: Arc<dyn PostingSource>,
        energy_gate: bool,
        robust: bool,
        window_frames: u32,
    ) -> Result<Self> {
        Ok(Self {
            out: BufWriter::new(File::create(path)?),
            index,
            fp: FpConfig {
                src_rate: MIC_RATE,
                mode: FpMode::Query,
                energy_gate: energy_gate && !robust,
                robust,
            },
            window_frames,
        })
    }

    /// Plays `samples` (44.1 kHz) through a fresh fingerprinter and matcher and writes one record.
    pub fn record(&mut self, cond: u32, track: i64, samples: &[f32]) -> Result<()> {
        let mut fp = Fingerprinter::new(self.fp)?;
        let open = Preset {
            min_votes: 0,
            ratio: 0.0,
            min_span_ms: 0,
            min_buckets: 0,
            confirmations: 1,
        };
        let mut matcher = Matcher::new(self.index.clone(), open, self.window_frames);
        let mut hashes = Vec::new();
        let mut f32buf = Vec::new();
        let mut rows: Vec<[u32; 6]> = Vec::with_capacity(samples.len() / BLOCK + 1);
        let mut listened = 0u64;
        for chunk in samples.chunks(BLOCK) {
            f32buf.clear();
            f32buf.extend(
                chunk
                    .iter()
                    .map(|v| (v.clamp(-1.0, 1.0) * 32767.0) as i16 as f32 / 32768.0),
            );
            hashes.clear();
            fp.push(&f32buf, &mut hashes);
            matcher.add_hashes(&hashes);
            listened += chunk.len() as u64;
            let mut row = [u32::MAX, 0, 0, 0, 0, 0];
            if listened * 1000 / MIC_RATE as u64 >= MIN_LISTEN_MS as u64 {
                if let Some(m) = matcher.evaluate(fp.frames() as u32) {
                    let info = matcher.last_info();
                    row = [
                        m.track_id as i32 as u32,
                        m.offset as i32 as u32,
                        info.v1,
                        info.v2,
                        info.span_ms,
                        info.buckets,
                    ];
                }
            }
            rows.push(row);
        }
        self.out.write_all(&cond.to_le_bytes())?;
        self.out.write_all(&track.to_le_bytes())?;
        self.out.write_all(&(rows.len() as u32).to_le_bytes())?;
        for row in &rows {
            for word in row {
                self.out.write_all(&word.to_le_bytes())?;
            }
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<()> {
        self.out.flush()?;
        Ok(())
    }
}
