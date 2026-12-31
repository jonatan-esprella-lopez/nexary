//! W3C WebAssembly Component Model (WASI 0.2) binary encoder & validator (`#![forbid(unsafe_code)]`).
//!
//! Wraps a compiled NEXARY core Wasm 1.0 module and its canonical WASI 0.2 WIT interface into
//! a deterministic Component Model binary container (`\0asm\x0d\x00\x01\x00`):
//! - Header: magic `\0asm`, version `0x000d`, layer `0x0001` (Component Model binary format).
//! - Section `0x01` (Core Module): embeds the compiled core Wasm 1.0 module bytes verbatim.
//! - Section `0x02` (Core Instance): instantiates core module `0` with 0 imports.
//! - Section `0x00` (Custom Section `"wit-component-interface"`): embeds the canonical WIT contract
//!   + Shield capabilities metadata so component tooling can inspect interfaces deterministically.

use nex_mir::MirProgram;

use crate::{emit_wasm_bytes, emit_wit_interface, write_uleb128, WasmError};

/// Component Model binary preamble: `\0asm`, version `0x000d` (13), layer `0x0001` (component).
pub const COMPONENT_MAGIC_HEADER: [u8; 8] = [0x00, 0x61, 0x73, 0x6D, 0x0D, 0x00, 0x01, 0x00];

/// Result of compiling a NEXARY program into a W3C WASI 0.2 Component Model binary (`.wasm`).
#[derive(Debug, Clone)]
pub struct EmittedComponent {
    pub bytes: Vec<u8>,
    pub core_wasm_bytes: usize,
    pub exported_functions: Vec<String>,
    pub exported_types: Vec<String>,
    pub wit_text: String,
}

/// Decoded structural summary of a Component Model binary verified by `validate_wasm_component_bytes`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedComponent {
    pub core_module_bytes: Vec<u8>,
    pub core_instance_count: u32,
    pub wit_interface: Option<String>,
}

fn push_section(out: &mut Vec<u8>, section_id: u8, payload: &[u8]) {
    out.push(section_id);
    write_uleb128(out, payload.len() as u64);
    out.extend_from_slice(payload);
}

fn read_uleb128(bytes: &[u8], pos: &mut usize) -> Result<u64, WasmError> {
    let mut result = 0u64;
    let mut shift = 0u32;
    loop {
        let b = *bytes
            .get(*pos)
            .ok_or_else(|| WasmError::Unsupported("LEB128 truncado en componente Wasm".into()))?;
        *pos += 1;
        result |= u64::from(b & 0x7F)
            .checked_shl(shift)
            .ok_or_else(|| WasmError::Unsupported("overflow LEB128 en componente Wasm".into()))?;
        if (b & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
        if shift >= 64 {
            return Err(WasmError::Unsupported(
                "LEB128 demasiado largo en componente Wasm".into(),
            ));
        }
    }
}

/// Compiles `mir` into a deterministic W3C WASI 0.2 Component Model binary (`.wasm`).
pub fn emit_wasm_component_bytes(
    mir: &MirProgram,
    package_name: &str,
    interface_name: &str,
) -> Result<EmittedComponent, WasmError> {
    let core = emit_wasm_bytes(mir)?;
    let wit = emit_wit_interface(mir, package_name, interface_name)?;

    let mut out = Vec::with_capacity(core.bytes.len() + wit.wit.len() + 64);
    out.extend_from_slice(&COMPONENT_MAGIC_HEADER);

    // Section 0x01: Core Module (verbatim Wasm 1.0 binary)
    push_section(&mut out, 0x01, &core.bytes);

    // Section 0x02: Core Instance section — 1 instance: instantiate core module 0 with 0 args
    let mut inst_sec = Vec::with_capacity(8);
    write_uleb128(&mut inst_sec, 1); // count = 1
    inst_sec.push(0x00); // core:instanceexpr::instantiate
    write_uleb128(&mut inst_sec, 0); // module index 0
    write_uleb128(&mut inst_sec, 0); // 0 instantiate arguments
    push_section(&mut out, 0x02, &inst_sec);

    // Section 0x00: Custom section "wit-component-interface" carrying canonical WIT text
    let mut custom_sec = Vec::with_capacity(32 + wit.wit.len());
    let name = b"wit-component-interface";
    write_uleb128(&mut custom_sec, name.len() as u64);
    custom_sec.extend_from_slice(name);
    custom_sec.extend_from_slice(wit.wit.as_bytes());
    push_section(&mut out, 0x00, &custom_sec);

    Ok(EmittedComponent {
        bytes: out,
        core_wasm_bytes: core.bytes.len(),
        exported_functions: core.exported_functions,
        exported_types: wit.exported_types,
        wit_text: wit.wit,
    })
}

/// Parses and validates a Component Model binary emitted by `emit_wasm_component_bytes`,
/// returning the embedded core Wasm 1.0 module bytes and WIT metadata.
pub fn validate_wasm_component_bytes(bytes: &[u8]) -> Result<VerifiedComponent, WasmError> {
    if bytes.len() < 8 || bytes[0..8] != COMPONENT_MAGIC_HEADER {
        return Err(WasmError::Unsupported(
            "cabecera binaria WASI 0.2 Component Model inválida".into(),
        ));
    }
    let mut pos = 8usize;
    let mut core_module_bytes: Option<Vec<u8>> = None;
    let mut core_instance_count: u32 = 0;
    let mut wit_interface: Option<String> = None;

    while pos < bytes.len() {
        let sec_id = bytes[pos];
        pos += 1;
        let sec_len = read_uleb128(bytes, &mut pos)? as usize;
        let end = pos
            .checked_add(sec_len)
            .filter(|&e| e <= bytes.len())
            .ok_or_else(|| WasmError::Unsupported("sección truncada en componente Wasm".into()))?;
        let payload = &bytes[pos..end];
        pos = end;

        match sec_id {
            0x01 => {
                if payload.len() < 8 || payload[0..8] != [0x00, 0x61, 0x73, 0x6D, 1, 0, 0, 0] {
                    return Err(WasmError::Unsupported(
                        "módulo core embebido no es Wasm 1.0 válido".into(),
                    ));
                }
                core_module_bytes = Some(payload.to_vec());
            }
            0x02 => {
                let mut p = 0usize;
                core_instance_count = read_uleb128(payload, &mut p)? as u32;
            }
            0x00 => {
                let mut p = 0usize;
                let name_len = read_uleb128(payload, &mut p)? as usize;
                if let Some(name_end) = p.checked_add(name_len).filter(|&e| e <= payload.len()) {
                    if &payload[p..name_end] == b"wit-component-interface" {
                        let txt = std::str::from_utf8(&payload[name_end..]).map_err(|_| {
                            WasmError::Unsupported("sección WIT no es UTF-8 válido".into())
                        })?;
                        wit_interface = Some(txt.to_string());
                    }
                }
            }
            _ => {}
        }
    }

    let core_module_bytes = core_module_bytes.ok_or_else(|| {
        WasmError::Unsupported("componente Wasm sin sección de módulo core (0x01)".into())
    })?;
    Ok(VerifiedComponent {
        core_module_bytes,
        core_instance_count,
        wit_interface,
    })
}
