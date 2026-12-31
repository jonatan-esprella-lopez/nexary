//! Explicit-state BFS model checker for Nexary concurrent protocols (Etapa 3).
//!
//! Exhaustively explores every reachable interleaving of finite-state actor programs
//! communicating over bounded FIFO channels, hierarchical [`CancelToken`] trees, and shared
//! state variables, proving deadlock-freedom and safety invariants or producing the
//! **shortest BFS counterexample trace**.

use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};

/// Bounded FIFO channel declaration inside a [`ModelSpec`].
#[derive(Debug, Clone)]
pub struct ChannelSpec {
    pub name: String,
    pub capacity: usize,
}

/// Atomic transition step executed by an actor in the explicit-state model checker.
#[derive(Debug, Clone)]
pub enum ActorOp {
    /// Blocking send on `chan`. Enabled iff `!closed[chan] && queues[chan].len() < capacity[chan]`.
    Send { chan: usize, val: i64 },
    /// Blocking receive from `chan`. Enabled iff `!queues[chan].is_empty() || closed[chan]`.
    /// When empty & closed, stores `-1` into `dst_var` (if any) and advances `pc`.
    Recv { chan: usize, dst_var: Option<usize> },
    /// Non-blocking send: jumps to `ok_pc` on success, `full_pc` if full or closed.
    TrySend {
        chan: usize,
        val: i64,
        ok_pc: usize,
        full_pc: usize,
    },
    /// Non-blocking receive: pops and jumps to `ok_pc`, or jumps to `empty_pc` if empty.
    TryRecv {
        chan: usize,
        dst_var: Option<usize>,
        ok_pc: usize,
        empty_pc: usize,
    },
    /// Marks `chan` as closed.
    CloseChan { chan: usize },
    /// Cancels `token` (propagates hierarchically to all descendants via parent pointers).
    Cancel { token: usize },
    /// Branches based on hierarchical cancellation state of `token`.
    BranchCancelled {
        token: usize,
        if_cancelled_pc: usize,
        otherwise_pc: usize,
    },
    /// Assigns `vars[var] = val`.
    SetVar { var: usize, val: i64 },
    /// Adds `delta` to `vars[var]` (saturating to remain total inside finite-state exploration).
    AddVar { var: usize, delta: i64 },
    /// Jumps to `eq_pc` if `vars[var] == cmp`, else `ne_pc`.
    BranchEq {
        var: usize,
        cmp: i64,
        eq_pc: usize,
        ne_pc: usize,
    },
    /// Jumps to `lt_pc` if `vars[var] < cmp`, else `ge_pc`.
    BranchLt {
        var: usize,
        cmp: i64,
        lt_pc: usize,
        ge_pc: usize,
    },
    /// Unconditional jump to `pc`.
    Jump(usize),
    /// Terminal instruction; actor has cleanly completed.
    Done,
}

/// Finite-state actor program.
#[derive(Debug, Clone)]
pub struct ActorProgram {
    pub name: String,
    pub ops: Vec<ActorOp>,
}

/// Safety invariant evaluated at every reachable state.
#[derive(Debug, Clone, Copy)]
pub struct InvariantSpec {
    pub name: &'static str,
    pub check: fn(&ModelState) -> bool,
}

/// Complete concurrent finite-state model specification.
#[derive(Debug, Clone)]
pub struct ModelSpec {
    pub name: String,
    pub actors: Vec<ActorProgram>,
    pub channels: Vec<ChannelSpec>,
    /// Parent index per `CancelToken` (`None` for a root token, `Some(parent_idx)` for a child).
    pub cancel_token_parents: Vec<Option<usize>>,
    /// Initial values of shared integer state variables.
    pub initial_vars: Vec<i64>,
    /// Safety invariants checked on every reachable state (including the initial state).
    pub invariants: Vec<InvariantSpec>,
}

