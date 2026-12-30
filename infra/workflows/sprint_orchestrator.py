"""Reusable 4-wave DAG Sprint Orchestrator for NEXARY (`run_workflow`).

Reads sprint configuration from `args`:
  - `sprint_number` (int): sprint identifier (e.g. 30).
  - `repo_root` (str, optional): repository root (defaults to WORKSPACES[0]).
  - `patch_dir` (str): absolute persistent directory where Wave 1 workers save `<id>.patch`.
  - `tasks` (list[dict]): Wave 1 worker specs, each containing:
      - `id` (str)
      - `role` (str)
      - `model` (str, optional, default "inherit")
      - `owned_paths` (list[str])
      - `prompt` (str)
  - `integrator_prompt` (str, optional): Wave 2 integrator instructions.
  - `max_tokens` (int, optional, default 4_000_000)
  - `max_agents` (int, optional, default 8)
  - `max_seconds` (int, optional, default 900)
  - `max_fix_rounds` (int, optional, default 2)

Windows safety rules enforced for every Wave 1 worker:
  - Strict file-ownership: edit ONLY `owned_paths`.
  - Cargo semaphore: NEVER run `cargo` inside parallel Wave 1 workers
    (prevents Windows pagefile `os error 1455` and multi-GB `target/` duplication).
  - Ephemeral `workspace="share"`: export unified diff with `git add -N` + `git diff --binary`
    into `<patch_dir>/<id>.patch` before calling `finish`.
"""

import json
import os
import time

WORKER_SCHEMA = {
    "type": "object",
    "properties": {
        "id": {"type": "string"},
        "patch_path": {"type": "string"},
        "files_touched": {"type": "array", "items": {"type": "string"}},
        "summary": {"type": "string"},
    },
    "required": ["id", "patch_path", "files_touched", "summary"],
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


def build_worker_prompt(sprint_number, patch_dir, task):
    tid = task["id"]
    owned = task["owned_paths"]
    owned_lines = "\n".join(f"- `{p}`" for p in owned)
    owned_git_args = " ".join(f'"{p}"' for p in owned)
    patch_path = os.path.join(patch_dir, f"{tid}.patch")

    return f"""# NEXARY Sprint {sprint_number} — Wave 1 Worker `{tid}` ({task['role']})

## Exclusive file ownership (STRICT)
You may ONLY create or edit files matching:
{owned_lines}

Do NOT touch any other file in the repository.

## Critical Windows Cargo semaphore rule
NEVER run `cargo build`, `cargo check`, `cargo clippy`, `cargo test`, or `rustc` inside this Wave 1 worker.
Multiple concurrent Cargo processes exhaust the Windows pagefile (`os error 1455`) and duplicate multi-GB `target/` directories.
You may inspect files, edit code, and validate JSON files via PowerShell `ConvertFrom-Json`.
The Wave 2 Integrator will run the single unified 24-crate Cargo gate after applying all patches.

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

## Required patch export before finishing (workspace is ephemeral!)
Your `workspace="share"` copy will be deleted when you finish. Export your exact diff to `{patch_path}`:
1. Run `git status --short`. Confirm ONLY files inside your owned paths were changed/created.
2. For any newly created untracked files inside your owned paths, run `git add -N <file>` so they appear in `git diff`.
3. Export the binary-safe unified diff using PowerShell:
   ```powershell
   New-Item -ItemType Directory -Force -Path "{patch_dir}" | Out-Null
   git diff --binary -- {owned_git_args} | Out-File -FilePath "{patch_path}" -Encoding utf8
   ```
   (Even better: use `cmd /c "git diff --binary -- {owned_git_args} > \\"{patch_path}\\""` or `[System.IO.File]::WriteAllBytes` so LF/CRLF line endings stay exact without a UTF-8 BOM!)
4. Verify `{patch_path}` exists and has length > 0 bytes (`(Get-Item "{patch_path}").Length`).
5. Call `finish` with:
   - `id`: `"{tid}"`
   - `patch_path`: `"{patch_path}"`
   - `files_touched`: list of relative paths modified/created
   - `summary`: concise summary of changes made
"""


def build_integrator_prompt(sprint_number, repo_root, patch_dir, patch_results, extra_prompt):
    patch_list = "\n".join(
        f"- `{r['id']}` -> `{r['patch_path']}` ({len(r['files_touched'])} files): {r['summary']}"
        for r in patch_results
    )
    return f"""# NEXARY Sprint {sprint_number} — Wave 2 Sprint Integrator

Working directory: `{repo_root}`
Patch directory: `{patch_dir}`

## Wave 1 patches to apply in deterministic order
{patch_list}

## Instructions
1. Apply each patch onto the current working tree using:
   `git apply --whitespace=nowarn "<patch_path>"`
   If a patch has a minor conflict or encoding BOM, strip BOM if present and check `git apply --check` / resolve minimally.
2. Run formatting/verification/Cargo checks strictly as instructed below (PowerShell 5.1, `;` + `$LASTEXITCODE`, `-j 2` for debug, NEVER parallel cargo invocations).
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
    patch_dir = args["patch_dir"]
    tasks = list(args["tasks"])
    integrator_prompt = args.get("integrator_prompt", "")
    max_fix_rounds = int(args.get("max_fix_rounds", 2))

    os.makedirs(patch_dir, exist_ok=True)
    log(f"Sprint {sprint_number} orchestrator started: {len(tasks)} Wave 1 worker(s), patch_dir={patch_dir}")

    phase("Wave 1: Parallel Implementation")
    w1_start = time.time()

    def make_worker(task):
        prompt = build_worker_prompt(sprint_number, patch_dir, task)
        return agent(
            prompt=prompt,
            schema=WORKER_SCHEMA,
            role=task["role"],
            type_name="self",
            workspace="share",
            model=task.get("model", "inherit"),
        )

    patch_results = await parallel(tasks, make_worker)
    w1_secs = round(time.time() - w1_start, 2)
    log(f"Wave 1 completed in {w1_secs}s ({len(patch_results)} patches exported)")

    for r in patch_results:
        size = os.path.getsize(r["patch_path"]) if os.path.exists(r["patch_path"]) else -1
        log(f"  patch [{r['id']}]: {r['patch_path']} ({size} bytes, {len(r['files_touched'])} files)")

    integration_result = None
    w2_secs = 0.0
    if integrator_prompt:
        phase("Wave 2: Integrate & Verify")
        w2_start = time.time()
        integrator = agent(
            "You are the NEXARY Sprint Integrator. Apply patches carefully, enforce Windows PowerShell 5.1 rules, zero warnings, #![forbid(unsafe_code)] in 22/24 crates, and report exact empirical outputs.",
            role=f"Sprint {sprint_number} Integrator",
            type_name="self",
            workspace="inherit",
            model="inherit",
        )
        prompt = build_integrator_prompt(
            sprint_number, repo_root, patch_dir, patch_results, integrator_prompt
        )
        integration_result = await integrator(prompt, INTEGRATOR_SCHEMA)

        fix_round = 0
        while not integration_result["ok"] and fix_round < max_fix_rounds:
            fix_round += 1
            log(f"Wave 2 fix round {fix_round}/{max_fix_rounds}: {integration_result['error_summary'][:240]}")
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
        "patches": patch_results,
        "integration": integration_result,
        "tokens": tok,
    }
    log(f"Total elapsed: {total_secs}s | tokens: {tok['total_tokens']}")
    print(json.dumps(summary, indent=2))
    return summary


max_tokens = int(args.get("max_tokens", 4_000_000))
max_agents = int(args.get("max_agents", 8))
max_seconds = int(args.get("max_seconds", 900))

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
