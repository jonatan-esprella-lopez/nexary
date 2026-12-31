//! Autonomous sub-100ms native executable builder (`nexary build --native-fast`) without `rustc`.
//!
//! Pipeline:
//! 1. `nex_cranelift::emit_executable_object_bytes(&mir, mod_name)` emits a native COFF `.obj` /
//!    ELF `.o` / Mach-O `.o` containing all reachable functions, top-level statements, and a
//!    CRT-free entry shim (`nex_crt_entry` / `main`).
//! 2. Links directly against the prebuilt `nex_ffi` runtime library (`nex_ffi.dll.lib` + `nex_ffi.dll`
//!    on Windows via `lld-link`, or `libnex_ffi.{so,dylib,a}` on Linux/macOS via `cc`/`ld.lld`)
//!    without invoking `rustc`.

use nex_cranelift::emit_executable_object_bytes;
use nex_mir::MirProgram;
use nex_shield::sha256_hex;
use serde::Serialize;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::time::Instant;

#[derive(Debug, Clone, Serialize)]
pub struct NativeFastReport {
    pub output: String,
    pub binary_bytes: usize,
    pub binary_sha256: String,
    pub cranelift_ms: f64,
    pub link_ms: f64,
    pub total_ms: f64,
    pub elided_checks: usize,
    pub target_triple: String,
    pub linker: String,
    pub runtime_dir: String,
    pub invoked_rustc: bool,
}

fn find_runtime_lib_dir() -> Result<PathBuf, String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(custom) = env::var("NEXARY_RT_DIR") {
        candidates.push(PathBuf::from(custom));
    }
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.to_path_buf());
            if let Some(parent) = dir.parent() {
                candidates.push(parent.to_path_buf());
            }
        }
    }
    candidates.push(PathBuf::from("target/release"));
    candidates.push(PathBuf::from("target/debug"));

    for dir in candidates {
        if cfg!(windows) {
            if dir.join("nex_ffi.dll.lib").is_file() && dir.join("nex_ffi.dll").is_file() {
                return Ok(dir);
            }
        } else if cfg!(target_os = "macos") {
            if dir.join("libnex_ffi.dylib").is_file() || dir.join("libnex_ffi.a").is_file() {
                return Ok(dir);
            }
        } else if dir.join("libnex_ffi.so").is_file() || dir.join("libnex_ffi.a").is_file() {
            return Ok(dir);
        }
    }
    Err(
        "no se encontró la librería runtime 'nex_ffi' (ejecuta `cargo build -p nex-ffi` o define NEXARY_RT_DIR)"
            .to_string(),
    )
}

