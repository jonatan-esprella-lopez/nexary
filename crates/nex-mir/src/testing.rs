use crate::{
    ClockProvider, MemoryKvStore, MirProgram, NoHostIo, OfflineNetClient, Runtime, SystemClock,
    Value,
};
use nex_sema::{HirProperty, HirPropertyParam, TypeId};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Result of executing a single `.nex` `property "..." (...) { ... }` block with automatic shrinking.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PropertyTestResult {
    pub name: String,
    pub passed: bool,
    pub cases_tested: usize,
    pub seed: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub initial_counterexample: Option<Vec<(String, String)>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shrunk_counterexample: Option<Vec<(String, String)>>,
    pub shrink_steps: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub duration_us: f64,
}

#[derive(Debug, Clone, Copy)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
}

/// Inclusive integer domain `[lo, hi]` for a property parameter.
#[derive(Debug, Clone, Copy)]
enum ParamDomain {
    Int { lo: i128, hi: i128, ty: TypeId },
    Bool,
}

impl ParamDomain {
    fn from_param(param: &HirPropertyParam) -> Self {
        if param.ty == TypeId::Bool {
            return Self::Bool;
        }
        let (type_lo, type_hi): (i128, i128) = match param.ty {
            TypeId::I8 => (i128::from(i8::MIN), i128::from(i8::MAX)),
            TypeId::I16 => (i128::from(i16::MIN), i128::from(i16::MAX)),
            TypeId::I32 => (i128::from(i32::MIN), i128::from(i32::MAX)),
            TypeId::I64 => (-10_000, 10_000),
            TypeId::U8 => (0, i128::from(u8::MAX)),
            TypeId::U16 => (0, i128::from(u16::MAX)),
            TypeId::U32 => (0, 65_535),
            TypeId::U64 => (0, 65_535),
            _ => (0, 1_000),
        };
        let (lo, hi) = if let Some((r_lo, r_hi, inclusive)) = param.range {
            let hi_eff = if inclusive {
                i128::from(r_hi)
            } else {
                i128::from(r_hi) - 1
            };
            (i128::from(r_lo), hi_eff.max(i128::from(r_lo)))
        } else {
            (type_lo, type_hi)
        };
        Self::Int {
            lo,
            hi,
            ty: param.ty,
        }
    }

    fn canonical_origin(self) -> i128 {
        match self {
            Self::Bool => 0,
            Self::Int { lo, hi, .. } => {
                if lo <= 0 && 0 <= hi {
                    0
                } else if lo > 0 {
                    lo
                } else {
                    hi
                }
            }
        }
    }

    fn sample_case(self, case_idx: usize, rng: &mut SplitMix64) -> i128 {
        match self {
            Self::Bool => match case_idx {
                0 => 0,
                1 => 1,
                _ => i128::from(rng.next_u64() & 1),
            },
            Self::Int { lo, hi, .. } => {
                let origin = self.canonical_origin();
                match case_idx {
                    0 => origin,
                    1 => lo,
                    2 => hi,
                    3 if lo <= 1 && 1 <= hi => 1,
                    4 if lo <= -1 && -1 <= hi => -1,
                    _ => {
                        let span = (hi - lo) as u128;
                        if span == 0 {
                            lo
                        } else if span == u128::MAX {
                            lo + i128::from(rng.next_u64())
                        } else {
                            let width = span + 1;
                            let r = u128::from(rng.next_u64()) % width;
                            lo + (r as i128)
                        }
                    }
                }
            }
        }
    }

    fn to_value(self, raw: i128) -> Value {
        match self {
            Self::Bool => Value::Bool(raw != 0),
            Self::Int { ty, .. } => match ty {
                TypeId::I8 => Value::I8(raw as i8),
                TypeId::I16 => Value::I16(raw as i16),
                TypeId::I32 => Value::I32(raw as i32),
                TypeId::I64 => Value::I64(raw as i64),
                TypeId::U8 => Value::U8(raw as u8),
                TypeId::U16 => Value::U16(raw as u16),
                TypeId::U32 => Value::U32(raw as u32),
                TypeId::U64 => Value::U64(raw as u64),
                _ => Value::I64(raw as i64),
            },
        }
    }
}

fn eval_property_case(
    mir: &MirProgram,
    prop: &HirProperty,
    domains: &[ParamDomain],
    raws: &[i128],
) -> Result<(), String> {
    let mut store = MemoryKvStore::default();
    let net = OfflineNetClient;
    let clock: &dyn ClockProvider = &SystemClock;
    let mut inputs = HashMap::new();
    let mut rt = Runtime {
        hir: &mir.hir,
        output: Vec::new(),
        steps: 0,
        max_steps: 50_000,
        store: &mut store,
        net: &net,
        io: &NoHostIo,
        clock,
        inputs: &mut inputs,
        channels: Vec::new(),
        cancel_tokens: Vec::new(),
        pending_return: None,
        fbip_in_place_reuses: 0,
    };
    let mut env = HashMap::with_capacity(prop.params.len());
    for ((param, domain), &raw) in prop.params.iter().zip(domains.iter()).zip(raws.iter()) {
        env.insert(param.symbol, domain.to_value(raw));
    }
    rt.exec_stmts(&prop.body, &mut env)
        .map(|_| ())
        .map_err(|d| d.to_string())
}

