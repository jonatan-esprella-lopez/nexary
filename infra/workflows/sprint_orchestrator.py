"""Reusable 4-wave DAG Sprint Orchestrator for NEXARY (`run_workflow`).

Reads sprint configuration from `args`:
  - `sprint_number` (int): sprint identifier (e.g. 30).
  - `repo_root` (str, optional): repository root (defaults to WORKSPACES[0]).
  - `tasks` (list[dict]): Wave 1 worker specs, each containing:
      - `id` (str)
      - `role` (str)
      - `model` (str, optional, default "inherit")
      - `owned_paths` (list[str])
      - `prompt` (str)
  - `integrator_prompt` (str, optional): Wave 2 integrator instructions.
  - `max_tokens` (int, optional, default 20_000_000)
  - `max_agents` (int, optional, default 8)
  - `max_seconds` (int, optional, default 1500)
  - `max_fix_rounds` (int, optional, default 2)

Windows safety rules enforced for every Wave 1 worker:
  - Strict runtime-verified disjoint file-ownership: `validate_disjoint_ownership`
    rejects overlapping paths or directory prefixes before any worker starts,
    and `verify_post_wave1_ownership` checks `git status --porcelain` afterward.
  - `workspace="inherit"`: zero repo cloning / patch-export overhead (works even
    when the IDE workspace root is a parent folder above `.git`).
  - Cargo semaphore: NEVER run `cargo` or `rustc` inside parallel Wave 1 workers
    (prevents Windows pagefile `os error 1455` and target-dir lock contention).
  - Git-index semaphore: NEVER run `git add`/`commit`/`checkout`/`reset` inside
    parallel Wave 1 workers (prevents `.git/index.lock` contention).
"""

import json
import os
import subprocess
import time

WORKER_SCHEMA = {
    "type": "object",
    "properties": {
        "id": {"type": "string"},
        "files_touched": {"type": "array", "items": {"type": "string"}},
        "summary": {"type": "string"},
    },
    "required": ["id", "files_touched", "summary"],
}

INTEGRATOR_SCHEMA = {
    "type": "object",
    "properties": {
        "ok": {"type": "boolean"},
        "failed_worker_id": {"type": ["string", "null"]},
        "error_summary": {"type": "string"},
        "test_summary": {"type": "string"},
    },
    "required": ["ok", "failed_worker_id", "error_summary", "test_summary"],
}


def _norm_path(p):
    cleaned = p.replace("\\", "/").strip()
    while cleaned.startswith("./"):
        cleaned = cleaned[2:]
    return cleaned.rstrip("/").lower()


def validate_disjoint_ownership(tasks):
    """Raise ValueError if any two Wave 1 tasks share a path or directory prefix."""
    seen = []  # list of (normalized_path, task_id, original_path)
    for task in tasks:
        tid = task["id"]
        for raw_p in task.get("owned_paths", []):
            np = _norm_path(raw_p)
            if not np:
                raise ValueError(f"Task '{tid}' has an empty owned_path")
            for prev_np, prev_tid, prev_raw in seen:
                if prev_tid == tid:
                    continue
                if (
                    np == prev_np
                    or np.startswith(prev_np + "/")
                    or prev_np.startswith(np + "/")
                ):
                    raise ValueError(
                        f"Overlapping owned_paths between '{prev_tid}' ({prev_raw}) "
                        f"and '{tid}' ({raw_p})"
                    )
            seen.append((np, tid, raw_p))


def snapshot_dirty_paths(repo_root):
    """Return a set of normalized dirty/untracked relative paths from `git status --porcelain`."""
    proc = subprocess.run(
        ["git", "status", "--porcelain"],
        cwd=repo_root,
        capture_output=True,
        text=True,
        check=True,
    )
    dirty = set()
    for line in proc.stdout.splitlines():
        if len(line) < 4:
            continue
        raw = line[3:].strip()
        if " -> " in raw:
            raw = raw.split(" -> ", 1)[1].strip()
        raw = raw.strip('"')
        np = _norm_path(raw)
        if np:
            dirty.add(np)
    return dirty


def _is_path_allowed(np, allowed):
    return any(np == a or np.startswith(a + "/") for a in allowed)


