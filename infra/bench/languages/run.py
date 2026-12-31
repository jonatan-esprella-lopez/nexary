"""Runs the same small programs in every language found on this machine.

Usage: python infra/bench/languages/run.py [repetitions]
Needs `cargo build --release -p nex-cli -p nex-ffi`. Times include process start. C, Rust and
NEXARY use level 2 optimization; NEXARY checks integer overflow, C, release Rust and Java do not.
"NEXARY fast" is `nexary build --native-fast`, which skips rustc and supports fewer programs.
"""
import glob, os, random, shutil, statistics, subprocess, sys, tempfile, time
from pathlib import Path

HERE = Path(__file__).resolve().parent
EXE = ".exe" if os.name == "nt" else ""
NEXARY = HERE.parents[2] / "target" / "release" / ("nexary" + EXE)
REPS = int(sys.argv[1]) if len(sys.argv) > 1 else 7


def sh(*cmd, **kw):
    """Runs a build command and returns its time in ms."""
    start = time.perf_counter()
    subprocess.run([str(c) for c in cmd], check=True, capture_output=True, **kw)
    return (time.perf_counter() - start) * 1e3


def c_compiler():
    """(command prefix, output flag, environment) of a C compiler, or None."""
    for cc in ("cc", "gcc", "clang"):
        if shutil.which(cc):
            return [cc, "-O2"], "-o", None
    bat = sorted(glob.glob(r"C:\Program Files*\Microsoft Visual Studio\*\*\VC\Auxiliary\Build\vcvars64.bat"))
    if not bat:
        return None
    out = subprocess.run(f'"{bat[-1]}" >nul && set', shell=True, capture_output=True, text=True).stdout
    env = dict(line.split("=", 1) for line in out.splitlines() if "=" in line)
    cl = shutil.which("cl", path=env.get("PATH") or env.get("Path"))
    return ([cl, "/nologo", "/O2"], "/Fe:", env) if cl else None


CC = c_compiler()


def build(program, out):
    """Commands that run `program`, by language."""
    src = HERE / program
    rust, nex, gen = out / f"{program}_rs{EXE}", out / f"{program}_nex{EXE}", out / f"{program}_nex.rs"
    took = {}
    took["Rust"] = sh("rustc", "--edition=2021", "-Copt-level=2", src / "main.rs", "-o", rust)
    took["NEXARY"] = sh(NEXARY, "build", src / "main.nex", "-o", gen)
    took["NEXARY"] += sh("rustc", "--edition=2021", "-Copt-level=2", gen, "-o", nex)
    commands = {"NEXARY": [nex], "Rust": [rust]}
    fast = out / f"{program}_fast{EXE}"
    try:
        took["NEXARY fast"] = sh(NEXARY, "build", src / "main.nex", "--native-fast", "-o", fast)
        commands["NEXARY fast"] = [fast]
    except subprocess.CalledProcessError:
        pass  # not supported by the fast backend yet
    if CC:
        prefix, flag, env = CC
        exe = out / f"{program}_c{EXE}"
        target = [flag + str(exe)] if flag.startswith("/") else [flag, exe]
        took["C"] = sh(*prefix, src / "main.c", *target, cwd=out, env=env)
        commands["C"] = [exe]
    if shutil.which("javac"):
        took["Java"] = sh("javac", "-d", out / program, src / "Main.java")
        commands["Java"] = ["java", "-cp", out / program, "Main"]
    if shutil.which("node"):
        commands["Node.js"] = ["node", src / "main.js"]
    commands["Python"] = [sys.executable, src / "main.py"]
    return {k: [str(c) for c in v] for k, v in commands.items()}, took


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
        times, memory, builds = {}, {}, {}
        programs = ["hello", "fib", "sieve", "matmul", "wordcount", "sort"]
        for program in programs:
            build(program, Path(tmp))  # warm the file cache
            for _ in range(3):
                commands, took = build(program, Path(tmp))
                for lang, ms in took.items():
                    builds.setdefault((program, lang), []).append(ms)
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
        langs = [l for l in ("NEXARY", "NEXARY fast", "C", "Rust", "Java", "Node.js", "Python")
                 if any((p, l) in times for p in programs)]
        for title, cell in (
            ("run, ms (median)", lambda p, l: f"{statistics.median(times[p, l]):.0f}" if (p, l) in times else "-"),
            ("peak MiB", lambda p, l: f"{memory[p, l]:.0f}" if memory.get((p, l)) else "-"),
            ("build, ms (median)", lambda p, l: f"{statistics.median(builds[p, l]):.0f}" if (p, l) in builds else "-"),
        ):
            print(f"\n| {title} | " + " | ".join(langs) + " |\n|---|" + "---:|" * len(langs))
            for p in programs:
                print(f"| {p} | " + " | ".join(cell(p, l) for l in langs) + " |")
        print("\nhello, KiB:", {n: os.path.getsize(Path(tmp) / f"hello_{s}{EXE}") // 1024
                                for n, s in (("NEXARY", "nex"), ("NEXARY fast", "fast"), ("C", "c"), ("Rust", "rs"))
                                if (Path(tmp) / f"hello_{s}{EXE}").exists()})


main()
