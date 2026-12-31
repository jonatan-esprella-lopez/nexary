#![forbid(unsafe_code)]

//! `nex-bench`: Benchmark Lab reproducible (`benchmarks/protocolo.md`, NX-012)
//! + Hyperion Codec opt-in con límites anti-bomba y checksum SHA-256 (ADR-008, E09, B10).

use nex_codegen_rust::{emit_rust, emit_rust_with_stats};
use nex_core::storage::InventoryStore;
use nex_mir::{evaluate_with_stats, lower_and_check};
use nex_sema::analyze;
use nex_shield::sha256_hex;
use nex_syntax::parse;
use nex_ui::{CanvasApp, HeadlessSession};
use nex_ui_ir::{virtual_window, UiNode, UiNodeKind, VirtualRow};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

/// Sample row matching `benchmarks/samples.csv` and `benchmarks/analyze.py`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchSample {
    pub framework: String,
    pub commit: String,
    pub target: String,
    pub device: String,
    pub workload: String,
    pub metric: String,
    pub unit: String,
    pub run: usize,
    pub value: f64,
}

/// Safe bounded asset Codec interface (`arquitectura/06_escalabilidad.md`, ADR-008).
pub trait Codec {
    fn name(&self) -> &'static str;
    fn encode(&self, input: &[u8]) -> Result<Vec<u8>, String>;
    fn decode(&self, input: &[u8], max_output_bytes: usize) -> Result<Vec<u8>, String>;
}

#[derive(Debug, Default)]
pub struct RawCodec;

impl Codec for RawCodec {
    fn name(&self) -> &'static str {
        "raw"
    }
    fn encode(&self, input: &[u8]) -> Result<Vec<u8>, String> {
        Ok(input.to_vec())
    }
    fn decode(&self, input: &[u8], max_output_bytes: usize) -> Result<Vec<u8>, String> {
        if input.len() > max_output_bytes {
            return Err("raw payload exceeds max_output_bytes".to_string());
        }
        Ok(input.to_vec())
    }
}

/// Hyperion prototype block codec: magic `NXHY` + version 1 + u32 uncompressed len + 32-byte SHA-256 + RLE stream.
/// Enforces strict decompression expansion limits against hostile payloads.
#[derive(Debug, Default)]
pub struct HyperionCodec;

impl Codec for HyperionCodec {
    fn name(&self) -> &'static str {
        "hyperion-v1"
    }

    fn encode(&self, input: &[u8]) -> Result<Vec<u8>, String> {
        let len_u32 = u32::try_from(input.len()).map_err(|_| "input > u32::MAX".to_string())?;
        let digest_hex = sha256_hex(input);
        let mut out = Vec::with_capacity(4 + 1 + 4 + 64 + input.len() / 2);
        out.extend_from_slice(b"NXHY");
        out.push(1);
        out.extend_from_slice(&len_u32.to_le_bytes());
        out.extend_from_slice(digest_hex.as_bytes());

        let mut i = 0;
        while i < input.len() {
            let b = input[i];
            let mut run = 1u8;
            while i + (run as usize) < input.len() && input[i + (run as usize)] == b && run < 255 {
                run += 1;
            }
            out.push(run);
            out.push(b);
            i += run as usize;
        }
        Ok(out)
    }

    fn decode(&self, input: &[u8], max_output_bytes: usize) -> Result<Vec<u8>, String> {
        const HEADER: usize = 4 + 1 + 4 + 64;
        if input.len() < HEADER || &input[0..4] != b"NXHY" || input[4] != 1 {
            return Err("invalid Hyperion header or version".to_string());
        }
        let expected_len = u32::from_le_bytes([input[5], input[6], input[7], input[8]]) as usize;
        if expected_len > max_output_bytes {
            return Err(format!(
                "decompression bomb blocked: declared {expected_len} > max {max_output_bytes}"
            ));
        }
        let expected_hash =
            std::str::from_utf8(&input[9..73]).map_err(|_| "invalid digest utf8".to_string())?;
        let payload = &input[HEADER..];
        let (chunks, rem) = payload.as_chunks::<2>();
        if !rem.is_empty() {
            return Err("truncated Hyperion RLE stream".to_string());
        }
        let mut out = Vec::with_capacity(expected_len.min(1024 * 1024));
        for chunk in chunks {
            let count = chunk[0] as usize;
            let byte = chunk[1];
            if count == 0 || out.len().saturating_add(count) > expected_len {
                return Err("corrupt Hyperion run exceeds declared length".to_string());
            }
            out.resize(out.len() + count, byte);
        }
        if out.len() != expected_len {
            return Err("Hyperion decoded length mismatch".to_string());
        }
        if sha256_hex(&out) != expected_hash {
            return Err("Hyperion SHA-256 checksum mismatch".to_string());
        }
        Ok(out)
    }
}