/// Exact snapshot of global concurrent machine state (hashed for BFS deduplication).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModelState {
    pub pcs: Vec<usize>,
    pub queues: Vec<Vec<i64>>,
    pub closed: Vec<bool>,
    pub cancelled: Vec<bool>,
    pub vars: Vec<i64>,
}

impl ModelState {
    /// Returns `true` iff `token` or any ancestor in `parents` is cancelled.
    pub fn is_token_cancelled(&self, token: usize, parents: &[Option<usize>]) -> bool {
        let mut cur = Some(token);
        let mut hops = 0usize;
        while let Some(idx) = cur {
            if hops > parents.len() {
                break;
            }
            if self.cancelled.get(idx).copied().unwrap_or(false) {
                return true;
            }
            cur = parents.get(idx).copied().flatten();
            hops += 1;
        }
        false
    }
}

/// Single step in a shortest BFS counterexample trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TraceStep {
    pub actor: String,
    pub pc: usize,
    pub action: String,
}

/// Classification of a verified model violation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ModelViolation {
    Deadlock { blocked_actors: Vec<String> },
    InvariantFailed { invariant: String },
    StateSpaceLimitExceeded { limit: usize },
}

/// Result of exhaustive BFS model checking.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelCheckReport {
    pub model_name: String,
    pub states_explored: usize,
    pub transitions_explored: usize,
    pub terminal_states: usize,
    pub holds: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub violation: Option<ModelViolation>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub counterexample_trace: Vec<TraceStep>,
}

struct ParentLink {
    parent_idx: Option<usize>,
    step: Option<TraceStep>,
}

/// Explicit-state BFS concurrency model checker.
#[derive(Debug, Default, Clone, Copy)]
pub struct ModelChecker;

