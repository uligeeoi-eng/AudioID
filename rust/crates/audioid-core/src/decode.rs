//! MP3 → fingerprint (02 §10.2, steps 2–5). Streaming: the whole file is never held in RAM.
//!
//! Decoder error policy (02 §10.2 step 4):
//! * `DecodeError` (and other per-packet errors) → skip the packet, count it as `bad`;
//! * `ResetRequired` → reset the decoder;
//! * EOF / `UnexpectedEof` → end of stream;
//! * `bad / total > 10 %` → `E_CORRUPT`; `0 < bad <= 10 %` → `partial_decode`.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_MP3};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use xxhash_rust::xxh3::Xxh3;

use crate::dsp::Hash;
use crate::error::{ApiError, ErrorCode, Result};
use crate::fp::blob::encode_entries;
use crate::fp::{Fingerprinter, FpConfig, FpMode, FpStats};
use crate::params::{MAX_FRAMES, MAX_TRACK_S, MIN_ENTRIES, MIN_TRACK_S};
#[cfg(test)]
use crate::util::hex;

const MAX_CONSECUTIVE_ERRORS: u32 = 100;
const MAX_RESETS: u32 = 100;

/// xxh3-128 of the whole file (`content_hash`, 00 §7.2). Big-endian bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ContentHash(pub [u8; 16]);

impl ContentHash {
    #[cfg(test)]
    pub fn hex(&self) -> String {
        hex(&self.0)
    }
}

/// Streams the reader through xxh3-128. Returns the hash and the number of bytes read.
pub fn hash_reader<R: Read>(r: &mut R) -> io::Result<(ContentHash, u64)> {
    let mut h = Xxh3::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        total += n as u64;
    }
    Ok((ContentHash(h.digest128().to_be_bytes()), total))
}

/// Counts bytes read by the decoder (for progress) and exposes the file length to Symphonia.
struct CountingSource<R> {
    inner: R,
    count: Arc<AtomicU64>,
    len: Option<u64>,
}

impl<R: Read> Read for CountingSource<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.inner.read(buf)?;
        self.count.fetch_add(n as u64, Ordering::Relaxed);
        Ok(n)
    }
}

impl<R: Seek> Seek for CountingSource<R> {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.inner.seek(pos)
    }
}

impl<R: Read + Seek + Send + Sync> MediaSource for CountingSource<R> {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        self.len
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DecodeStats {
    pub total_packets: u32,
    pub bad_packets: u32,
    pub cancelled: bool,
}

fn not_mp3(why: impl std::fmt::Display) -> ApiError {
    ApiError::new(ErrorCode::NotMp3, format!("not a decodable MP3: {why}"))
}

/// Decodes an MP3 stream and hands mono `f32` chunks (with their sample rate) to `on_pcm`.
/// `progress` receives the number of bytes read so far (every few packets; the caller throttles).
pub fn decode_stream<R>(
    source: R,
    byte_len: Option<u64>,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(u64),
    on_pcm: &mut dyn FnMut(&[f32], u32),
) -> Result<DecodeStats>
where
    R: Read + Seek + Send + Sync + 'static,
{
    let read_bytes = Arc::new(AtomicU64::new(0));
    let src = CountingSource {
        inner: source,
        count: read_bytes.clone(),
        len: byte_len,
    };
    let mss = MediaSourceStream::new(Box::new(src), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    hint.with_extension("mp3");

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| match e {
            SymError::IoError(io) => ApiError::from(io),
            other => not_mp3(other),
        })?;
    let mut format = probed.format;

    let (track_id, params) = {
        let track = format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec == CODEC_TYPE_MP3)
            .ok_or_else(|| not_mp3("no MP3 track"))?;
        (track.id, track.codec_params.clone())
    };
    let mut decoder = symphonia::default::get_codecs()
        .make(&params, &DecoderOptions::default())
        .map_err(not_mp3)?;

    let mut stats = DecodeStats::default();
    let mut sample_buf: Option<(SampleBuffer<f32>, usize)> = None;
    let mut mono: Vec<f32> = Vec::new();
    let mut stream_rate = 0u32;
    let (mut consecutive_errors, mut resets) = (0u32, 0u32);

