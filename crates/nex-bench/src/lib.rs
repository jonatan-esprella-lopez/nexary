#![forbid(unsafe_code)]

//! `nex-bench`: Benchmark Lab reproducible (`benchmarks/protocolo.md`, NX-012)
//! + Hyperion Codec opt-in con límites anti-bomba y checksum SHA-256 (ADR-008, E09, B10).

use nex_codegen_rust::emit_rust;
use nex_core::storage::InventoryStore;
use nex_mir::lower_and_check;
use nex_sema::analyze;
use nex_shield::sha256_hex;
use nex_syntax::parse;
use nex_ui::{CanvasApp, HeadlessSession};
use nex_ui_ir::{virtual_window, UiNode, UiNodeKind, VirtualRow};
use serde::{Deserialize, Serialize};
use std::time::Instant;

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

/// Runs reproducible benchmark suite (n repetitions after warmup) for B01, B02, B04, B09, B10.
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

    samples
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
}