def verify_post_wave1_ownership(repo_root, pre_dirty, tasks):
    """Raise RuntimeError if Wave 1 modified or created any path outside declared owned_paths."""
    post_dirty = snapshot_dirty_paths(repo_root)
    new_dirty = sorted(post_dirty - pre_dirty)
    allowed = [_norm_path(p) for t in tasks for p in t.get("owned_paths", []) if _norm_path(p)]
    offenders = [p for p in new_dirty if not _is_path_allowed(p, allowed)]
    if offenders:
        raise RuntimeError(
            "Wave 1 ownership violation! Unexpected files modified/created outside owned_paths: "
            + ", ".join(offenders)
        )
    return new_dirty


def build_worker_prompt(sprint_number, repo_root, task):
    tid = task["id"]
    owned = task["owned_paths"]
    owned_lines = "\n".join(f"- `{p}`" for p in owned)

    return f"""# NEXARY Sprint {sprint_number} — Wave 1 Worker `{tid}` ({task['role']})

Working directory / repo root: `{repo_root}`

## Exclusive file ownership (STRICT — runtime-verified disjoint)
You may ONLY create or edit files matching:
{owned_lines}

Do NOT touch any other file in the repository.

## Critical Windows Cargo & Git-index semaphore rules
1. NEVER run `cargo build`, `cargo check`, `cargo clippy`, `cargo test`, or `rustc` inside this Wave 1 worker.
   Multiple concurrent Cargo processes exhaust the Windows pagefile (`os error 1455`) and block on target locks.
2. NEVER run mutating git commands (`git add`, `git commit`, `git checkout`, `git reset`, `git stash`) inside this Wave 1 worker.
   Concurrent git writes contend on `.git/index.lock`.
3. You MAY read any file in `{repo_root}`, edit your owned files directly in place, and validate JSON files via PowerShell `ConvertFrom-Json`.
The Wave 2 Integrator will run the single unified 24-crate Cargo gate after all Wave 1 workers finish.

## Repository conventions
- Keep `#![forbid(unsafe_code)]` (do not add `unsafe`).
- Zero `unwrap()` / `expect()` in production code (tests may use `expect(...)`).
- Zero clippy warnings under `-D warnings` (Rust 1.100): prefer `as_chunks::<4>().0.iter()` over `chunks_exact(4)`, and avoid `}} else {{ ... }} if ...` on a single line.
- Windows PowerShell 5.1 shell: NEVER use `&&` or `||`. Use `;` and check `$LASTEXITCODE`.
- Never use NEXARY reserved keywords (`len`, `on`, `state`, `map`, `test`, `to_string`, `assert`, `assert_eq`) as variable/parameter names in `.nex` files.
- Always write map literals as `map {{ "k": "v" }}` in `.nex` files.
- Keep contract-verified `.nex` functions to `1..=3` `i64` parameters.

## Task specification
{task['prompt']}

## Before finishing
Call `finish` with:
- `id`: `"{tid}"`
- `files_touched`: list of relative paths modified/created inside your owned paths
- `summary`: concise summary of changes made
"""


def build_integrator_prompt(sprint_number, repo_root, worker_results, extra_prompt):
    res_list = "\n".join(
        f"- `{r['id']}` ({len(r['files_touched'])} files: {', '.join(r['files_touched'])}): {r['summary']}"
        for r in worker_results
    )
    return f"""# NEXARY Sprint {sprint_number} — Wave 2 Sprint Integrator

Working directory: `{repo_root}`

## Wave 1 workers completed directly in the working tree (disjoint file ownership)
{res_list}

## Instructions
1. Run `git status --short` first to confirm all Wave 1 modifications and new files are present and clean.
2. Run formatting/verification/Cargo checks strictly sequentially (PowerShell 5.1, `;` + `$LASTEXITCODE`, `-j 2` for debug, NEVER parallel cargo invocations).
{extra_prompt}
3. Call `finish` with:
   - `ok`: `true` only if ALL checks/tests succeeded with exit code 0, else `false`.
   - `failed_worker_id`: the Wave 1 worker `id` most responsible for any failure, or `null` if `ok` is `true` or failure is cross-cutting.
   - `error_summary`: concise exact compiler/test failure message if `not ok`, else `""`.
   - `test_summary`: concise summary of test counts and gate results.
"""