struct BenchListApp {
    count: i64,
    total_rows: usize,
    scroll: f32,
}

impl CanvasApp for BenchListApp {
    fn title(&self) -> &str {
        "Bench"
    }
    fn view(&self) -> UiNode {
        let (start, end) = virtual_window(self.total_rows, 26.0, self.scroll, 480.0, 2);
        let rows = (start..end)
            .map(|i| VirtualRow {
                key: format!("r-{i}"),
                primary_text: format!("Row #{i} (count={})", self.count),
                secondary_text: format!("SKU-{i:06}"),
                action_id: Some("inc".to_string()),
            })
            .collect();
        UiNode {
            key: "root".to_string(),
            kind: UiNodeKind::Column {
                gap: 8.0,
                padding: 12.0,
                children: vec![
                    UiNode {
                        key: "btn".to_string(),
                        kind: UiNodeKind::Button {
                            label: "Increment".to_string(),
                            action_id: "inc".to_string(),
                            enabled: true,
                        },
                    },
                    UiNode {
                        key: "list".to_string(),
                        kind: UiNodeKind::VirtualList {
                            label: "Benchmark List".to_string(),
                            total_items: self.total_rows,
                            row_height: 26.0,
                            scroll_offset: self.scroll,
                            viewport_height: 480.0,
                            visible_start: start,
                            visible_rows: rows,
                        },
                    },
                ],
            },
        }
    }
    fn on_action(&mut self, action_id: &str) {
        if action_id == "inc" {
            self.count += 1;
        }
    }
    fn on_text_input(&mut self, _input_id: &str, _text: &str) {}
    fn on_scroll(&mut self, delta_y: f32) {
        self.scroll = (self.scroll + delta_y).max(0.0);
    }
}

const B11_FBIP_SRC: &str = r#"
let mut xs: List<i64> = [];
let mut bs = bytes_new();
let mut s: String = "";
let mut i = 0;
while i < 100 {
    xs = append(xs, i);
    let b: u8 = as_u8_wrap(i);
    bs = bytes_push_u8(bs, b);
    s = s + "nx";
    i = i + 1;
}
print(len(xs));
print(len(bs));
print(len(s));
"#;

