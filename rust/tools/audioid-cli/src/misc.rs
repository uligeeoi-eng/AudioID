//! `degrade`, `bench`, `index`, `pack`, `pack-info`, `pack-import`, `diag`.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{bail, Context, Result};
use audioid_core::engine::listen::ListenSettings;
use audioid_core::fp::{Fingerprinter, FpConfig, FpMode};
use audioid_core::matcher::Matcher;
use audioid_core::params::{preset, Sensitivity, MIC_RATE};
use audioid_core::synth::Lcg;
use serde_json::{json, Value};

use crate::audio::{load, save_wav};
use crate::degrade::{self, Degrade};
use crate::lib_engine::Lib;
use crate::sim::Sim;

#[derive(Clone, Debug, clap::Args)]
pub struct DegradeArgs {
    pub input: PathBuf,
    #[arg(long)]
    pub out: PathBuf,
    /// Start offset in seconds
    #[arg(long, default_value_t = 0.0)]
    pub from: f32,
    /// Length in seconds (0 = to the end)
    #[arg(long, default_value_t = 0.0)]
    pub len: f32,
    #[arg(long)]
    pub snr: Option<f32>,
    #[arg(long)]
    pub pink: bool,
    #[arg(long)]
    pub gain: Option<f32>,
    /// "low,high" Hz
    #[arg(long)]
    pub band: Option<String>,
    #[arg(long)]
    pub clip: Option<f32>,
    #[arg(long)]
    pub speed: Option<f32>,
    /// Room impulse response (mono WAV)
    #[arg(long)]
    pub ir: Option<PathBuf>,
    #[arg(long, default_value_t = 1)]
    pub seed: u64,
}

pub fn degrade_cmd(a: &DegradeArgs) -> Result<()> {
    let x = load(&a.input)?.at_rate(MIC_RATE)?;
    let from = (a.from * MIC_RATE as f32) as usize;
    let to = if a.len > 0.0 {
        from + (a.len * MIC_RATE as f32) as usize
    } else {
        x.len()
    };
    if from >= x.len() {
        bail!("--from is past the end of the file");
    }
    let clip = &x[from..to.min(x.len())];
    let band = match &a.band {
        Some(b) => {
            let (lo, hi) = b
                .split_once(',')
                .context("--band must look like 300,4000")?;
            Some([lo.trim().parse()?, hi.trim().parse()?])
        }
        None => None,
    };
    let spec = Degrade {
        name: "cli".into(),
        snr_db: a.snr,
        pink: a.pink,
        gain_db: a.gain,
        band,
        clip_db: a.clip,
        speed: a.speed,
        ir: a.ir.as_ref().map(|p| p.to_string_lossy().into_owned()),
    };
    let ir = match &a.ir {
        Some(p) => Some(load(p)?.at_rate(MIC_RATE)?),
        None => None,
    };
    let y = degrade::apply(&spec, clip, MIC_RATE, ir.as_deref(), &mut Lcg::new(a.seed))?;
    save_wav(&a.out, &y, MIC_RATE)?;
    println!(
        "wrote {} ({:.1} s)",
        a.out.display(),
        y.len() as f32 / MIC_RATE as f32
    );
    Ok(())
}

fn rss_kb() -> Option<u64> {
    std::fs::read_to_string("/proc/self/status")
        .ok()?
        .lines()
        .find_map(|l| l.strip_prefix("VmRSS:"))
        .and_then(|v| v.split_whitespace().next()?.parse().ok())
}

fn pct(sorted: &[f64], p: f64) -> f64 {
    sorted
        .get(((sorted.len() as f64 - 1.0) * p).round() as usize)
        .copied()
        .unwrap_or(0.0)
}