fn format_assignment(
    prop: &HirProperty,
    domains: &[ParamDomain],
    raws: &[i128],
) -> Vec<(String, String)> {
    prop.params
        .iter()
        .zip(domains.iter())
        .zip(raws.iter())
        .map(|((param, domain), &raw)| (param.name.clone(), domain.to_value(raw).format_output()))
        .collect()
}

/// Shrinks a failing assignment toward canonical origin using coordinate-wise binary search
/// followed by unit steps, guaranteeing a deterministic minimal counterexample.
#[inline(never)]
fn shrink_counterexample(
    mir: &MirProgram,
    prop: &HirProperty,
    domains: &[ParamDomain],
    failing: &mut [i128],
    last_error: &mut String,
) -> usize {
    const MAX_SHRINK_STEPS: usize = 256;
    let mut steps = 0usize;

    loop {
        let mut improved = false;
        for idx in 0..failing.len() {
            if steps >= MAX_SHRINK_STEPS {
                return steps;
            }
            let domain = domains[idx];
            let origin = domain.canonical_origin();
            let cur = failing[idx];
            if cur == origin {
                continue;
            }

            // 1. Try jumping straight to canonical origin (e.g., 0 or false).
            let mut candidates = Vec::with_capacity(12);
            candidates.push(origin);

            // 2. Binary-search halving candidates moving progressively from origin toward cur.
            if matches!(domain, ParamDomain::Int { .. }) {
                let mut diff = cur - origin;
                while diff.abs() > 1 {
                    let half = diff / 2;
                    let cand = origin + half;
                    if cand != cur && cand != origin && !candidates.contains(&cand) {
                        candidates.push(cand);
                    }
                    // Also try midpoint closer to cur: cur - (cur - origin) / 2
                    let near_cur = cur - half;
                    if near_cur != cur && near_cur != origin && !candidates.contains(&near_cur) {
                        candidates.push(near_cur);
                    }
                    diff = half;
                }
                // 3. Final unit step toward origin.
                let step = if cur > origin { cur - 1 } else { cur + 1 };
                if step != cur && !candidates.contains(&step) {
                    candidates.push(step);
                }
            }

            // Sort candidates by distance from origin so we always accept the smallest failing value first.
            candidates.sort_by_key(|&c| (c - origin).abs());
            candidates.dedup();

            for cand in candidates {
                if steps >= MAX_SHRINK_STEPS {
                    return steps;
                }
                let saved = failing[idx];
                failing[idx] = cand;
                if let Err(err) = eval_property_case(mir, prop, domains, failing) {
                    *last_error = err;
                    steps += 1;
                    improved = true;
                    break;
                } else {
                    failing[idx] = saved;
                }
            }
        }
        if !improved {
            break;
        }
    }
    steps
}

/// Executes every `.nex` `property "..." (...) { ... }` block with deterministic boundary +
/// pseudo-random input generation and automatic counterexample shrinking.
#[inline(never)]
pub fn run_property_tests(
    mir: &MirProgram,
    cases_per_prop: usize,
    seed: u64,
) -> Vec<PropertyTestResult> {
    let total_cases = cases_per_prop.max(1);
    let mut results = Vec::with_capacity(mir.hir.properties.len());

    for (prop_idx, prop) in mir.hir.properties.iter().enumerate() {
        let t0 = std::time::Instant::now();
        let prop_seed = seed ^ ((prop_idx as u64).wrapping_mul(0x517C_C1B7_2722_0A95));
        let mut rng = SplitMix64::new(prop_seed);
        let domains: Vec<ParamDomain> = prop.params.iter().map(ParamDomain::from_param).collect();

        let mut failed: Option<(usize, Vec<i128>, String)> = None;
        for case_idx in 0..total_cases {
            let raws: Vec<i128> = domains
                .iter()
                .map(|d| d.sample_case(case_idx, &mut rng))
                .collect();
            if let Err(err) = eval_property_case(mir, prop, &domains, &raws) {
                failed = Some((case_idx + 1, raws, err));
                break;
            }
        }

        let duration_us = t0.elapsed().as_secs_f64() * 1_000_000.0;
        if let Some((cases_tested, initial_raws, mut err)) = failed {
            let initial = format_assignment(prop, &domains, &initial_raws);
            let mut shrunk_raws = initial_raws;
            let shrink_steps =
                shrink_counterexample(mir, prop, &domains, &mut shrunk_raws, &mut err);
            let shrunk = format_assignment(prop, &domains, &shrunk_raws);
            results.push(PropertyTestResult {
                name: prop.name.clone(),
                passed: false,
                cases_tested,
                seed: prop_seed,
                initial_counterexample: Some(initial),
                shrunk_counterexample: Some(shrunk),
                shrink_steps,
                error: Some(err),
                duration_us,
            });
        } else {
            results.push(PropertyTestResult {
                name: prop.name.clone(),
                passed: true,
                cases_tested: total_cases,
                seed: prop_seed,
                initial_counterexample: None,
                shrunk_counterexample: None,
                shrink_steps: 0,
                error: None,
                duration_us,
            });
        }
    }

    results
}