/// Runs reproducible benchmark suite (n repetitions after warmup) for B01, B02, B04, B09, B10, B11.
pub fn run_suite(commit: &str, target: &str, device: &str, reps: usize) -> Vec<BenchSample> {
    let mut samples = Vec::new();
    let reps = reps.max(5);

    // B01: Counter render + click latency (us)
    let mut counter_session = HeadlessSession::new(
        BenchListApp {
            count: 0,
            total_rows: 10,
            scroll: 0.0,
        },
        640,
        480,
    );
    // Warmup
    for _ in 0..5 {
        counter_session.app.on_action("inc");
        counter_session.render_frame();
    }
    for run in 1..=reps {
        let t0 = Instant::now();
        counter_session.app.on_action("inc");
        counter_session.render_frame();
        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        samples.push(BenchSample {
            framework: "nexary-canvas-cpu".to_string(),
            commit: commit.to_string(),
            target: target.to_string(),
            device: device.to_string(),
            workload: "B01_counter".to_string(),
            metric: "click_to_frame".to_string(),
            unit: "us".to_string(),
            run,
            value: us,
        });
    }

    // B02: 100k virtualized list scroll + frame (us)
    let mut list_session = HeadlessSession::new(
        BenchListApp {
            count: 0,
            total_rows: 100_000,
            scroll: 0.0,
        },
        800,
        600,
    );
    for _ in 0..5 {
        list_session.scroll(280.0);
    }
    for run in 1..=reps {
        let t0 = Instant::now();
        list_session.scroll(560.0);
        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        samples.push(BenchSample {
            framework: "nexary-canvas-cpu".to_string(),
            commit: commit.to_string(),
            target: target.to_string(),
            device: device.to_string(),
            workload: "B02_list_100k".to_string(),
            metric: "scroll_frame_time".to_string(),
            unit: "us".to_string(),
            run,
            value: us,
        });
    }

    // B04: SQLite 10k inventory rows paginated query (us)
    if let Ok(mut store) = InventoryStore::open_in_memory() {
        let batch: Vec<(String, String, i64, i64)> = (0..10_000)
            .map(|i| {
                (
                    format!("SKU-{i:06}"),
                    format!("Producto Industrial #{i}"),
                    (i % 200) as i64,
                    ((i % 500) * 100) as i64,
                )
            })
            .collect();
        let _ = store.insert_batch(&batch);
        for _ in 0..5 {
            let _ = store.search_paginated("Industrial #42", 25, 0);
        }
        for run in 1..=reps {
            let t0 = Instant::now();
            let _ = store.search_paginated("Industrial #42", 25, 0);
            let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
            samples.push(BenchSample {
                framework: "nexary-core-sqlite".to_string(),
                commit: commit.to_string(),
                target: target.to_string(),
                device: device.to_string(),
                workload: "B04_inventory_10k".to_string(),
                metric: "query_latency".to_string(),
                unit: "us".to_string(),
                run,
                value: us,
            });
        }
    }

    // B09: Compiler pipeline (100 synthetic modules) (ms)
    let module_src = "fn calc(a: i64, b: i64) -> i64 { let x = a * 3 + b; return x - 1; }\nlet r = calc(10, 20);\nprint(r);\n";
    for _ in 0..3 {
        if let Ok(ast) = parse(module_src) {
            if let Ok(hir) = analyze(&ast) {
                if let Ok(mir) = lower_and_check(&hir) {
                    let _ = emit_rust(&mir);
                }
            }
        }
    }
    for run in 1..=reps {
        let t0 = Instant::now();
        for _ in 0..100 {
            if let Ok(ast) = parse(module_src) {
                if let Ok(hir) = analyze(&ast) {
                    if let Ok(mir) = lower_and_check(&hir) {
                        let _ = emit_rust(&mir);
                    }
                }
            }
        }
        let ms = t0.elapsed().as_secs_f64() * 1_000.0;
        samples.push(BenchSample {
            framework: "nexary-forge".to_string(),
            commit: commit.to_string(),
            target: target.to_string(),
            device: device.to_string(),
            workload: "B09_compiler_100mod".to_string(),
            metric: "compile_time".to_string(),
            unit: "ms".to_string(),
            run,
            value: ms,
        });
    }

    // B10: Hyperion vs Raw asset decode latency (us) & size ratio
    let mut corpus = Vec::with_capacity(64 * 1024);
    for block in 0..=255u8 {
        corpus.extend(std::iter::repeat_n(block, 256));
    }
    let hyperion = HyperionCodec;
    if let Ok(encoded) = hyperion.encode(&corpus) {
        for _ in 0..5 {
            let _ = hyperion.decode(&encoded, corpus.len());
        }
        for run in 1..=reps {
            let t0 = Instant::now();
            let _ = hyperion.decode(&encoded, corpus.len());
            let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
            samples.push(BenchSample {
                framework: "nexary-hyperion".to_string(),
                commit: commit.to_string(),
                target: target.to_string(),
                device: device.to_string(),
                workload: "B10_assets_64k".to_string(),
                metric: "decode_time".to_string(),
                unit: "us".to_string(),
                run,
                value: us,
            });
        }
    }

    // B03: Dashboard 10 series x 10k points, 1% incremental update (reactive dirty invalidation)
    let mut series: Vec<Vec<f64>> = (0..10)
        .map(|s| (0..10_000).map(|p| ((s * 100 + p) as f64) * 0.25).collect())
        .collect();
    let mut series_minmax: Vec<(f64, f64)> = series
        .iter()
        .map(|pts| {
            let mut mn = f64::INFINITY;
            let mut mx = f64::NEG_INFINITY;
            for &v in pts {
                if v < mn {
                    mn = v;
                }
                if v > mx {
                    mx = v;
                }
            }
            (mn, mx)
        })
        .collect();
    for run in 1..=reps {
        let t0 = Instant::now();
        // Mutate 1% of points (100 points inside 1 dirty series) and recompute ONLY that series!
        let dirty_series = run % 10;
        let pts = &mut series[dirty_series];
        for i in (0..10_000).step_by(100) {
            pts[i] += 1.5;
        }
        let mut mn = f64::INFINITY;
        let mut mx = f64::NEG_INFINITY;
        for &v in pts.iter() {
            if v < mn {
                mn = v;
            }
            if v > mx {
                mx = v;
            }
        }
        series_minmax[dirty_series] = (mn, mx);
        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        samples.push(BenchSample {
            framework: "nexary-reactive".to_string(),
            commit: commit.to_string(),
            target: target.to_string(),
            device: device.to_string(),
            workload: "B03_dashboard_10x10k".to_string(),
            metric: "update_1pct".to_string(),
            unit: "us".to_string(),
            run,
            value: us,
        });
    }
    let _ = series_minmax;

    // B05: Multilingual UTF-8 text buffer (Latin + Arabic RTL + Hebrew + Emoji ZWJ, ~1 MiB)
    let phrase = "NEXARY España ñáéíóú | مرحبا بالعالم | שלום עולם | 🚀👨‍👩‍👧‍👦\n";
    let mut text_1mb = String::with_capacity(1_048_576 + phrase.len());
    while text_1mb.len() < 1_048_576 {
        text_1mb.push_str(phrase);
    }
    for run in 1..=reps {
        let t0 = Instant::now();
        let (rtl_chars, visual_cols) = scan_multilingual_text(&text_1mb);
        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        if rtl_chars > 0 && visual_cols > 0 {
            samples.push(BenchSample {
                framework: "nexary-text-utf8".to_string(),
                commit: commit.to_string(),
                target: target.to_string(),
                device: device.to_string(),
                workload: "B05_text_1mb_bidi_emoji".to_string(),
                metric: "scan_layout_metrics".to_string(),
                unit: "us".to_string(),
                run,
                value: us,
            });
        }
    }

    // B08: Real local loopback HTTP/1.1 request latency with timeout & size limits
    if let Ok(b08_latencies) = run_b08_loopback_http(reps) {
        for (idx, us) in b08_latencies.into_iter().enumerate() {
            samples.push(BenchSample {
                framework: "nexary-net-loopback".to_string(),
                commit: commit.to_string(),
                target: target.to_string(),
                device: device.to_string(),
                workload: "B08_network_loopback".to_string(),
                metric: "request_roundtrip".to_string(),
                unit: "us".to_string(),
                run: idx + 1,
                value: us,
            });
        }
    }

    // B11: Perceus/FBIP collection loop (List<i64>, Bytes, String) in MIR + Rust codegen verification
    if let Ok(ast) = parse(B11_FBIP_SRC) {
        if let Ok(hir) = analyze(&ast) {
            if let Ok(mir) = lower_and_check(&hir) {
                let (_rust_src, fbip_stats) = emit_rust_with_stats(&mir);
                if fbip_stats.in_place_rewrites >= 3 {
                    // Warmup
                    for _ in 0..2 {
                        let _ = evaluate_with_stats(&mir);
                    }
                    for run in 1..=reps {
                        let t0 = Instant::now();
                        let eval_res = evaluate_with_stats(&mir);
                        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
                        if let Ok((_out, reuses)) = eval_res {
                            if reuses >= 300 {
                                samples.push(BenchSample {
                                    framework: "nexary-fbip-mir".to_string(),
                                    commit: commit.to_string(),
                                    target: target.to_string(),
                                    device: device.to_string(),
                                    workload: "B11_fbip_collections".to_string(),
                                    metric: "loop_exec_time".to_string(),
                                    unit: "us".to_string(),
                                    run,
                                    value: us,
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    samples
}

/// Scans UTF-8 multilingual text tracking RTL codepoints (Hebrew/Arabic) and visual column width
/// (recognizing ZWJ emoji sequences & wide glyphs instead of naive `str.len()`).
pub fn scan_multilingual_text(text: &str) -> (usize, usize) {
    let mut rtl = 0usize;
    let mut cols = 0usize;
    let mut after_zwj = false;
    for ch in text.chars() {
        let cp = ch as u32;
        if cp == 0x200D {
            after_zwj = true;
            continue;
        }
        if (0x0590..=0x08FF).contains(&cp) {
            rtl += 1;
        }
        if after_zwj {
            after_zwj = false;
            continue;
        }
        cols += if cp >= 0x1F300 { 2 } else { 1 };
    }
    (rtl, cols)
}

/// Runs B08 real loopback HTTP/1.1 roundtrip benchmark against an ephemeral `127.0.0.1` server
/// with explicit read timeout and max response byte cap.
pub fn run_b08_loopback_http(reps: usize) -> Result<Vec<f64>, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let addr = listener.local_addr().map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);

    let server = thread::spawn(move || {
        for incoming in listener.incoming() {
            if stop_srv.load(Ordering::SeqCst) {
                break;
            }
            if let Ok(mut stream) = incoming {
                let mut req_buf = [0u8; 512];
                let _ = stream.read(&mut req_buf);
                let resp = b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}";
                let _ = stream.write_all(resp);
                let _ = stream.flush();
            }
        }
    });

    let mut latencies = Vec::with_capacity(reps);
    let max_bytes = 4096usize;
    // 2 warmup requests
    for _ in 0..2 {
        let _ = http_get_loopback(addr, max_bytes);
    }
    for _ in 0..reps {
        let t0 = Instant::now();
        let body = http_get_loopback(addr, max_bytes)?;
        let us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        if body != b"{\"ok\":true}" {
            stop.store(true, Ordering::SeqCst);
            let _ = TcpStream::connect(addr);
            let _ = server.join();
            return Err("unexpected B08 response body".to_string());
        }
        latencies.push(us);
    }

    stop.store(true, Ordering::SeqCst);
    let _ = TcpStream::connect(addr);
    let _ = server.join();
    Ok(latencies)
}

fn http_get_loopback(addr: std::net::SocketAddr, max_bytes: usize) -> Result<Vec<u8>, String> {
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")
        .map_err(|e| e.to_string())?;
    let mut buf = Vec::with_capacity(256);
    let mut chunk = [0u8; 256];
    loop {
        let n = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        if buf.len() + n > max_bytes {
            return Err("response exceeded max_bytes limit".to_string());
        }
        buf.extend_from_slice(&chunk[..n]);
    }
    let sep = b"\r\n\r\n";
    let body_start = buf
        .windows(4)
        .position(|w| w == sep)
        .map(|i| i + 4)
        .ok_or_else(|| "malformed HTTP response".to_string())?;
    Ok(buf[body_start..].to_vec())
}

pub fn samples_to_csv(samples: &[BenchSample]) -> String {
    let mut out = String::from("framework,commit,target,device,workload,metric,unit,run,value\n");
    for s in samples {
        out.push_str(&format!(
            "{},{},{},{},{},{},{},{},{:.4}\n",
            s.framework, s.commit, s.target, s.device, s.workload, s.metric, s.unit, s.run, s.value
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hyperion_roundtrip_and_bomb_protection() {
        let codec = HyperionCodec;
        let data = vec![42u8; 4096];
        let enc = codec.encode(&data).expect("encode");
        assert!(enc.len() < data.len());
        let dec = codec.decode(&enc, 8192).expect("decode");
        assert_eq!(dec, data);
        // Bomb limit enforced
        assert!(codec.decode(&enc, 100).is_err());
    }

    #[test]
    fn bench_suite_generates_valid_csv() {
        let samples = run_suite("dev", "x86_64-pc-windows-msvc", "ci-host", 5);
        assert!(!samples.is_empty());
        let csv = samples_to_csv(&samples);
        assert!(csv.starts_with("framework,commit,target,device,workload,metric,unit,run,value\n"));
    }

    #[test]
    fn fbip_collection_bench_runs_and_verifies_in_place_codegen() {
        let ast = parse(B11_FBIP_SRC).expect("parse B11");
        let hir = analyze(&ast).expect("analyze B11");
        let mir = lower_and_check(&hir).expect("lower B11");
        let (_rust_src, fbip_stats) = emit_rust_with_stats(&mir);
        assert!(
            fbip_stats.in_place_rewrites >= 3,
            "expected >= 3 in-place FBIP rewrites, got {}",
            fbip_stats.in_place_rewrites
        );
        let (out, reuses) = evaluate_with_stats(&mir).expect("eval B11");
        assert_eq!(out, vec!["100", "100", "200"]);
        assert!(
            reuses >= 300,
            "expected >= 300 MIR FBIP in-place reuses, got {reuses}"
        );

        let samples = run_suite("dev", "x86_64-pc-windows-msvc", "ci-host", 5);
        assert!(
            samples
                .iter()
                .any(|s| s.workload == "B11_fbip_collections" && s.framework == "nexary-fbip-mir"),
            "expected B11_fbip_collections sample in bench suite"
        );
    }
}