    loop {
        if cancelled() {
            stats.cancelled = true;
            break;
        }
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(SymError::ResetRequired) => {
                decoder.reset();
                resets += 1;
                if resets > MAX_RESETS {
                    break;
                }
                continue;
            }
            Err(_) => {
                stats.total_packets += 1;
                stats.bad_packets += 1;
                consecutive_errors += 1;
                if consecutive_errors > MAX_CONSECUTIVE_ERRORS {
                    break;
                }
                continue;
            }
        };
        if packet.track_id() != track_id {
            continue;
        }
        consecutive_errors = 0;
        stats.total_packets += 1;
        if stats.total_packets % 16 == 0 {
            progress(read_bytes.load(Ordering::Relaxed));
        }

        match decoder.decode(&packet) {
            Ok(decoded) => {
                let spec = *decoded.spec();
                let channels = spec.channels.count().max(1);
                if stream_rate == 0 {
                    stream_rate = spec.rate;
                } else if spec.rate != stream_rate {
                    stats.bad_packets += 1; // rate change mid-stream is not supported
                    continue;
                }
                let capacity = decoded.capacity();
                if sample_buf.as_ref().is_none_or(|(_, cap)| *cap < capacity) {
                    sample_buf = Some((SampleBuffer::<f32>::new(capacity as u64, spec), capacity));
                }
                if let Some((sb, _)) = sample_buf.as_mut() {
                    sb.copy_interleaved_ref(decoded);
                    let samples = sb.samples();
                    mono.clear();
                    if channels == 1 {
                        mono.extend_from_slice(samples);
                    } else {
                        let inv = 1.0 / channels as f32;
                        for frame in samples.chunks_exact(channels) {
                            mono.push(frame.iter().sum::<f32>() * inv);
                        }
                    }
                    on_pcm(&mono, stream_rate);
                }
            }
            Err(SymError::ResetRequired) => {
                decoder.reset();
                resets += 1;
                if resets > MAX_RESETS {
                    break;
                }
            }
            Err(_) => stats.bad_packets += 1,
        }
    }
    progress(read_bytes.load(Ordering::Relaxed));
    Ok(stats)
}

/// Decodes a whole MP3 into mono samples at its own rate (tools and tests; not used by the app).
pub fn decode_mp3_mono<R>(source: R, byte_len: Option<u64>) -> Result<(Vec<f32>, u32)>
where
    R: Read + Seek + Send + Sync + 'static,
{
    let mut all: Vec<f32> = Vec::new();
    let mut rate = 0u32;
    let mut on_pcm = |pcm: &[f32], r: u32| {
        rate = r;
        all.extend_from_slice(pcm);
    };
    decode_stream(source, byte_len, &|| false, &mut |_| {}, &mut on_pcm)?;
    if rate == 0 {
        return Err(not_mp3("no audio decoded"));
    }
    Ok((all, rate))
}