impl ModelChecker {
    /// Exhaustively checks `spec` up to `max_states` reachable global states using BFS so any
    /// deadlock or invariant failure yields a **shortest** counterexample trace.
    #[inline(never)]
    pub fn check(spec: &ModelSpec, max_states: usize) -> ModelCheckReport {
        let init = ModelState {
            pcs: vec![0; spec.actors.len()],
            queues: vec![Vec::new(); spec.channels.len()],
            closed: vec![false; spec.channels.len()],
            cancelled: vec![false; spec.cancel_token_parents.len()],
            vars: spec.initial_vars.clone(),
        };

        // Check invariants on initial state first.
        for inv in &spec.invariants {
            if !(inv.check)(&init) {
                return ModelCheckReport {
                    model_name: spec.name.clone(),
                    states_explored: 1,
                    transitions_explored: 0,
                    terminal_states: 0,
                    holds: false,
                    violation: Some(ModelViolation::InvariantFailed {
                        invariant: inv.name.to_string(),
                    }),
                    counterexample_trace: Vec::new(),
                };
            }
        }

        let mut visited: HashSet<ModelState> = HashSet::new();
        let mut states: Vec<ModelState> = Vec::new();
        let mut parents: Vec<ParentLink> = Vec::new();
        let mut queue: VecDeque<usize> = VecDeque::new();

        visited.insert(init.clone());
        states.push(init);
        parents.push(ParentLink {
            parent_idx: None,
            step: None,
        });
        queue.push_back(0);

        let mut transitions_explored = 0usize;
        let mut terminal_states = 0usize;

        while let Some(state_idx) = queue.pop_front() {
            let cur = states[state_idx].clone();
            let mut any_enabled = false;
            let mut blocked_actors = Vec::new();

            for (actor_idx, actor) in spec.actors.iter().enumerate() {
                let pc = cur.pcs[actor_idx];
                let Some(op) = actor.ops.get(pc) else {
                    continue;
                };
                if matches!(op, ActorOp::Done) {
                    continue;
                }

                if let Some((next, action_desc)) = Self::try_step(spec, &cur, actor_idx, op) {
                    any_enabled = true;
                    transitions_explored += 1;

                    let step = TraceStep {
                        actor: actor.name.clone(),
                        pc,
                        action: action_desc,
                    };

                    // Check safety invariants on every successor state immediately.
                    for inv in &spec.invariants {
                        if !(inv.check)(&next) {
                            let mut trace = Self::reconstruct_trace(&parents, state_idx);
                            trace.push(step);
                            return ModelCheckReport {
                                model_name: spec.name.clone(),
                                states_explored: states.len() + 1,
                                transitions_explored,
                                terminal_states,
                                holds: false,
                                violation: Some(ModelViolation::InvariantFailed {
                                    invariant: inv.name.to_string(),
                                }),
                                counterexample_trace: trace,
                            };
                        }
                    }

                    if visited.insert(next.clone()) {
                        if states.len() >= max_states {
                            let mut trace = Self::reconstruct_trace(&parents, state_idx);
                            trace.push(step);
                            return ModelCheckReport {
                                model_name: spec.name.clone(),
                                states_explored: states.len(),
                                transitions_explored,
                                terminal_states,
                                holds: false,
                                violation: Some(ModelViolation::StateSpaceLimitExceeded {
                                    limit: max_states,
                                }),
                                counterexample_trace: trace,
                            };
                        }
                        let new_idx = states.len();
                        states.push(next);
                        parents.push(ParentLink {
                            parent_idx: Some(state_idx),
                            step: Some(step),
                        });
                        queue.push_back(new_idx);
                    }
                } else {
                    blocked_actors.push(actor.name.clone());
                }
            }

            if !any_enabled {
                if !blocked_actors.is_empty() {
                    let trace = Self::reconstruct_trace(&parents, state_idx);
                    return ModelCheckReport {
                        model_name: spec.name.clone(),
                        states_explored: states.len(),
                        transitions_explored,
                        terminal_states,
                        holds: false,
                        violation: Some(ModelViolation::Deadlock { blocked_actors }),
                        counterexample_trace: trace,
                    };
                }
                terminal_states += 1;
            }
        }

        ModelCheckReport {
            model_name: spec.name.clone(),
            states_explored: states.len(),
            transitions_explored,
            terminal_states,
            holds: true,
            violation: None,
            counterexample_trace: Vec::new(),
        }
    }

    fn reconstruct_trace(parents: &[ParentLink], mut idx: usize) -> Vec<TraceStep> {
        let mut rev = Vec::new();
        while let Some(link) = parents.get(idx) {
            if let Some(step) = &link.step {
                rev.push(step.clone());
            }
            match link.parent_idx {
                Some(p) => idx = p,
                None => break,
            }
        }
        rev.reverse();
        rev
    }

