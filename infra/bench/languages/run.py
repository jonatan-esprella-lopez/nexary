"""Runs the same small programs in every language found on this machine.

Usage: python infra/bench/languages/run.py [repetitions]
Needs target/release/nexary built. Times include process start. Rust and NEXARY use -O2;
NEXARY checks integer overflow, release Rust and Java do not.
"""
import os, random, shutil, statistics, subprocess, sys, tempfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXE = ".exe" if os.name == "nt" else ""
NEXARY = HERE.parents[2] / "target" / "release" / ("nexary" + EXE)
REPS = int(sys.argv[1]) if len(sys.argv) > 1 else 7


def sh(*cmd):
    subprocess.run([str(c) for c in cmd], check=True, capture_output=True)


def build(program, out):
    """Commands that run `program`, by language."""
    src = HERE / program
    rust, nex, gen = out / f"{program}_rs{EXE}", out / f"{program}_nex{EXE}", out / f"{program}_nex.rs"
    sh("rustc", "--edition=2021", "-Copt-level=2", src / "main.rs", "-o", rust)
    sh(NEXARY, "build", src / "main.nex", "-o", gen)
    sh("rustc", "--edition=2021", "-Copt-level=2", gen, "-o", nex)
    commands = {"NEXARY": [nex], "Rust": [rust]}
    if shutil.which("javac"):
        sh("javac", "-d", out / program, src / "Main.java")
        commands["Java"] = ["java", "-cp", out / program, "Main"]
    if shutil.which("node"):
        commands["Node.js"] = ["node", src / "main.js"]
    commands["Python"] = [sys.executable, src / "main.py"]
    return {k: [str(c) for c in v] for k, v in commands.items()}


def peak_memory(process):
    """Peak memory in MiB of a finished process, or None where unsupported."""
    if os.name != "nt":
        return None
    import ctypes
    from ctypes import wintypes

    class Counters(ctypes.Structure):
        _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
            (n, ctypes.c_size_t) for n in ("peak", "ws", "a", "b", "c", "d", "e", "f")]

    c = Counters()
    c.cb = ctypes.sizeof(c)
    ok = ctypes.WinDLL("psapi").GetProcessMemoryInfo(
        wintypes.HANDLE(int(process._handle)), ctypes.byref(c), c.cb)
    return c.peak / 2**20 if ok else None


def main():
    with tempfile.TemporaryDirectory() as tmp:
        times, memory = {}, {}
        programs = ["hello", "fib", "sieve", "matmul", "wordcount", "sort"]
        for program in programs:
            commands = build(program, Path(tmp))
            outputs = set()
            for _ in range(REPS):
                for lang, cmd in random.sample(list(commands.items()), len(commands)):
                    start = time.perf_counter()
                    p = subprocess.Popen(cmd, stdout=subprocess.PIPE)
                    out = p.communicate()[0]
                    times.setdefault((program, lang), []).append((time.perf_counter() - start) * 1e3)
                    memory[program, lang] = peak_memory(p)
                    assert p.returncode == 0, cmd
                    outputs.add(tuple(out.decode().split()))
            assert len(outputs) == 1, (program, outputs)
        langs = list(commands)
        for title, cell in (
            ("ms (median)", lambda p, l: f"{statistics.median(times[p, l]):.0f}"),
            ("peak MiB", lambda p, l: "-" if memory[p, l] is None else f"{memory[p, l]:.0f}"),
        ):
            print(f"\n| {title} | " + " | ".join(langs) + " |\n|---|" + "---:|" * len(langs))
            for p in programs:
                print(f"| {p} | " + " | ".join(cell(p, l) for l in langs) + " |")
        print("\nhello, KiB:", {n: os.path.getsize(Path(tmp) / f"hello_{s}{EXE}") // 1024
                                for n, s in (("NEXARY", "nex"), ("Rust", "rs"))})


main()