/// Duration estimate for a freshly imported file (02 §11): the Xing/Info/VBRI frame count when
/// present, otherwise `payload_bytes * 8 / bitrate` of the first frame. Rejects non-MP3 data.
pub fn probe_duration_ms(file: &mut File, size: u64) -> Result<u64> {
    const SCAN: usize = 256 * 1024;
    file.seek(SeekFrom::Start(0))?;
    let mut buf = vec![0u8; SCAN.min(size as usize).max(1)];
    let n = {
        let mut got = 0;
        while got < buf.len() {
            let k = file.read(&mut buf[got..])?;
            if k == 0 {
                break;
            }
            got += k;
        }
        got
    };
    let buf = &buf[..n];

    // Skip an ID3v2 tag if there is one.
    let mut start = 0usize;
    if buf.len() >= 10 && &buf[0..3] == b"ID3" {
        let sz = ((buf[6] as usize & 0x7F) << 21)
            | ((buf[7] as usize & 0x7F) << 14)
            | ((buf[8] as usize & 0x7F) << 7)
            | (buf[9] as usize & 0x7F);
        start = 10 + sz;
    }
    let frame_at = |pos: usize| -> Option<(u32, u32, u32, bool, usize)> {
        // (bitrate_kbps, sample_rate, samples_per_frame, mono, frame_len)
        let h = buf.get(pos..pos + 4)?;
        if h[0] != 0xFF || (h[1] & 0xE0) != 0xE0 {
            return None;
        }
        let version = (h[1] >> 3) & 3; // 3 = MPEG1, 2 = MPEG2, 0 = MPEG2.5
        let layer = (h[1] >> 1) & 3; // 1 = Layer III
        if version == 1 || layer != 1 {
            return None;
        }
        let (br_i, sr_i) = ((h[2] >> 4) as usize, ((h[2] >> 2) & 3) as usize);
        if br_i == 0 || br_i == 15 || sr_i == 3 {
            return None;
        }
        const BR1: [u32; 15] = [
            0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ];
        const BR2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
        let (bitrate, rate, spf) = match version {
            3 => (BR1[br_i], [44_100, 48_000, 32_000][sr_i], 1152),
            2 => (BR2[br_i], [22_050, 24_000, 16_000][sr_i], 576),
            _ => (BR2[br_i], [11_025, 12_000, 8_000][sr_i], 576),
        };
        let padding = ((h[2] >> 1) & 1) as u32;
        let len = (spf / 8 * bitrate * 1000 / rate + padding) as usize;
        Some((bitrate, rate, spf, (h[3] >> 6) == 3, len))
    };

    // First frame that is followed by another valid frame (rejects accidental sync patterns).
    let mut pos = start;
    let found = loop {
        if pos + 4 > buf.len() {
            return Err(not_mp3("no MPEG audio frame found"));
        }
        if let Some(f) = frame_at(pos) {
            let next = pos + f.4;
            if f.4 > 4 && (next + 4 > buf.len() || frame_at(next).is_some()) {
                break (pos, f);
            }
        }
        pos += 1;
    };
    let (pos, (bitrate, rate, spf, mono, _len)) = found;

    // Xing / Info / VBRI frame count.
    let side = match (spf == 1152, mono) {
        (true, true) => 17,
        (true, false) => 32,
        (false, true) => 9,
        (false, false) => 17,
    };
    let be32 = |at: usize| {
        buf.get(at..at + 4)
            .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
    };
    let xing = pos + 4 + side;
    if let Some(tag) = buf.get(xing..xing + 4) {
        if (tag == b"Xing" || tag == b"Info") && be32(xing + 4).is_some_and(|f| f & 1 != 0) {
            if let Some(frames) = be32(xing + 8).filter(|f| *f > 0) {
                return Ok(frames as u64 * spf as u64 * 1000 / rate as u64);
            }
        }
    }
    let vbri = pos + 4 + 32;
    if buf.get(vbri..vbri + 4).is_some_and(|t| t == b"VBRI") {
        if let Some(frames) = be32(vbri + 14).filter(|f| *f > 0) {
            return Ok(frames as u64 * spf as u64 * 1000 / rate as u64);
        }
    }
    let payload = size.saturating_sub(pos as u64);
    Ok(payload * 8 / bitrate.max(1) as u64)
}

#[derive(Clone, Debug)]
pub struct CompileOutcome {
    /// Sorted, de-duplicated blob entries (`(h << 20) | t`).
    pub entries: Vec<u64>,
    pub total_frames: u32,
    /// Exact: `decoded_samples / src_rate`.
    pub duration_ms: u64,
    pub src_rate: u32,
    pub stats: FpStats,
    pub bad_packets: u32,
    pub total_packets: u32,
}

impl CompileOutcome {
    /// `warn_flags |= PARTIAL_DECODE` (00 §7.2) when some packets were skipped.
    pub fn partial_decode(&self) -> bool {
        self.bad_packets > 0
    }
}

pub enum CompileResult {
    Done(CompileOutcome),
    Cancelled,
}

/// Decode + fingerprint one MP3 (02 §10.2 steps 3–5). The caller has already hashed the file and
/// rewound it. `cancelled` is polled per packet.
pub fn compile_mp3<R>(
    source: R,
    byte_len: Option<u64>,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(u64),
) -> Result<CompileResult>
where
    R: Read + Seek + Send + Sync + 'static,
{
    let mut fp: Option<Fingerprinter> = None;
    let mut hashes: Vec<Hash> = Vec::new();
    let mut decoded_samples = 0u64;
    let mut rate = 0u32;
    let mut setup_error: Option<ApiError> = None;

    let stats = {
        let mut on_pcm = |mono: &[f32], r: u32| {
            if setup_error.is_some() {
                return;
            }
            if fp.is_none() {
                let cfg = FpConfig {
                    src_rate: r,
                    mode: FpMode::Db,
                    energy_gate: true,
                    robust: false,
                };
                match Fingerprinter::new(cfg) {
                    Ok(f) => {
                        fp = Some(f);
                        rate = r;
                    }
                    Err(e) => {
                        setup_error = Some(e);
                        return;
                    }
                }
            }
            if let Some(f) = fp.as_mut() {
                f.push(mono, &mut hashes);
                decoded_samples += mono.len() as u64;
            }
        };
        decode_stream(source, byte_len, cancelled, progress, &mut on_pcm)?
    };

    if let Some(e) = setup_error {
        return Err(e);
    }
    if stats.cancelled {
        return Ok(CompileResult::Cancelled);
    }
    let Some(fp) = fp else {
        return Err(if stats.total_packets == 0 {
            not_mp3("no audio packets")
        } else {
            ApiError::new(ErrorCode::Corrupt, "no packet could be decoded")
        });
    };
    if stats.total_packets > 0 && u64::from(stats.bad_packets) * 10 > u64::from(stats.total_packets)
    {
        return Err(ApiError::new(
            ErrorCode::Corrupt,
            format!(
                "{} of {} packets are damaged",
                stats.bad_packets, stats.total_packets
            ),
        ));
    }

    finalize(fp, hashes, decoded_samples, rate, stats).map(CompileResult::Done)
}