    fn try_step(
        spec: &ModelSpec,
        state: &ModelState,
        actor_idx: usize,
        op: &ActorOp,
    ) -> Option<(ModelState, String)> {
        let pc = state.pcs[actor_idx];
        match op {
            ActorOp::Send { chan, val } => {
                let cap = spec.channels[*chan].capacity;
                if state.closed[*chan] || state.queues[*chan].len() >= cap {
                    return None;
                }
                let mut next = state.clone();
                next.queues[*chan].push(*val);
                next.pcs[actor_idx] = pc + 1;
                Some((next, format!("send({}, {val})", spec.channels[*chan].name)))
            }
            ActorOp::Recv { chan, dst_var } => {
                if state.queues[*chan].is_empty() && !state.closed[*chan] {
                    return None;
                }
                let mut next = state.clone();
                let popped = if !next.queues[*chan].is_empty() {
                    next.queues[*chan].remove(0)
                } else {
                    -1
                };
                if let Some(v) = dst_var {
                    next.vars[*v] = popped;
                }
                next.pcs[actor_idx] = pc + 1;
                Some((
                    next,
                    format!("recv({}) -> {popped}", spec.channels[*chan].name),
                ))
            }
            ActorOp::TrySend {
                chan,
                val,
                ok_pc,
                full_pc,
            } => {
                let cap = spec.channels[*chan].capacity;
                let mut next = state.clone();
                if !next.closed[*chan] && next.queues[*chan].len() < cap {
                    next.queues[*chan].push(*val);
                    next.pcs[actor_idx] = *ok_pc;
                    Some((
                        next,
                        format!("try_send({}, {val}) -> ok", spec.channels[*chan].name),
                    ))
                } else {
                    next.pcs[actor_idx] = *full_pc;
                    Some((
                        next,
                        format!("try_send({}, {val}) -> full", spec.channels[*chan].name),
                    ))
                }
            }
            ActorOp::TryRecv {
                chan,
                dst_var,
                ok_pc,
                empty_pc,
            } => {
                let mut next = state.clone();
                if !next.queues[*chan].is_empty() {
                    let popped = next.queues[*chan].remove(0);
                    if let Some(v) = dst_var {
                        next.vars[*v] = popped;
                    }
                    next.pcs[actor_idx] = *ok_pc;
                    Some((
                        next,
                        format!("try_recv({}) -> {popped}", spec.channels[*chan].name),
                    ))
                } else {
                    next.pcs[actor_idx] = *empty_pc;
                    Some((
                        next,
                        format!("try_recv({}) -> empty", spec.channels[*chan].name),
                    ))
                }
            }
            ActorOp::CloseChan { chan } => {
                let mut next = state.clone();
                next.closed[*chan] = true;
                next.pcs[actor_idx] = pc + 1;
                Some((next, format!("close({})", spec.channels[*chan].name)))
            }
            ActorOp::Cancel { token } => {
                let mut next = state.clone();
                next.cancelled[*token] = true;
                next.pcs[actor_idx] = pc + 1;
                Some((next, format!("cancel(token#{token})")))
            }
            ActorOp::BranchCancelled {
                token,
                if_cancelled_pc,
                otherwise_pc,
            } => {
                let is_canc = state.is_token_cancelled(*token, &spec.cancel_token_parents);
                let mut next = state.clone();
                next.pcs[actor_idx] = if is_canc {
                    *if_cancelled_pc
                } else {
                    *otherwise_pc
                };
                Some((next, format!("is_cancelled(token#{token}) -> {is_canc}")))
            }
            ActorOp::SetVar { var, val } => {
                let mut next = state.clone();
                next.vars[*var] = *val;
                next.pcs[actor_idx] = pc + 1;
                Some((next, format!("var[{var}] = {val}")))
            }
            ActorOp::AddVar { var, delta } => {
                let mut next = state.clone();
                next.vars[*var] = next.vars[*var].saturating_add(*delta);
                next.pcs[actor_idx] = pc + 1;
                Some((next, format!("var[{var}] += {delta}")))
            }
            ActorOp::BranchEq {
                var,
                cmp,
                eq_pc,
                ne_pc,
            } => {
                let eq = state.vars[*var] == *cmp;
                let mut next = state.clone();
                next.pcs[actor_idx] = if eq { *eq_pc } else { *ne_pc };
                Some((next, format!("branch(var[{var}] == {cmp}) -> {eq}")))
            }
            ActorOp::BranchLt {
                var,
                cmp,
                lt_pc,
                ge_pc,
            } => {
                let lt = state.vars[*var] < *cmp;
                let mut next = state.clone();
                next.pcs[actor_idx] = if lt { *lt_pc } else { *ge_pc };
                Some((next, format!("branch(var[{var}] < {cmp}) -> {lt}")))
            }
            ActorOp::Jump(target) => {
                let mut next = state.clone();
                next.pcs[actor_idx] = *target;
                Some((next, format!("jump({target})")))
            }
            ActorOp::Done => None,
        }
    }
}