/// Performance numbers against the budgets of 00 §14 / 02 §19 (run it on a device build too).
pub fn bench(lib_root: &Path, robust: bool) -> Result<()> {
    let lib = Lib::open(lib_root)?;
    let tracks: Vec<_> = lib
        .tracks()?
        .into_iter()
        .filter(|t| t.src.is_some())
        .collect();
    let first = tracks
        .first()
        .context("the library has no track with a source file; run `compile`")?;
    let src = first.src.clone().unwrap_or_default();

    // 1. fingerprinting speed
    let audio = load(Path::new(&src))?;
    let mut fp = Fingerprinter::new(FpConfig {
        src_rate: audio.rate,
        mode: FpMode::Db,
        energy_gate: true,
        robust: false,
    })?;
    let t0 = Instant::now();
    let mut hashes = Vec::new();
    for c in audio.samples.chunks(1 << 16) {
        fp.push(c, &mut hashes);
    }
    fp.finish(&mut hashes);
    let took = t0.elapsed().as_secs_f64();
    println!(
        "fingerprint  {:.1} s of audio in {:.2} s  (x{:.0} realtime; budget: 4 min in <= 3 s)",
        audio.seconds(),
        took,
        audio.seconds() as f64 / took.max(1e-9)
    );

    // 2. index
    let t0 = Instant::now();
    lib.call("index.rebuild", json!({}))?;
    let stats = lib.call("library.stats", json!({}))?;
    println!(
        "index        built in {:.2} s: {} tracks, {} entries, {:.1} MiB",
        t0.elapsed().as_secs_f64(),
        stats["index"]["tracks"],
        stats["index"]["entries"],
        stats["index"]["bytes"].as_f64().unwrap_or(0.0) / 1048576.0
    );

    // 3. listening latency: push() per 100 ms chunk, evaluation spikes included
    let (index, names) = lib.index_snapshot()?;
    let mut sim = Sim::with_index(
        index,
        names,
        ListenSettings {
            pause_s: 0,
            robust,
            ..ListenSettings::default()
        },
    )?;
    let mic = audio.at_rate(MIC_RATE)?;
    let clip = &mic[..mic.len().min(MIC_RATE as usize * 40)];
    let mut times = Vec::new();
    for chunk in clip.chunks(MIC_RATE as usize / 10) {
        let t = Instant::now();
        let _ = sim.step(chunk);
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(|a, b| a.total_cmp(b));
    println!("push(100ms)  p50 {:.2} ms  p95 {:.2} ms  max {:.2} ms  (budget: p95 <= 20 ms with evaluation)", pct(&times, 0.5), pct(&times, 0.95), times.last().copied().unwrap_or(0.0));
    if let Some(kb) = rss_kb() {
        println!("memory       RSS {:.1} MiB", kb as f64 / 1024.0);
    }
    lib.engine.shutdown();
    Ok(())
}

/// Stage 0 of docs/ROADMAP_SPEED_MEMORY.md: how much one `Matcher::evaluate` costs, with the
/// fingerprinter and the vote ring fed frame by frame, at several evaluation intervals.
pub fn bench_eval(lib_root: &Path) -> Result<()> {
    const FRAME: usize = (MIC_RATE as usize / 11_025) * 256; // one fingerprint frame of mic samples
    let lib = Lib::open(lib_root)?;
    let first = lib
        .tracks()?
        .into_iter()
        .find_map(|t| t.src)
        .context("the library has no track with a source file; run `compile`")?;
    let known = load(Path::new(&first))?.at_rate(MIC_RATE)?;
    let other = audioid_core::synth::synth_track(987_654, 40.0, MIC_RATE);
    let (index, _) = lib.index_snapshot()?;
    println!(
        "clip      interval window thr  votes   p50 ms   p95 ms   max ms   CPU share of real time"
    );
    for (label, mic) in [("known", &known[..]), ("unknown", &other[..])] {
        let clip = &mic[..mic.len().min(MIC_RATE as usize * 40)];
        for (every, threads, window) in [
            (1u32, 1u32, 430u32),
            (1, 4, 430),
            (4, 1, 430),
            (22, 1, 430),
            (1, 1, 2584),
            (1, 2, 2584),
            (1, 4, 2584),
        ] {
            let mut fp = Fingerprinter::new(FpConfig {
                src_rate: MIC_RATE,
                mode: FpMode::Query,
                energy_gate: true,
                robust: false,
            })?;
            let mut m = Matcher::new(index.clone(), preset(Sensitivity::Balanced), window);
            m.set_threads(threads);
            let (mut hashes, mut times) = (Vec::new(), Vec::new());
            let mut votes = 0usize;
            let mut since = 0;
            for chunk in clip.chunks(FRAME) {
                hashes.clear();
                fp.push(chunk, &mut hashes);
                m.add_hashes(&hashes);
                since += 1;
                if since >= every {
                    since = 0;
                    votes = votes.max(m.vote_count());
                    let t = Instant::now();
                    let _ = m.evaluate(fp.frames() as u32);
                    times.push(t.elapsed().as_secs_f64() * 1000.0);
                }
            }
            let secs = clip.len() as f64 / MIC_RATE as f64;
            let total: f64 = times.iter().sum();
            times.sort_by(|a, b| a.total_cmp(b));
            println!(
                "{label:<9} {:>6.0} ms {:>5} s {:>3} {:>7} {:>8.3} {:>8.3} {:>8.3}   {:.3} %",
                every as f64 * 23.2,
                window as f64 * 23.2 / 1000.0,
                threads,
                votes,
                pct(&times, 0.5),
                pct(&times, 0.95),
                times.last().copied().unwrap_or(0.0),
                total / 10.0 / secs
            );
        }
    }
    lib.engine.shutdown();
    Ok(())
}

pub fn index_build(lib_root: &Path) -> Result<()> {
    let lib = Lib::open(lib_root)?;
    let t0 = Instant::now();
    lib.call("index.rebuild", json!({}))?;
    index_stat_of(&lib)?;
    println!("built in {:.2} s", t0.elapsed().as_secs_f64());
    lib.engine.shutdown();
    Ok(())
}

pub fn index_stat(lib_root: &Path) -> Result<()> {
    let lib = Lib::open(lib_root)?;
    index_stat_of(&lib)
}

fn index_stat_of(lib: &Lib) -> Result<()> {
    let s = lib.call("library.stats", json!({}))?;
    println!("{}", serde_json::to_string_pretty(&s["index"])?);
    Ok(())
}

pub fn pack_export(lib_root: &Path, out: &Path, collection: Option<i64>) -> Result<()> {
    let lib = Lib::open(lib_root)?;
    let file = File::create(out).with_context(|| format!("create {}", out.display()))?;
    let mut args = json!({ "fd": file.as_raw_fd() });
    if let Some(c) = collection {
        args["collection_id"] = json!(c);
    }
    let r = lib.call("pack.export_to_fd", args)?;
    println!("{}", serde_json::to_string_pretty(&r)?);
    Ok(())
}

pub fn pack_info(file: &Path) -> Result<()> {
    let r = audioid_core::pack::inspect(
        File::open(file).with_context(|| format!("open {}", file.display()))?,
    )?;
    println!("{}", serde_json::to_string_pretty(&r)?);
    Ok(())
}

pub fn pack_import(lib_root: &Path, file: &Path, collection: Option<i64>) -> Result<()> {
    let lib = Lib::open(lib_root)?;
    let f = File::open(file).with_context(|| format!("open {}", file.display()))?;
    let name = file.file_stem().map(|s| s.to_string_lossy().into_owned());
    let mut args = json!({ "fd": f.as_raw_fd(), "fallback_name": name });
    if let Some(c) = collection {
        args["collection_id"] = json!(c);
    }
    let r = lib.call("pack.import_from_fd", args)?;
    println!("{}", serde_json::to_string_pretty(&r)?);
    lib.engine.shutdown();
    Ok(())
}

pub fn diag(lib_root: &Path) -> Result<()> {
    let lib = Lib::open(lib_root)?;
    let r: Value = lib.call("diag.info", json!({}))?;
    println!("{}", serde_json::to_string_pretty(&r)?);
    Ok(())
}
