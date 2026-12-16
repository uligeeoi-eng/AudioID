//! `compile`, `fp-dump`, `synth-corpus`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use audioid_core::params::{HOP, SR_FP};
use audioid_core::synth::synth_track;
use serde_json::{json, Value};

use crate::audio::{expand_inputs, load, save_wav};
use crate::lib_engine::Lib;

/// Imports every `.mp3`/`.wav` found, queues what is not compiled yet and waits for the queue,
/// i.e. the app's own import → queue → compile path (`--concurrency` is `compile.concurrency`).
pub fn compile(lib_root: &Path, inputs: &[PathBuf], concurrency: usize) -> Result<()> {
    let files = expand_inputs(inputs)?;
    if files.is_empty() {
        bail!("no .mp3/.wav files found");
    }
    let lib = Lib::open(lib_root)?;
    lib.call("settings.set", json!({ "patch": { "compile.concurrency": concurrency.clamp(1, 4), "compile.auto_dup_scan": true } }))?;

    let started = Instant::now();
    let mut ids: Vec<i64> = Vec::new();
    let mut rejected = 0usize;
    for chunk in files.chunks(100) {
        let items: Vec<Value> = chunk
            .iter()
            .map(|p| {
                let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
                let meta = std::fs::metadata(p).ok();
                json!({
                    "uri": abs.to_string_lossy(), "kind": "saf_doc",
                    "name": p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
                    "size": meta.as_ref().map_or(0, |m| m.len()),
                    "mtime": meta.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis() as i64),
                    "mime": "audio/mpeg",
                })
            })
            .collect();
        let r = lib.call("library.import", json!({ "items": items }))?;
        ids.extend(
            r["added"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_i64),
        );
        rejected += r["rejected"].as_array().map_or(0, Vec::len);
    }
    let queued = lib.call("queue.add", json!({ "selection": { "ids": ids } }))?;
    println!(
        "imported {} file(s), {} rejected; queued {}, skipped {}",
        ids.len(),
        rejected,
        queued["queued"],
        queued["skipped"]
    );

    if queued["queued"].as_i64().unwrap_or(0) > 0 {
        lib.call("queue.start", json!({}))?;
        let mut last_done = u64::MAX;
        loop {
            std::thread::sleep(Duration::from_millis(250));
            let st = lib.call("queue.state", json!({}))?;
            let done = st["done"].as_u64().unwrap_or(0)
                + st["failed"].as_u64().unwrap_or(0)
                + st["skipped"].as_u64().unwrap_or(0);
            if done != last_done {
                last_done = done;
                eprintln!(
                    "[{}/{}] {} compiled, {} failed, {} duplicate",
                    done, st["total"], st["done"], st["failed"], st["skipped"]
                );
            }
            if st["state"] == "idle" {
                break;
            }
        }
    }
    let stats = lib.call("library.stats", json!({}))?;
    println!(
        "library: {} track(s), compiled {}, failed {}, duplicates {}; {:.1} s",
        stats["total"],
        stats["by_status"]["compiled"],
        stats["by_status"]["failed"],
        stats["by_status"]["duplicate"],
        started.elapsed().as_secs_f64()
    );
    lib.engine.shutdown();
    Ok(())
}

/// Prints how a file fingerprints (density, peaks, silence share, speed).
pub fn fp_dump(path: &Path) -> Result<()> {
    use audioid_core::fp::{Fingerprinter, FpConfig, FpMode};

    let audio = load(path)?;
    let mut fp = Fingerprinter::new(FpConfig {
        src_rate: audio.rate,
        mode: FpMode::Db,
        energy_gate: true,
        robust: false,
    })?;
    let started = Instant::now();
    let mut hashes = Vec::new();
    for chunk in audio.samples.chunks(1 << 16) {
        fp.push(chunk, &mut hashes);
    }
    fp.finish(&mut hashes);
    let took = started.elapsed().as_secs_f64();
    let st = fp.stats();
    let secs = audio.seconds() as f64;
    let entries = audioid_core::fp::blob::encode_entries(&hashes)?;
    println!("file           {}", path.display());
    println!("audio          {secs:.1} s @ {} Hz", audio.rate);
    println!(
        "frames         {} (hop {} @ {} Hz), silent {} ({:.1} %)",
        st.total_frames,
        HOP,
        SR_FP,
        st.silent_frames,
        100.0 * st.silent_frames as f64 / st.total_frames.max(1) as f64
    );
    println!(
        "peaks          {} ({:.1}/s)",
        st.peaks,
        st.peaks as f64 / secs
    );
    println!(
        "hashes         {} ({:.1}/s), unique entries {} ({:.1}/s)",
        hashes.len(),
        hashes.len() as f64 / secs,
        entries.len(),
        entries.len() as f64 / secs
    );
    println!("clipped        {} samples", st.clipped_samples);
    println!(
        "time           {took:.2} s (x{:.0} realtime)",
        secs / took.max(1e-9)
    );
    Ok(())
}

/// Writes `tracks` distinct synthetic recordings (mono 16-bit WAV @ 44.1 kHz).
pub fn synth_corpus(out: &Path, tracks: usize, seed: u64, seconds: f32) -> Result<()> {
    for i in 0..tracks {
        let x = synth_track(
            seed.wrapping_mul(1_000_003).wrapping_add(i as u64),
            seconds,
            44_100,
        );
        let path = out.join(format!("synth_{i:04}.wav"));
        save_wav(&path, &x, 44_100)?;
    }
    println!(
        "wrote {tracks} tracks of {seconds:.0} s to {}",
        out.display()
    );
    Ok(())
}
