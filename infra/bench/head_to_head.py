"""NX-012 / E01 Reproducible Head-to-Head Benchmark Harness.
Compares NEXARY AOT native binary vs Reference Rust vs Node.js (V8) vs Python 3
on identical workload (`sum_squares(1_000_000)` with checked arithmetic),
randomized execution order, warmup excluded, n=30 runs -> CSV for benchmarks/analyze.py.
"""
import csv
import os
import platform
import random
import subprocess
import sys
import tempfile
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
REPS = int(sys.argv[1]) if len(sys.argv) > 1 else 30
OUT_CSV = Path(sys.argv[2]) if len(sys.argv) > 2 else ROOT / "dist" / "head_to_head_n30.csv"

NEX_SRC = """fn sum_squares(n: i64) -> i64 {
    let mut acc = 0;
    let mut i = 1;
    while i <= n {
        acc = acc + i * i;
        i = i + 1;
    }
    return acc;
}
print(sum_squares(1000000));
"""

RUST_REF_SRC = """#![forbid(unsafe_code)]
fn sum_squares(n: i64) -> i64 {
    let mut acc: i64 = 0;
    let mut i: i64 = 1;
    while i <= n {
        acc = acc.checked_add(i.checked_mul(i).expect("ov")).expect("ov");
        i = i.checked_add(1).expect("ov");
    }
    acc
}
fn main() {
    println!("{}", sum_squares(1_000_000));
}
"""

JS_SRC = """function sumSquares(n) {
  let acc = 0n;
  for (let i = 1n; i <= n; i++) {
    acc += i * i;
  }
  return acc;
}
console.log(sumSquares(1000000n).toString());
"""

PY_SRC = """def sum_squares(n):
    acc = 0
    i = 1
    while i <= n:
        acc += i * i
        i += 1
    return acc
print(sum_squares(1_000_000))
"""

EXPECTED = "333333833333500000"


def git_commit():
    try:
        return subprocess.check_output(
            ["git", "-C", str(ROOT), "rev-parse", "--short", "HEAD"], text=True
        ).strip()
    except Exception:
        return "local"


def main():
    commit = git_commit()
    target = f"{platform.machine().lower()}-{platform.system().lower()}"
    device = f"{platform.system().lower()}-host"
    exe_ext = ".exe" if os.name == "nt" else ""

    with tempfile.TemporaryDirectory(prefix="nexary_h2h_") as tmp:
        td = Path(tmp)
        nex_file = td / "bench.nex"
        nex_rs = td / "bench_nex.rs"
        nex_bin = td / f"bench_nex{exe_ext}"
        rust_rs = td / "bench_ref.rs"
        rust_bin = td / f"bench_ref{exe_ext}"
        js_file = td / "bench.js"
        py_file = td / "bench.py"

        nex_file.write_text(NEX_SRC, encoding="utf-8")
        rust_rs.write_text(RUST_REF_SRC, encoding="utf-8")
        js_file.write_text(JS_SRC, encoding="utf-8")
        py_file.write_text(PY_SRC, encoding="utf-8")

        # Compile .nex -> .rs using release nexary CLI
        nexary_cli = ROOT / "target" / "release" / f"nexary{exe_ext}"
        if not nexary_cli.exists():
            subprocess.run(
                ["cargo", "build", "--release", "--locked", "-p", "nex-cli"],
                cwd=str(ROOT),
                check=True,
            )
        subprocess.run(
            [str(nexary_cli), "build", str(nex_file), "-o", str(nex_rs)],
            cwd=str(ROOT),
            check=True,
        )
        nex_wasm = td / "bench_nex.wasm"
        subprocess.run(
            [str(nexary_cli), "build", str(nex_file), "--emit-wasm", str(nex_wasm)],
            cwd=str(ROOT),
            check=True,
        )

        # Compile both NEXARY generated Rust and Reference Rust with identical release flags
        flags = ["--edition=2021", "-C", "opt-level=3", "-C", "lto=thin", "-C", "strip=symbols"]
        subprocess.run(["rustc", *flags, str(nex_rs), "-o", str(nex_bin)], check=True)
        subprocess.run(["rustc", *flags, str(rust_rs), "-o", str(rust_bin)], check=True)

        runners = [
            ("nexary-aot", [str(nex_bin)]),
            (
                "nexary-cranelift-jit",
                [
                    str(nexary_cli),
                    "run",
                    str(nex_file),
                    "--cranelift",
                    "--fn",
                    "sum_squares",
                    "--arg",
                    "1000000",
                ],
            ),
            ("rust-ref-aot", [str(rust_bin)]),
            ("nodejs-v8", ["node", str(js_file)]),
            ("python-3.13", [sys.executable, str(py_file)]),
        ]

        # Warmup & exact output parity validation
        for fw, cmd in runners:
            for _ in range(3):
                out = subprocess.check_output(cmd, text=True).strip()
                if out != EXPECTED:
                    raise SystemExit(f"Output mismatch for {fw}: {out!r} != {EXPECTED!r}")

        # Randomized order schedule across REPS
        schedule = [(fw, cmd, run) for run in range(1, REPS + 1) for fw, cmd in runners]
        rng = random.Random(20261227)
        rng.shuffle(schedule)

        rows = []
        for fw, cmd, run in schedule:
            t0 = time.perf_counter()
            out = subprocess.check_output(cmd, text=True).strip()
            elapsed_ms = (time.perf_counter() - t0) * 1000.0
            assert out == EXPECTED
            rows.append(
                [fw, commit, target, device, "H2H_sum_squares_1M", "wall_time", "ms", run, f"{elapsed_ms:.4f}"]
            )

        # Record AOT binary sizes (KB) & direct Wasm binary size (KB)
        for fw, path in [("nexary-aot", nex_bin), ("rust-ref-aot", rust_bin), ("nexary-wasm", nex_wasm)]:
            kb = path.stat().st_size / 1024.0
            rows.append([fw, commit, target, device, "H2H_sum_squares_1M", "binary_size", "KB", 1, f"{kb:.4f}"])

        OUT_CSV.parent.mkdir(parents=True, exist_ok=True)
        with OUT_CSV.open("w", encoding="utf-8", newline="") as f:
            w = csv.writer(f)
            w.writerow(["framework", "commit", "target", "device", "workload", "metric", "unit", "run", "value"])
            w.writerows(rows)

        print(f"Wrote {len(rows)} head-to-head samples to {OUT_CSV}")


if __name__ == "__main__":
    main()