#[cfg(windows)]
fn discover_windows_linker() -> Option<PathBuf> {
    if let Ok(custom) = env::var("NEXARY_LINKER") {
        let p = PathBuf::from(custom);
        if p.is_file() {
            return Some(p);
        }
    }
    // Check standard rustup toolchain location directly (zero subprocess spawn!).
    if let Ok(profile) = env::var("USERPROFILE") {
        let base = PathBuf::from(profile)
            .join(".rustup")
            .join("toolchains")
            .join("stable-x86_64-pc-windows-msvc")
            .join("lib")
            .join("rustlib")
            .join("x86_64-pc-windows-msvc")
            .join("bin")
            .join("gcc-ld")
            .join("lld-link.exe");
        if base.is_file() {
            return Some(base);
        }
    }
    if let Ok(home) = env::var("RUSTUP_HOME") {
        let base = PathBuf::from(home)
            .join("toolchains")
            .join("stable-x86_64-pc-windows-msvc")
            .join("lib")
            .join("rustlib")
            .join("x86_64-pc-windows-msvc")
            .join("bin")
            .join("gcc-ld")
            .join("lld-link.exe");
        if base.is_file() {
            return Some(base);
        }
    }
    // Fallback: search PATH for lld-link.exe
    if let Ok(path_var) = env::var("PATH") {
        for entry in env::split_paths(&path_var) {
            let cand = entry.join("lld-link.exe");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

fn find_native_linker() -> Result<PathBuf, String> {
    static CACHED: OnceLock<Option<PathBuf>> = OnceLock::new();
    let found = CACHED.get_or_init(|| {
        #[cfg(windows)]
        {
            discover_windows_linker()
        }
        #[cfg(not(windows))]
        {
            if let Ok(custom) = env::var("NEXARY_LINKER") {
                let p = PathBuf::from(custom);
                if p.is_file() {
                    return Some(p);
                }
            }
            for cand in ["cc", "clang", "gcc"] {
                if let Ok(path_var) = env::var("PATH") {
                    for entry in env::split_paths(&path_var) {
                        let p = entry.join(cand);
                        if p.is_file() {
                            return Some(p);
                        }
                    }
                }
            }
            Some(PathBuf::from("cc"))
        }
    });
    found.clone().ok_or_else(|| {
        "no se encontró enlazador nativo (lld-link.exe en Windows o cc en Unix; define NEXARY_LINKER)"
            .to_string()
    })
}

/// Compiles `mir` directly into a native host executable at `out_exe` using `nex-cranelift`
/// and the native linker against `libnex_rt` (`nex_ffi`) without invoking `rustc`.
pub fn build_native_fast(
    mir: &MirProgram,
    module_name: &str,
    out_exe: &Path,
) -> Result<NativeFastReport, String> {
    let t_total = Instant::now();
    let rt_dir = find_runtime_lib_dir()?;
    let linker = find_native_linker()?;

    if let Some(parent) = out_exe.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(parent)
            .map_err(|e| format!("no se pudo crear directorio de salida: {e}"))?;
    }

    let t_clif = Instant::now();
    let emitted = emit_executable_object_bytes(mir, module_name).map_err(|e| e.to_string())?;
    let cranelift_ms = t_clif.elapsed().as_secs_f64() * 1_000.0;

    let obj_ext = if cfg!(windows) { "obj" } else { "o" };
    let obj_path = out_exe.with_extension(obj_ext);
    fs::write(&obj_path, &emitted.bytes)
        .map_err(|e| format!("no se pudo escribir objeto temporal: {e}"))?;

    let t_link = Instant::now();
    let link_output = if cfg!(windows) {
        let import_lib = rt_dir.join("nex_ffi.dll.lib");
        let out_flag = format!("/OUT:{}", out_exe.display());
        Command::new(&linker)
            .arg("/NOLOGO")
            .arg("/SUBSYSTEM:CONSOLE")
            .arg("/ENTRY:nex_crt_entry")
            .arg(&out_flag)
            .arg(&obj_path)
            .arg(&import_lib)
            .output()
            .map_err(|e| format!("falló invocación de '{}': {e}", linker.display()))?
    } else {
        let rpath = format!("-Wl,-rpath,{}", rt_dir.display());
        Command::new(&linker)
            .arg(&obj_path)
            .arg("-L")
            .arg(&rt_dir)
            .arg("-lnex_ffi")
            .arg(&rpath)
            .arg("-o")
            .arg(out_exe)
            .output()
            .map_err(|e| format!("falló invocación de '{}': {e}", linker.display()))?
    };

    let _ = fs::remove_file(&obj_path);

    if !link_output.status.success() {
        let stderr = String::from_utf8_lossy(&link_output.stderr);
        let stdout = String::from_utf8_lossy(&link_output.stdout);
        return Err(format!(
            "error de enlazado nativo ({}): {} {}",
            linker.display(),
            stdout.trim(),
            stderr.trim()
        ));
    }

    // Ensure runtime DLL sits alongside the output executable on Windows if out_dir != rt_dir.
    #[cfg(windows)]
    {
        let src_dll = rt_dir.join("nex_ffi.dll");
        if let Some(out_dir) = out_exe.parent() {
            let dst_dll = if out_dir.as_os_str().is_empty() {
                PathBuf::from("nex_ffi.dll")
            } else {
                out_dir.join("nex_ffi.dll")
            };
            let need_copy = match (fs::metadata(&src_dll), fs::metadata(&dst_dll)) {
                (Ok(sm), Ok(dm)) => sm.len() != dm.len(),
                (Ok(_), Err(_)) => true,
                _ => false,
            };
            if need_copy {
                let _ = fs::copy(&src_dll, &dst_dll);
            }
        }
    }

    let link_ms = t_link.elapsed().as_secs_f64() * 1_000.0;
    let total_ms = t_total.elapsed().as_secs_f64() * 1_000.0;

    let bin_bytes =
        fs::read(out_exe).map_err(|e| format!("no se pudo leer binario enlazado: {e}"))?;
    let binary_sha256 = sha256_hex(&bin_bytes);

    Ok(NativeFastReport {
        output: out_exe.display().to_string(),
        binary_bytes: bin_bytes.len(),
        binary_sha256,
        cranelift_ms,
        link_ms,
        total_ms,
        elided_checks: emitted.elided_checks,
        target_triple: emitted.target_triple,
        linker: linker.display().to_string(),
        runtime_dir: rt_dir.display().to_string(),
        invoked_rustc: false,
    })
}