/// Fingerprint raw mono samples with exactly the same checks as an MP3 (tools and tests).
pub fn compile_pcm(mono: &[f32], src_rate: u32) -> Result<CompileOutcome> {
    let mut fp = Fingerprinter::new(FpConfig {
        src_rate,
        mode: FpMode::Db,
        energy_gate: true,
        robust: false,
    })?;
    let mut hashes = Vec::new();
    for chunk in mono.chunks(1 << 16) {
        fp.push(chunk, &mut hashes);
    }
    finalize(
        fp,
        hashes,
        mono.len() as u64,
        src_rate,
        DecodeStats::default(),
    )
}

/// Shared tail of the compile pipeline: flush, duration limits, entry encoding, `E_NO_FEATURES`.
fn finalize(
    mut fp: Fingerprinter,
    mut hashes: Vec<Hash>,
    decoded_samples: u64,
    rate: u32,
    stats: DecodeStats,
) -> Result<CompileOutcome> {
    fp.finish(&mut hashes);

    let seconds = decoded_samples as f64 / rate.max(1) as f64;
    if seconds < MIN_TRACK_S as f64 {
        return Err(ApiError::new(
            ErrorCode::TooShort,
            format!("{seconds:.1} s of audio"),
        ));
    }
    if seconds > MAX_TRACK_S as f64 || fp.frames() > MAX_FRAMES as u64 {
        return Err(ApiError::new(
            ErrorCode::TooLong,
            format!("{seconds:.0} s of audio"),
        ));
    }
    let entries = encode_entries(&hashes)?;
    if entries.len() < MIN_ENTRIES {
        return Err(ApiError::new(
            ErrorCode::NoFeatures,
            format!("only {} fingerprint entries", entries.len()),
        ));
    }
    Ok(CompileOutcome {
        entries,
        total_frames: fp.frames() as u32,
        duration_ms: decoded_samples * 1000 / rate.max(1) as u64,
        src_rate: rate,
        stats: fp.stats(),
        bad_packets: stats.bad_packets,
        total_packets: stats.total_packets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    /// MPEG-1 Layer III, 128 kbps, 44.1 kHz, stereo, no padding, no CRC: 417-byte frames.
    /// All-zero payload decodes to silence. Hand-made fixture (there is no encoder in the build).
    fn silent_mp3(frames: usize) -> Vec<u8> {
        let mut v = Vec::new();
        for _ in 0..frames {
            v.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
            v.resize(v.len() + 417 - 4, 0u8);
        }
        v
    }

    fn run(bytes: Vec<u8>) -> Result<CompileResult> {
        let len = bytes.len() as u64;
        compile_mp3(Cursor::new(bytes), Some(len), &|| false, &mut |_| {})
    }

    fn err_code(r: Result<CompileResult>) -> ErrorCode {
        match r {
            Err(e) => e.code,
            Ok(_) => panic!("expected an error"),
        }
    }

    #[test]
    fn hash_is_stable_and_content_sensitive() {
        let (a, na) = hash_reader(&mut Cursor::new(b"hello world".to_vec())).unwrap();
        let (b, _) = hash_reader(&mut Cursor::new(b"hello world".to_vec())).unwrap();
        let (c, _) = hash_reader(&mut Cursor::new(b"hello worle".to_vec())).unwrap();
        assert_eq!((a, na), (b, 11));
        assert_ne!(a, c);
        assert_eq!(a.hex().len(), 32);
    }

    #[test]
    fn garbage_is_not_mp3() {
        assert_eq!(err_code(run(vec![0x55; 5000])), ErrorCode::NotMp3);
        assert_eq!(err_code(run(Vec::new())), ErrorCode::NotMp3);
        assert_eq!(
            err_code(run(b"RIFF....WAVEfmt ".repeat(200))),
            ErrorCode::NotMp3
        );
    }

    #[test]
    fn very_short_stream_is_too_short() {
        // 40 frames ≈ 1.04 s
        assert_eq!(err_code(run(silent_mp3(40))), ErrorCode::TooShort);
    }

    #[test]
    fn silence_has_no_features() {
        // 250 frames ≈ 6.5 s of digital silence: decodes fine, but the gate leaves no peaks.
        assert_eq!(err_code(run(silent_mp3(250))), ErrorCode::NoFeatures);
    }

    #[test]
    fn cancellation_is_reported_not_an_error() {
        let bytes = silent_mp3(250);
        let len = bytes.len() as u64;
        let r = compile_mp3(Cursor::new(bytes), Some(len), &|| true, &mut |_| {}).unwrap();
        assert!(matches!(r, CompileResult::Cancelled));
    }

    #[test]
    fn compile_pcm_applies_the_same_limits() {
        let short = crate::synth::synth_track(1, 2.0, 44_100);
        assert_eq!(
            compile_pcm(&short, 44_100).unwrap_err().code,
            ErrorCode::TooShort
        );
        assert_eq!(
            compile_pcm(&vec![0.0; 44_100 * 8], 44_100)
                .unwrap_err()
                .code,
            ErrorCode::NoFeatures
        );
        let ok = compile_pcm(&crate::synth::synth_track(2, 20.0, 44_100), 44_100).unwrap();
        assert!(ok.entries.len() >= MIN_ENTRIES);
        assert_eq!(ok.duration_ms, 20_000);
        assert!(!ok.partial_decode());
    }

    #[test]
    fn probe_estimates_cbr_duration_and_rejects_garbage() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("a.mp3");
        std::fs::write(&p, silent_mp3(100)).unwrap();
        let mut f = File::open(&p).unwrap();
        let ms = probe_duration_ms(&mut f, 100 * 417).unwrap();
        // 100 frames * 1152 samples / 44100 Hz = 2612 ms (CBR estimate from the file size)
        assert!((2500..2700).contains(&ms), "{ms}");

        let g = dir.path().join("b.mp3");
        std::fs::write(&g, vec![0x11u8; 4000]).unwrap();
        let e = probe_duration_ms(&mut File::open(&g).unwrap(), 4000).unwrap_err();
        assert_eq!(e.code, ErrorCode::NotMp3);
    }

    #[test]
    fn probe_prefers_the_xing_frame_count_and_skips_id3() {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"ID3\x03\x00\x00\x00\x00\x00\x0A"); // 10-byte tag body
        bytes.extend_from_slice(&[0u8; 10]);
        let mut first = vec![0u8; 417];
        first[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
        let xing = 4 + 32;
        first[xing..xing + 4].copy_from_slice(b"Xing");
        first[xing + 4..xing + 8].copy_from_slice(&1u32.to_be_bytes());
        first[xing + 8..xing + 12].copy_from_slice(&1000u32.to_be_bytes());
        bytes.extend_from_slice(&first);
        for _ in 0..5 {
            bytes.extend_from_slice(&[0xFF, 0xFB, 0x90, 0x00]);
            bytes.resize(bytes.len() + 413, 0);
        }
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.mp3");
        std::fs::write(&p, &bytes).unwrap();
        let ms = probe_duration_ms(&mut File::open(&p).unwrap(), bytes.len() as u64).unwrap();
        assert_eq!(ms, 1000 * 1152 * 1000 / 44_100);
    }

    #[test]
    fn decode_mp3_mono_reports_rate_and_length() {
        let bytes = silent_mp3(100);
        let len = bytes.len() as u64;
        let (pcm, rate) = decode_mp3_mono(Cursor::new(bytes), Some(len)).unwrap();
        assert_eq!(rate, 44_100);
        // 100 frames * 1152 samples (allow a frame of decoder delay either way)
        assert!((pcm.len() as i64 - 115_200).abs() <= 2304, "{}", pcm.len());
        assert!(pcm.iter().all(|v| v.abs() < 1e-3));
    }
}
