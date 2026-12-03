//! What each compute-unit assignment costs in speed and memory (measurement only, `#[ignore]`d).
//!
//! The residency harness (`residency_test`) shows the assignment decides the towers' memory
//! bill; this one measures the other side of that trade on real images: image-tower
//! throughput (serial, one predict at a time, the way the `clip-worker` thread runs
//! enrichment), warm text-query latency, the cold load of each tower, and what the process
//! holds afterwards. One process measures ONE assignment, so a caller interleaves runs
//! (A, B, A, B, …) to spread machine load evenly across the arms. Results and method:
//! `docs/notes/performance/clip-compute-units-2026-12-03.md`.
//!
//! ```sh
//! CMDR_CLIP_MODEL_DIR=<dir with both .mlmodelc> CMDR_CLIP_BENCH_DIR=<image dir> \
//!   CMDR_CLIP_COMPUTE_UNITS=all|cpu-ane|cpu|cpu-gpu \
//!   cargo nextest run -p cmdr-index --cargo-profile e2e --run-ignored only \
//!   clip::macos::compute_units_bench --no-capture
//! ```

use std::time::{Duration, Instant};

use cmdr_fs::process_memory::{current_footprint, query_vm_regions};

use super::*;
use crate::media_index::backend::vision::{VisionOcrBackend, clip_pixels_for_path};
use crate::media_index::backend::{ImageInput, VisionBackend};
use crate::media_index::clip::tokenizer::tokenize;
use crate::media_index::predicate::MediaKind;

/// Images to encode per run. Enough that the throughput settles; small enough that the
/// pre-decoded pixel buffers (602 KB each) stay well under the memory being measured.
const DEFAULT_IMAGES: usize = 200;
/// Timed passes over the image set, so a small set still gives the throughput a few
/// seconds to settle.
const PASSES: usize = 3;
/// Untimed encodes before the timed loop, so the first-predict setup stays out of it.
const WARMUP: usize = 5;
/// `MALLOC_LARGE`, as in `residency_test`.
const TAG_MALLOC_LARGE: u32 = 3;

/// Generic queries, varied so no run times one cached token sequence.
const QUERIES: &[&str] = &[
    "a dog on the beach",
    "sunset over the mountains",
    "a screenshot of a spreadsheet",
    "birthday cake with candles",
    "a red car parked on a street",
    "children playing in the snow",
    "a cat sleeping on a sofa",
    "receipt from a restaurant",
    "a forest path in autumn",
    "people at a wedding",
    "a whiteboard with diagrams",
    "boat on a lake",
    "a plate of pasta",
    "city skyline at night",
    "a passport photo",
    "flowers in a garden",
    "a train station",
    "hand-drawn sketch",
    "a baby smiling",
    "map of a country",
];

/// The assignment named by `var` (`all` when unset or unknown), with its label.
fn units_from(var: Option<&str>) -> (MLComputeUnits, &'static str) {
    match var {
        Some("cpu") => (MLComputeUnits::CPUOnly, "cpu"),
        Some("cpu-gpu") => (MLComputeUnits::CPUAndGPU, "cpu-gpu"),
        Some("cpu-ane") => (MLComputeUnits::CPUAndNeuralEngine, "cpu-ane"),
        _ => (MLComputeUnits::All, "all"),
    }
}

/// Up to `limit` image paths under `dir`, sorted, so every run encodes the same set.
fn collect_images(dir: &Path, limit: usize) -> Vec<String> {
    let exts = ["jpg", "jpeg", "png", "heic", "heif"];
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = cmdr_fs::dir_read::read_dir(&d) else {
            continue;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for path in entries {
            if path.is_dir() {
                stack.push(path);
            } else if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| exts.iter().any(|w| w.eq_ignore_ascii_case(e)))
            {
                out.push(path.to_string_lossy().into_owned());
            }
        }
    }
    out.sort();
    out.truncate(limit);
    out
}

fn image_input(path: &str) -> ImageInput {
    ImageInput {
        path: path.to_string(),
        kind: MediaKind::Image,
        bytes: None,
    }
}