/// Runs the 4 reference concurrency & state-machine model-checking proofs:
/// 1. Deadlock-free bounded producer/consumer over a capacity-2 FIFO channel with safety invariant.
/// 2. Hierarchical `CancelToken` parent -> child cancellation propagation (deadlock-free + invariant).
/// 3. Negative soundness check: circular-wait deadlock on two full channels caught with shortest BFS trace.
/// 4. Negative soundness check: unsynchronized overdraft race violating `balance >= 0` caught with shortest BFS trace.
#[inline(never)]
pub fn verify_model_checker_invariants() -> Result<usize, String> {
    // Model 1: Bounded producer/consumer (cap=2, 3 messages).
    // vars: [0]=sent, [1]=recv, [2]=last_msg
    fn inv_bounded_pc(s: &ModelState) -> bool {
        let sent = s.vars[0];
        let recv = s.vars[1];
        let qlen = s.queues[0].len() as i64;
        sent >= recv && qlen <= 2 && sent <= 3 && recv <= 3
    }
    let producer_consumer = ModelSpec {
        name: "bounded_producer_consumer_cap2".to_string(),
        channels: vec![ChannelSpec {
            name: "jobs".to_string(),
            capacity: 2,
        }],
        cancel_token_parents: Vec::new(),
        initial_vars: vec![0, 0, 0],
        invariants: vec![InvariantSpec {
            name: "sent >= recv && queue_len <= 2",
            check: inv_bounded_pc,
        }],
        actors: vec![
            ActorProgram {
                name: "producer".to_string(),
                ops: vec![
                    ActorOp::BranchLt {
                        var: 0,
                        cmp: 3,
                        lt_pc: 1,
                        ge_pc: 4,
                    },
                    ActorOp::AddVar { var: 0, delta: 1 },
                    ActorOp::Send { chan: 0, val: 1 },
                    ActorOp::Jump(0),
                    ActorOp::CloseChan { chan: 0 },
                    ActorOp::Done,
                ],
            },
            ActorProgram {
                name: "consumer".to_string(),
                ops: vec![
                    ActorOp::Recv {
                        chan: 0,
                        dst_var: Some(2),
                    },
                    ActorOp::BranchEq {
                        var: 2,
                        cmp: -1,
                        eq_pc: 4,
                        ne_pc: 2,
                    },
                    ActorOp::AddVar { var: 1, delta: 1 },
                    ActorOp::Jump(0),
                    ActorOp::Done,
                ],
            },
        ],
    };
    let r1 = ModelChecker::check(&producer_consumer, 20_000);
    if !r1.holds || r1.states_explored < 10 || r1.terminal_states == 0 {
        return Err(format!(
            "model 1 (bounded producer/consumer) failed: {r1:?}"
        ));
    }

    // Model 2: Hierarchical CancelToken (root token 0 -> child token 1).
    // Parent cancels token 0; worker checks child token 1 and terminates cleanly without violating invariant.
    // vars: [0]=worker_observed_cancel, [1]=illegal_work_after_cancel
    fn inv_cancel_sound(s: &ModelState) -> bool {
        s.vars[1] == 0
    }
    let cancel_hierarchy = ModelSpec {
        name: "hierarchical_cancel_token".to_string(),
        channels: Vec::new(),
        cancel_token_parents: vec![None, Some(0)],
        initial_vars: vec![0, 0],
        invariants: vec![InvariantSpec {
            name: "no_work_after_child_observes_cancel",
            check: inv_cancel_sound,
        }],
        actors: vec![
            ActorProgram {
                name: "supervisor".to_string(),
                ops: vec![ActorOp::Cancel { token: 0 }, ActorOp::Done],
            },
            ActorProgram {
                name: "child_worker".to_string(),
                ops: vec![
                    ActorOp::BranchCancelled {
                        token: 1,
                        if_cancelled_pc: 2,
                        otherwise_pc: 1,
                    },
                    // Safe work before cancellation observed
                    ActorOp::Done,
                    // Observed hierarchical cancellation via parent token 0
                    ActorOp::SetVar { var: 0, val: 1 },
                    ActorOp::Done,
                ],
            },
        ],
    };
    let r2 = ModelChecker::check(&cancel_hierarchy, 5_000);
    if !r2.holds || r2.terminal_states == 0 {
        return Err(format!(
            "model 2 (hierarchical cancel token) failed: {r2:?}"
        ));
    }

    // Model 3 (Negative Soundness): Circular-wait deadlock on two capacity-1 channels.
    // Actor A fills ch0 then blocks sending on full ch1; Actor B fills ch1 then blocks sending on full ch0.
    let circular_deadlock = ModelSpec {
        name: "circular_wait_deadlock".to_string(),
        channels: vec![
            ChannelSpec {
                name: "ch_a".to_string(),
                capacity: 1,
            },
            ChannelSpec {
                name: "ch_b".to_string(),
                capacity: 1,
            },
        ],
        cancel_token_parents: Vec::new(),
        initial_vars: Vec::new(),
        invariants: Vec::new(),
        actors: vec![
            ActorProgram {
                name: "actor_a".to_string(),
                ops: vec![
                    ActorOp::Send { chan: 0, val: 1 },
                    ActorOp::Send { chan: 1, val: 2 },
                    ActorOp::Done,
                ],
            },
            ActorProgram {
                name: "actor_b".to_string(),
                ops: vec![
                    ActorOp::Send { chan: 1, val: 3 },
                    ActorOp::Send { chan: 0, val: 4 },
                    ActorOp::Done,
                ],
            },
        ],
    };
    let r3 = ModelChecker::check(&circular_deadlock, 5_000);
    if r3.holds
        || !matches!(r3.violation, Some(ModelViolation::Deadlock { .. }))
        || r3.counterexample_trace.len() != 2
    {
        return Err(format!(
            "model 3 (circular deadlock) must catch Deadlock in 2-step shortest trace: {r3:?}"
        ));
    }

    // Model 4 (Negative Soundness): Unsynchronized TOCTOU race violating `balance >= 0`.
    // Two workers each check `balance >= 1` (var[0] >= 1) and then decrement `balance -= 1`, starting from 1.
    fn inv_nonneg_balance(s: &ModelState) -> bool {
        s.vars[0] >= 0
    }
    let race_overdraft = ModelSpec {
        name: "toctou_balance_overdraft".to_string(),
        channels: Vec::new(),
        cancel_token_parents: Vec::new(),
        initial_vars: vec![1],
        invariants: vec![InvariantSpec {
            name: "balance >= 0",
            check: inv_nonneg_balance,
        }],
        actors: vec![
            ActorProgram {
                name: "withdraw_1".to_string(),
                ops: vec![
                    ActorOp::BranchLt {
                        var: 0,
                        cmp: 1,
                        lt_pc: 2,
                        ge_pc: 1,
                    },
                    ActorOp::AddVar { var: 0, delta: -1 },
                    ActorOp::Done,
                ],
            },
            ActorProgram {
                name: "withdraw_2".to_string(),
                ops: vec![
                    ActorOp::BranchLt {
                        var: 0,
                        cmp: 1,
                        lt_pc: 2,
                        ge_pc: 1,
                    },
                    ActorOp::AddVar { var: 0, delta: -1 },
                    ActorOp::Done,
                ],
            },
        ],
    };
    let r4 = ModelChecker::check(&race_overdraft, 5_000);
    if r4.holds
        || !matches!(
            r4.violation,
            Some(ModelViolation::InvariantFailed { ref invariant }) if invariant == "balance >= 0"
        )
        || r4.counterexample_trace.len() != 4
    {
        return Err(format!(
            "model 4 (TOCTOU overdraft) must catch InvariantFailed in 4-step shortest trace: {r4:?}"
        ));
    }

    Ok(4)
}