async def run_orchestrator(scope):
    t0 = time.time()
    sprint_number = int(args["sprint_number"])
    repo_root = args.get("repo_root") or (WORKSPACES[0] if WORKSPACES else ".")
    tasks = list(args["tasks"])
    integrator_prompt = args.get("integrator_prompt", "")
    max_fix_rounds = int(args.get("max_fix_rounds", 2))

    validate_disjoint_ownership(tasks)
    pre_dirty = snapshot_dirty_paths(repo_root)
    log(
        f"Sprint {sprint_number} orchestrator started: {len(tasks)} disjoint Wave 1 worker(s), "
        f"repo_root={repo_root}, pre_dirty={len(pre_dirty)}"
    )

    phase("Wave 1: Parallel Implementation")
    w1_start = time.time()

    def make_worker(task):
        prompt = build_worker_prompt(sprint_number, repo_root, task)
        return agent(
            prompt=prompt,
            schema=WORKER_SCHEMA,
            role=task["role"],
            type_name="self",
            workspace="inherit",
            model=task.get("model", "inherit"),
        )

    worker_results = await parallel(tasks, make_worker)
    w1_secs = round(time.time() - w1_start, 2)
    new_dirty = verify_post_wave1_ownership(repo_root, pre_dirty, tasks)
    log(
        f"Wave 1 completed in {w1_secs}s ({len(worker_results)} workers finished, "
        f"{len(new_dirty)} paths verified within owned_paths)"
    )

    for r in worker_results:
        log(f"  worker [{r['id']}]: {len(r['files_touched'])} files - {r['summary'][:120]}")

    integration_result = None
    w2_secs = 0.0
    if integrator_prompt:
        phase("Wave 2: Integrate & Verify")
        w2_start = time.time()
        integrator = agent(
            "You are the NEXARY Sprint Integrator. Verify the working tree, enforce Windows PowerShell 5.1 rules, zero warnings, #![forbid(unsafe_code)] in 22/24 crates, and report exact empirical outputs.",
            role=f"Sprint {sprint_number} Integrator",
            type_name="self",
            workspace="inherit",
            model="inherit",
        )
        prompt = build_integrator_prompt(
            sprint_number, repo_root, worker_results, integrator_prompt
        )
        integration_result = await integrator(prompt, INTEGRATOR_SCHEMA)

        fix_round = 0
        while not integration_result["ok"] and fix_round < max_fix_rounds:
            fix_round += 1
            log(
                f"Wave 2 fix round {fix_round}/{max_fix_rounds}: "
                f"{integration_result['error_summary'][:240]}"
            )
            fix_prompt = (
                f"Fix round {fix_round}/{max_fix_rounds}. The previous verification failed with:\n"
                f"worker: {integration_result['failed_worker_id']}\n"
                f"error: {integration_result['error_summary']}\n\n"
                "Apply the minimal targeted fix directly in the working tree, re-run only the failed check(s) and any affected gate, "
                "and call `finish` with updated INTEGRATOR_SCHEMA status."
            )
            integration_result = await integrator(fix_prompt, INTEGRATOR_SCHEMA)

        del integrator
        w2_secs = round(time.time() - w2_start, 2)
        log(f"Wave 2 completed in {w2_secs}s (ok={integration_result['ok']})")

    total_secs = round(time.time() - t0, 2)
    tok = tokens_used(scope)
    summary = {
        "sprint_number": sprint_number,
        "wave1_seconds": w1_secs,
        "wave2_seconds": w2_secs,
        "total_seconds": total_secs,
        "workers": worker_results,
        "integration": integration_result,
        "tokens": tok,
    }
    log(f"Total elapsed: {total_secs}s | tokens: {tok['total_tokens']}")
    print(json.dumps(summary, indent=2))
    return summary


max_tokens = int(args.get("max_tokens", 20_000_000))
max_agents = int(args.get("max_agents", 8))
max_seconds = int(args.get("max_seconds", 1500))

try:
    result = await with_budget(
        run_orchestrator,
        max_tokens=max_tokens,
        max_agents=max_agents,
        max_seconds=max_seconds,
    )
except BudgetExceeded as e:
    log(f"Orchestrator stopped by budget: {e}")
    raise