/// This process's cumulative user + system CPU time, so a run can say how much CPU
/// each image's encode burned on top of how long it took.
fn process_cpu() -> Duration {
    // SAFETY: `getrusage` writes one `rusage` through the pointer; `usage` is a live,
    // zeroed local of exactly that type.
    let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: as above; `RUSAGE_SELF` is a valid selector.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } != 0 {
        return Duration::ZERO;
    }
    let tv = |t: libc::timeval| Duration::new(t.tv_sec as u64, (t.tv_usec as u32) * 1000);
    tv(usage.ru_utime) + tv(usage.ru_stime)
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn median_and_p90(mut v: Vec<f64>) -> (f64, f64) {
    v.sort_by(f64::total_cmp);
    let at = |q: f64| v[((v.len() as f64 - 1.0) * q).round() as usize];
    (at(0.5), at(0.9))
}

fn malloc_large_bytes() -> u64 {
    query_vm_regions(0)
        .and_then(|m| m.tags.iter().find(|t| t.tag == TAG_MALLOC_LARGE).map(|t| t.dirty_bytes))
        .unwrap_or(0)
}

fn load(model_dir: &Path, which: ClipTower, units: MLComputeUnits) -> Retained<MLModel> {
    load_model_with_units(&file_url(&compiled_path(model_dir, which.spec())), units)
        .expect("the compiled tower should load")
}

