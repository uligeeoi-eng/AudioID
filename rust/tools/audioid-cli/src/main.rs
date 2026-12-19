//! `audioid-cli`: calibration and test tool (02 §17). It drives the same engine as the app.
//!
//! Typical session:
//!   audioid-cli synth-corpus --out /tmp/corpus --tracks 30
//!   audioid-cli compile --lib /tmp/lib /tmp/corpus
//!   audioid-cli eval --lib /tmp/lib --report /tmp/eval.json
//!   audioid-cli eval-fp --lib /tmp/lib /tmp/negatives
//!   audioid-cli bench --lib /tmp/lib

mod audio;
mod compile;
mod degrade;
mod lib_engine;
mod misc;
mod sim;
mod trace;

use std::path::PathBuf;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "audioid-cli", about = "AudioID calibration and test tool")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Write distinct synthetic recordings (WAV, 44.1 kHz) for CI and smoke tests
    SynthCorpus {
        #[arg(long)]
        out: PathBuf,
        #[arg(long, default_value_t = 20)]
        tracks: usize,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        #[arg(long, default_value_t = 60.0)]
        seconds: f32,
    },
    /// Import files/directories and compile them (import → queue → compile)
    Compile {
        #[arg(long)]
        lib: PathBuf,
        #[arg(long, default_value_t = 1)]
        concurrency: usize,
        #[arg(required = true)]
        inputs: Vec<PathBuf>,
    },
    /// Show how one file fingerprints
    FpDump { file: PathBuf },
    /// Create a degraded copy of a recording (noise, room, band limit, clipping, speed)
    Degrade(misc::DegradeArgs),
    /// Play a WAV/MP3 into the listen engine and print the events
    ListenSim {
        #[arg(long)]
        lib: PathBuf,
        file: PathBuf,
        #[command(flatten)]
        sim: sim::SimFlags,
    },
    /// Recall / wrong-match / time-to-recognition over a grid of degradations
    Eval(sim::EvalArgs),
    /// False matches on audio that is NOT in the library
    EvalFp {
        #[arg(long)]
        lib: PathBuf,
        #[command(flatten)]
        sim: sim::SimFlags,
        /// Record what the matcher sees (see `trace.rs`), in independent segments
        #[arg(long)]
        trace: Option<PathBuf>,
        /// Length of one traced segment in seconds
        #[arg(long, default_value_t = 60)]
        trace_seg_s: u32,
        #[arg(required = true)]
        negatives: Vec<PathBuf>,
    },
    /// Speed, latency and memory numbers
    Bench {
        #[arg(long)]
        lib: PathBuf,
        /// Measure listening with `listen.robust` on
        #[arg(long)]
        robust: bool,
    },
    /// Cost of one matcher evaluation by library size and evaluation interval
    BenchEval {
        #[arg(long)]
        lib: PathBuf,
    },
    /// Search index tools
    Index {
        #[command(subcommand)]
        cmd: IndexCmd,
    },
    /// Export a fingerprint pack (.aipack)
    Pack {
        #[arg(long)]
        lib: PathBuf,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        collection: Option<i64>,
    },
    /// Inspect a pack: manifest, compatibility, damaged blobs
    PackInfo { file: PathBuf },
    /// Merge a pack into a library
    PackImport {
        #[arg(long)]
        lib: PathBuf,
        #[arg(long)]
        collection: Option<i64>,
        file: PathBuf,
    },
    /// Versions, free space, index state
    Diag {
        #[arg(long)]
        lib: PathBuf,
    },
}

#[derive(Subcommand)]
enum IndexCmd {
    Build {
        #[arg(long)]
        lib: PathBuf,
    },
    Stat {
        #[arg(long)]
        lib: PathBuf,
    },
}

fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::SynthCorpus {
            out,
            tracks,
            seed,
            seconds,
        } => compile::synth_corpus(&out, tracks, seed, seconds),
        Cmd::Compile {
            lib,
            concurrency,
            inputs,
        } => compile::compile(&lib, &inputs, concurrency),
        Cmd::FpDump { file } => compile::fp_dump(&file),
        Cmd::Degrade(a) => misc::degrade_cmd(&a),
        Cmd::ListenSim { lib, file, sim } => sim::listen_sim(&lib, &file, &sim),
        Cmd::Eval(a) => sim::eval(&a),
        Cmd::EvalFp {
            lib,
            sim,
            trace,
            trace_seg_s,
            negatives,
        } => sim::eval_fp(&lib, &negatives, &sim, trace.as_deref(), trace_seg_s),
        Cmd::Bench { lib, robust } => misc::bench(&lib, robust),
        Cmd::BenchEval { lib } => misc::bench_eval(&lib),
        Cmd::Index {
            cmd: IndexCmd::Build { lib },
        } => misc::index_build(&lib),
        Cmd::Index {
            cmd: IndexCmd::Stat { lib },
        } => misc::index_stat(&lib),
        Cmd::Pack {
            lib,
            out,
            collection,
        } => misc::pack_export(&lib, &out, collection),
        Cmd::PackInfo { file } => misc::pack_info(&file),
        Cmd::PackImport {
            lib,
            collection,
            file,
        } => misc::pack_import(&lib, &file, collection),
        Cmd::Diag { lib } => misc::diag(&lib),
    }
}
