//! SPEC-037 benchmarks (not part of `test:all`): `cargo bench -p flashtrans-ai --bench tcache`.
//!
//! - NFR-037-01: one disk lookup (HMAC + read + decrypt) in a database filled to 20 MiB.
//!   Target p95 < 5 ms, p99 < 10 ms. Criterion prints the mean; the p50 / p95 / p99 line is
//!   printed from a separate sample run (look for `NFR-037-01`).
//! - NFR-037-05: thumbnail of a 2400 x 300 frame + matching against 32 entries, <= 2 ms p95.

use std::time::{Duration, Instant};

use criterion::{Criterion, criterion_group, criterion_main};
use flashtrans_ai_lib::lang::Lang;
use flashtrans_ai_lib::ocr::Frame;
use flashtrans_ai_lib::pipeline::diff::{self, Hash};
use flashtrans_ai_lib::pipeline::frame_memory::{self, FrameEntry, FrameMemory, FrameSig};
use flashtrans_ai_lib::translate::disk_cache::{EntryKey, TranslationVault};

fn key(n: usize) -> EntryKey {
    EntryKey {
        text: format!("bench-{n}"),
        source: Lang::Ja,
        target: Lang::Vi,
        engine: "local:qwen".into(),
        model_sha256: "abc".into(),
        prompt_version: 1,
        context: String::new(),
        glossary_version: 0,
    }
}

fn percentile(sorted: &[Duration], p: usize) -> Duration {
    sorted[(sorted.len() * p / 100).min(sorted.len() - 1)]
}

fn bench_disk_lookup(c: &mut Criterion) {
    let rt = tokio::runtime::Runtime::new().expect("runtime");
    let dir = tempfile::tempdir().expect("tempdir");
    let vault = TranslationVault::open(dir.path());
    // Rows of ~0.6 KB (no overflow page): the sweep keeps the database at its 20 MiB limit.
    let text = "n".repeat(500);
    let total = 40_000;
    for n in 0..total {
        vault.prepare();
        vault.put(&key(n), &text);
        if n % 100 == 0 {
            vault.flush(); // the queue holds 256 writes: let it drain
        }
    }
    vault.flush();
    eprintln!("NFR-037-01: database {} bytes", vault.bytes());

    // Entries near the end are certainly still there after the trim.
    let probe = |i: usize| key(total - 1 - (i * 7) % 5000);
    let mut i = 0usize;
    c.bench_function("nfr_037_01_disk_lookup_20mib", |b| {
        b.iter(|| {
            i += 1;
            let got = rt.block_on(vault.get(&probe(i)));
            assert!(
                got.is_some(),
                "probe {i} missed: the database was trimmed too far"
            );
        })
    });

    let mut times = Vec::new();
    for j in 0..2000 {
        let k = probe(j);
        let t0 = Instant::now();
        let got = rt.block_on(vault.get(&k));
        times.push(t0.elapsed());
        assert!(got.is_some());
    }
    times.sort();
    eprintln!(
        "NFR-037-01: p50 {:?} p95 {:?} p99 {:?} (limits 5 ms / 10 ms)",
        percentile(&times, 50),
        percentile(&times, 95),
        percentile(&times, 99)
    );
}

fn region_frame(seed: u8) -> Frame {
    // 2400 x 300: random 6 px blocks of dark / light, a different picture per seed.
    let (w, h) = (2400u32, 300u32);
    let bw = w.div_ceil(6);
    let mut state = (seed as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let mut blocks = vec![0u8; (bw * h.div_ceil(6)) as usize];
    for b in &mut blocks {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *b = if state & 1 == 0 { 20 } else { 235 };
    }
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let v = blocks[((y / 6) * bw + x / 6) as usize];
            rgba.extend_from_slice(&[v, v, v, 255]);
        }
    }
    Frame {
        width: w,
        height: h,
        rgba,
    }
}

fn entry(seed: u8, hash: Hash) -> FrameEntry {
    FrameEntry {
        sig: FrameSig {
            hash,
            thumb: frame_memory::thumb(&region_frame(seed)),
        },
        fp: 1,
        events: vec![],
        finish: None,
        last: None,
        remember: vec![],
    }
}

fn bench_frame_memory(c: &mut Criterion) {
    let frame = region_frame(200);
    let hash = diff::dhash(&frame);
    // Worst case: every one of the 32 entries has the same dHash (so the thumbnail
    // is compared) but a different picture (so no entry matches until the scan ends).
    let mut mem = FrameMemory::new();
    mem.sync(1);
    for s in 0..32u8 {
        mem.insert(entry(s, hash));
    }
    assert_eq!(mem.len(), 32);
    c.bench_function("nfr_037_05_thumb_2400x300", |b| {
        b.iter(|| frame_memory::thumb(&frame))
    });
    c.bench_function("nfr_037_05_thumb_and_match_32", |b| {
        b.iter(|| {
            let sig = FrameSig {
                hash,
                thumb: frame_memory::thumb(&frame),
            };
            mem.lookup(&sig, 1, 12)
        })
    });

    let mut times = Vec::new();
    for _ in 0..500 {
        let t0 = Instant::now();
        let sig = FrameSig {
            hash,
            thumb: frame_memory::thumb(&frame),
        };
        let _ = mem.lookup(&sig, 1, 12);
        times.push(t0.elapsed());
    }
    times.sort();
    eprintln!(
        "NFR-037-05: p50 {:?} p95 {:?} (limit 2 ms)",
        percentile(&times, 50),
        percentile(&times, 95)
    );
}

criterion_group!(benches, bench_disk_lookup, bench_frame_memory);
criterion_main!(benches);