#[test]
#[ignore = "measurement only; needs the real CLIP model and an image dir (see module docs)"]
#[allow(
    clippy::print_stderr,
    reason = "an ignored measurement harness prints its numbers to stderr for `--no-capture`; it never runs in the app or CI"
)]
fn compute_units_throughput_latency_and_residency() {
    // Native paths straight from the environment, never app text.
    let model_dir: Option<PathBuf> = std::env::var_os("CMDR_CLIP_MODEL_DIR").map(Into::into);
    let image_dir: Option<PathBuf> = std::env::var_os("CMDR_CLIP_BENCH_DIR").map(Into::into);
    let (Some(model_dir), Some(image_dir)) = (model_dir, image_dir) else {
        eprintln!("CMDR_CLIP_MODEL_DIR or CMDR_CLIP_BENCH_DIR unset — nothing measured");
        return;
    };
    for which in [ClipTower::Image, ClipTower::Text] {
        assert!(
            compiled_path(&model_dir, which.spec()).is_dir(),
            "compile both towers first (run `residency_test` once against this dir)"
        );
    }
    let limit = std::env::var("CMDR_CLIP_BENCH_IMAGES")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_IMAGES);
    // `CMDR_CLIP_TEXT_COMPUTE_UNITS` gives the text tower its own assignment, so the
    // split (enrichment on one, queries on another) is measured as one process holds it.
    let image_var = std::env::var("CMDR_CLIP_COMPUTE_UNITS").ok();
    let text_var = std::env::var("CMDR_CLIP_TEXT_COMPUTE_UNITS").ok().or(image_var.clone());
    let (units, label) = units_from(image_var.as_deref());
    let (text_units, text_label) = units_from(text_var.as_deref());

    // The same 8 MB stack the production `clip-worker` runs predicts on.
    thread::Builder::new()
        .stack_size(8 * 1024 * 1024)
        .spawn(move || {
            // Decode first, untimed: the decode is identical under every assignment, so
            // leaving it out makes the encode ratio the strictest comparison.
            let paths = collect_images(&image_dir, limit * 2);
            let mut used = Vec::new();
            let mut pixels: Vec<Vec<f32>> = Vec::new();
            for p in &paths {
                if pixels.len() == limit {
                    break;
                }
                if let Some(px) = clip_pixels_for_path(p) {
                    used.push(p.clone());
                    pixels.push(px);
                }
            }
            assert!(pixels.len() > WARMUP, "found too few decodable images");

            // What the rest of a production enrichment costs per image, around the CLIP
            // encode: the decode + 224 crop alone (a CLIP-only re-embed pass), and decode +
            // the three Vision requests (a first-time pass, which then also hands the crop to
            // CLIP). Enrichment runs these serially with the CLIP predict on ONE worker
            // (default parallelism 1), so per-image time is the sum.
            //
            // ⚠️ Vision sets up GPU/ANE state the CLIP towers then share, so the towers'
            // footprint reads lower after it than in a fresh process. `CMDR_CLIP_BENCH_VISION=0`
            // skips this step to measure the towers alone (a search-only session).
            let footprint_start = current_footprint().unwrap_or(0);
            let t = Instant::now();
            for p in &used {
                let _ = clip_pixels_for_path(p);
            }
            let decode_ms = ms(t.elapsed()) / used.len() as f64;
            let mut vision_ms = f64::NAN;
            if std::env::var("CMDR_CLIP_BENCH_VISION").as_deref() != Ok("0") {
                let vision = VisionOcrBackend::new();
                for p in used.iter().take(WARMUP) {
                    let _ = vision.analyze_media(&image_input(p), true, None);
                }
                let t = Instant::now();
                for p in &used {
                    let _ = vision.analyze_media(&image_input(p), true, None);
                }
                vision_ms = ms(t.elapsed()) / used.len() as f64;
                drop(vision);
            }

            let footprint_before = current_footprint().unwrap_or(0);
            let large_before = malloc_large_bytes();

            let t = Instant::now();
            let image = load(&model_dir, ClipTower::Image, units);
            CoreMl
                .encode(&image, ClipInput::Pixels(&pixels[0]))
                .expect("image encode");
            let image_cold = t.elapsed();
            for p in pixels.iter().take(WARMUP) {
                CoreMl.encode(&image, ClipInput::Pixels(p)).expect("image encode");
            }
            let mut per_image = Vec::with_capacity(pixels.len() * PASSES);
            let cpu_before = process_cpu();
            let t = Instant::now();
            for p in pixels.iter().cycle().take(pixels.len() * PASSES) {
                let s = Instant::now();
                let e = CoreMl.encode(&image, ClipInput::Pixels(p)).expect("image encode");
                assert_eq!(e.len(), EMBED_DIM);
                per_image.push(ms(s.elapsed()));
            }
            let image_total = t.elapsed();
            let image_cpu = process_cpu().saturating_sub(cpu_before);
            let footprint_image = current_footprint().unwrap_or(0);

            let t = Instant::now();
            let text = load(&model_dir, ClipTower::Text, text_units);
            CoreMl
                .encode(&text, ClipInput::Ids(&tokenize("warm up")))
                .expect("text encode");
            let text_cold = t.elapsed();
            let ids: Vec<Vec<i32>> = QUERIES.iter().map(|q| tokenize(q)).collect();
            let mut per_query = Vec::new();
            for round in 0..3 {
                for q in &ids {
                    let s = Instant::now();
                    CoreMl.encode(&text, ClipInput::Ids(q)).expect("text encode");
                    if round > 0 {
                        per_query.push(ms(s.elapsed()));
                    }
                }
            }

            let footprint_after = current_footprint().unwrap_or(0);
            let large_after = malloc_large_bytes();
            let (img_med, img_p90) = median_and_p90(per_image);
            let (q_med, q_p90) = median_and_p90(per_query);
            let mb = |b: u64| b as f64 / (1024.0 * 1024.0);
            let clip_ms = ms(image_total) / (pixels.len() * PASSES) as f64;
            eprintln!(
                "RESULT image_units={label} text_units={text_label} decode_ms={decode_ms:.1} vision_ms={vision_ms:.1} \
                 clip_ms={clip_ms:.2} clip_cpu_ms={:.2} reembed_per_s={:.1} full_per_s={:.2} vision_footprint_mb={:.1}",
                ms(image_cpu) / (pixels.len() * PASSES) as f64,
                1000.0 / (decode_ms + clip_ms),
                1000.0 / (vision_ms + clip_ms),
                mb(footprint_before.saturating_sub(footprint_start)),
            );
            eprintln!(
                "RESULT image_units={label} text_units={text_label} images={}x{PASSES} img_per_s={:.1} \
                 img_ms_med={img_med:.2} img_ms_p90={img_p90:.2} image_cold_ms={:.0} text_cold_ms={:.0} \
                 query_ms_med={q_med:.2} query_ms_p90={q_p90:.2} image_footprint_mb={:.1} \
                 text_footprint_mb={:.1} footprint_delta_mb={:.1} malloc_large_delta_mb={:.1}",
                pixels.len(),
                (pixels.len() * PASSES) as f64 / image_total.as_secs_f64(),
                ms(image_cold),
                ms(text_cold),
                mb(footprint_image.saturating_sub(footprint_before)),
                mb(footprint_after.saturating_sub(footprint_image)),
                mb(footprint_after.saturating_sub(footprint_before)),
                mb(large_after.saturating_sub(large_before)),
            );
            drop((image, text));
        })
        .expect("spawn bench thread")
        .join()
        .expect("bench thread");
}
