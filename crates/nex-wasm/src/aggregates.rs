//! Native W3C WebAssembly 1.0 MVP lowering helpers for NEXARY ADTs:
//! structs, tuples, `Option<T>`, unit & payload enums, nested aggregates,
//! exact-width fields (`u8..u64`, `i8..i32`, `f32`, `f64`, `bool`),
//! linear-memory shadow stack loads/stores, structural equality, and
//! full non-`Result` pattern matching with strict short-circuit guards.

use crate::heap::is_heap_handle_type;
use crate::simd::{emit_vec4f32_eq, emit_vec4i64_eq, emit_vec8u8_eq};
use crate::{write_sleb128_i32, write_sleb128_i64, write_uleb128, FnEmitter, WasmError, WASM_I32};
use nex_sema::{
    EnumId, HirExpr, HirExprKind, HirFn, HirPattern, HirProgram, HirStmt, HirStmtKind, StructId,
    TypeId,
};
use std::collections::{HashMap, HashSet};

pub(crate) const WASM_SHADOW_STACK_MIN_PAGES: u8 = 4; // 256 KiB
pub(crate) const WASM_SHADOW_STACK_MAX_PAGES: u8 = 16; // 1 MiB
pub(crate) const WASM_SHADOW_STACK_TOP: i32 = 262_144; // 4 * 65536

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TypeLayout {
    pub(crate) size: u32,
    pub(crate) align: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FieldLayout {
    pub(crate) name: String,
    pub(crate) ty: TypeId,
    pub(crate) offset: u32,
    pub(crate) size: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StructLayout {
    pub(crate) fields: Vec<FieldLayout>,
    pub(crate) size: u32,
    pub(crate) align: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EnumLayout {
    pub(crate) payload_offset: u32,
    pub(crate) variants: Vec<Option<TypeId>>,
    pub(crate) size: u32,
    pub(crate) align: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OptionLayout {
    pub(crate) payload_ty: TypeId,
    pub(crate) payload_offset: u32,
    pub(crate) payload_size: u32,
    pub(crate) payload_align: u32,
    pub(crate) size: u32,
    pub(crate) align: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ResultLayout {
    pub(crate) ok_ty: TypeId,
    pub(crate) payload_offset: u32,
    pub(crate) ok_size: u32,
    pub(crate) ok_align: u32,
    pub(crate) size: u32,
    pub(crate) align: u32,
}

pub(crate) fn unwrap_future_type(ty: TypeId) -> TypeId {
    ty.future_inner().unwrap_or(ty)
}

pub(crate) fn is_result_type(ty: TypeId) -> bool {
    let ty = unwrap_future_type(ty);
    matches!(
        ty,
        TypeId::ResultI64
            | TypeId::ResultF64
            | TypeId::ResultBool
            | TypeId::ResultString
            | TypeId::ResultBytes
            | TypeId::ResultStruct(_)
            | TypeId::ResultEnum(_)
    )
}

pub(crate) fn is_option_type(ty: TypeId) -> bool {
    let ty = unwrap_future_type(ty);
    matches!(
        ty,
        TypeId::OptionI64
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionString
            | TypeId::OptionStruct(_)
            | TypeId::OptionEnum(_)
    )
}

#[derive(Debug, Clone, Default)]
pub(crate) struct LayoutTable {
    structs: HashMap<StructId, StructLayout>,
    enums: HashMap<EnumId, EnumLayout>,
    struct_defs: HashMap<StructId, Vec<(String, TypeId)>>,
    enum_defs: HashMap<EnumId, Vec<Option<TypeId>>>,
}

#[inline]
pub(crate) fn align_up(off: u32, align: u32) -> u32 {
    let a = align.max(1);
    let rem = off % a;
    if rem == 0 {
        off
    } else {
        off + (a - rem)
    }
}

pub(crate) fn is_aggregate_type(ty: TypeId) -> bool {
    let ty = unwrap_future_type(ty);
    matches!(
        ty,
        TypeId::OptionI64
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionString
            | TypeId::OptionStruct(_)
            | TypeId::OptionEnum(_)
            | TypeId::ResultI64
            | TypeId::ResultF64
            | TypeId::ResultBool
            | TypeId::ResultString
            | TypeId::ResultBytes
            | TypeId::ResultStruct(_)
            | TypeId::ResultEnum(_)
            | TypeId::Struct(_)
            | TypeId::Enum(_)
            | TypeId::Vec4f32
            | TypeId::Vec4i64
            | TypeId::Vec8u8
    )
}

fn scalar_layout(ty: TypeId) -> Option<TypeLayout> {
    let ty = unwrap_future_type(ty);
    match ty {
        TypeId::I8 | TypeId::U8 | TypeId::Bool => Some(TypeLayout { size: 1, align: 1 }),
        TypeId::I16 | TypeId::U16 => Some(TypeLayout { size: 2, align: 2 }),
        TypeId::I32
        | TypeId::U32
        | TypeId::F32
        | TypeId::ListI64
        | TypeId::Bytes
        | TypeId::String => Some(TypeLayout { size: 4, align: 4 }),
        TypeId::I64 | TypeId::U64 | TypeId::F64 => Some(TypeLayout { size: 8, align: 8 }),
        TypeId::Unit => Some(TypeLayout { size: 0, align: 1 }),
        _ => None,
    }
}

impl LayoutTable {
    pub(crate) fn from_hir(hir: &HirProgram) -> Self {
        let mut table = Self::default();
        for st in &hir.structs {
            table.struct_defs.insert(st.id, st.fields.clone());
        }
        for en in &hir.enums {
            let variants = en.variants.iter().map(|v| v.payload).collect();
            table.enum_defs.insert(en.id, variants);
        }
        let sids: Vec<StructId> = table.struct_defs.keys().copied().collect();
        for sid in sids {
            let mut visited_s = HashSet::new();
            let mut visited_e = HashSet::new();
            let _ = table.compute_struct(sid, &mut visited_s, &mut visited_e);
        }
        let eids: Vec<EnumId> = table.enum_defs.keys().copied().collect();
        for eid in eids {
            let mut visited_s = HashSet::new();
            let mut visited_e = HashSet::new();
            let _ = table.compute_enum(eid, &mut visited_s, &mut visited_e);
        }
        table
    }

    pub(crate) fn is_native_type(&self, ty: TypeId) -> bool {
        let mut visited_s = HashSet::new();
        let mut visited_e = HashSet::new();
        self.is_native_type_rec(ty, &mut visited_s, &mut visited_e)
    }

    fn is_native_type_rec(
        &self,
        ty: TypeId,
        visited_s: &mut HashSet<StructId>,
        visited_e: &mut HashSet<EnumId>,
    ) -> bool {
        let ty = unwrap_future_type(ty);
        match ty {
            TypeId::I8
            | TypeId::I16
            | TypeId::I32
            | TypeId::I64
            | TypeId::U8
            | TypeId::U16
            | TypeId::U32
            | TypeId::U64
            | TypeId::F32
            | TypeId::F64
            | TypeId::Bool
            | TypeId::Unit
            | TypeId::ListI64
            | TypeId::Bytes
            | TypeId::String
            | TypeId::Vec4f32
            | TypeId::Vec4i64
            | TypeId::Vec8u8
            | TypeId::OptionI64
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionString
            | TypeId::ResultI64
            | TypeId::ResultF64
            | TypeId::ResultBool
            | TypeId::ResultString
            | TypeId::ResultBytes => true,
            TypeId::Struct(sid) | TypeId::OptionStruct(sid) | TypeId::ResultStruct(sid) => {
                if !visited_s.insert(sid) {
                    return false;
                }
                let ok = self.struct_defs.get(&sid).is_some_and(|fields| {
                    fields
                        .iter()
                        .all(|(_, fty)| self.is_native_type_rec(*fty, visited_s, visited_e))
                });
                visited_s.remove(&sid);
                ok
            }
            TypeId::Enum(eid) | TypeId::OptionEnum(eid) | TypeId::ResultEnum(eid) => {
                if !visited_e.insert(eid) {
                    return false;
                }
                let ok = self.enum_defs.get(&eid).is_some_and(|variants| {
                    variants.iter().all(|p| match p {
                        None => true,
                        Some(pty) => self.is_native_type_rec(*pty, visited_s, visited_e),
                    })
                });
                visited_e.remove(&eid);
                ok
            }
            _ => false,
        }
    }

    #[allow(dead_code)]
    pub(crate) fn is_native_fn(&self, f: &HirFn) -> bool {
        f.params.iter().all(|(_, ty)| self.is_native_type(*ty))
            && self.is_native_type(f.return_type)
    }

    pub(crate) fn struct_layout(&self, sid: StructId) -> Result<&StructLayout, WasmError> {
        self.structs.get(&sid).ok_or_else(|| {
            WasmError::Unsupported(format!(
                "layout de struct {:?} no disponible en nex-wasm",
                sid
            ))
        })
    }

    pub(crate) fn enum_layout(&self, eid: EnumId) -> Result<&EnumLayout, WasmError> {
        self.enums.get(&eid).ok_or_else(|| {
            WasmError::Unsupported(format!(
                "layout de enum {:?} no disponible en nex-wasm",
                eid
            ))
        })
    }

    pub(crate) fn option_layout(&self, ty: TypeId) -> Result<OptionLayout, WasmError> {
        let ty = unwrap_future_type(ty);
        let payload_ty = match ty {
            TypeId::OptionI64 => TypeId::I64,
            TypeId::OptionF64 => TypeId::F64,
            TypeId::OptionBool => TypeId::Bool,
            TypeId::OptionString => TypeId::String,
            TypeId::OptionStruct(sid) => TypeId::Struct(sid),
            TypeId::OptionEnum(eid) => TypeId::Enum(eid),
            other => {
                return Err(WasmError::Unsupported(format!(
                    "tipo '{}' no es Option nativo en nex-wasm",
                    other.display_name()
                )));
            }
        };
        let pl = self.type_layout(payload_ty)?;
        let payload_offset = align_up(1, pl.align);
        let align = pl.align.max(1);
        let size = align_up(payload_offset + pl.size, align);
        Ok(OptionLayout {
            payload_ty,
            payload_offset,
            payload_size: pl.size,
            payload_align: pl.align,
            size,
            align,
        })
    }

    pub(crate) fn result_layout(&self, ty: TypeId) -> Result<ResultLayout, WasmError> {
        let ty = unwrap_future_type(ty);
        let ok_ty = match ty {
            TypeId::ResultI64 => TypeId::I64,
            TypeId::ResultF64 => TypeId::F64,
            TypeId::ResultBool => TypeId::Bool,
            TypeId::ResultString => TypeId::String,
            TypeId::ResultBytes => TypeId::Bytes,
            TypeId::ResultStruct(sid) => TypeId::Struct(sid),
            TypeId::ResultEnum(eid) => TypeId::Enum(eid),
            other => {
                return Err(WasmError::Unsupported(format!(
                    "tipo '{}' no es Result nativo en nex-wasm",
                    other.display_name()
                )));
            }
        };
        let pl = self.type_layout(ok_ty)?;
        let align = pl.align.max(4);
        let payload_offset = align_up(1, align);
        let payload_size = pl.size.max(4);
        let size = align_up(payload_offset + payload_size, align);
        Ok(ResultLayout {
            ok_ty,
            payload_offset,
            ok_size: pl.size,
            ok_align: pl.align,
            size,
            align,
        })
    }

    pub(crate) fn type_layout(&self, ty: TypeId) -> Result<TypeLayout, WasmError> {
        let ty = unwrap_future_type(ty);
        if let Some(sl) = scalar_layout(ty) {
            return Ok(sl);
        }
        match ty {
            TypeId::Vec4f32 => Ok(TypeLayout {
                size: 16,
                align: 16,
            }),
            TypeId::Vec4i64 => Ok(TypeLayout {
                size: 32,
                align: 16,
            }),
            TypeId::Vec8u8 => Ok(TypeLayout {
                size: 16,
                align: 16,
            }),
            TypeId::Struct(sid) => {
                let s = self.struct_layout(sid)?;
                Ok(TypeLayout {
                    size: s.size,
                    align: s.align,
                })
            }
            TypeId::Enum(eid) => {
                let e = self.enum_layout(eid)?;
                Ok(TypeLayout {
                    size: e.size,
                    align: e.align,
                })
            }
            TypeId::OptionI64
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionString
            | TypeId::OptionStruct(_)
            | TypeId::OptionEnum(_) => {
                let o = self.option_layout(ty)?;
                Ok(TypeLayout {
                    size: o.size,
                    align: o.align,
                })
            }
            TypeId::ResultI64
            | TypeId::ResultF64
            | TypeId::ResultBool
            | TypeId::ResultString
            | TypeId::ResultBytes
            | TypeId::ResultStruct(_)
            | TypeId::ResultEnum(_) => {
                let r = self.result_layout(ty)?;
                Ok(TypeLayout {
                    size: r.size,
                    align: r.align,
                })
            }
            other => Err(WasmError::Unsupported(format!(
                "tipo '{}' aún no soportado en emisión directa Wasm",
                other.display_name()
            ))),
        }
    }

    fn compute_type_rec(
        &mut self,
        ty: TypeId,
        visited_s: &mut HashSet<StructId>,
        visited_e: &mut HashSet<EnumId>,
    ) -> Option<TypeLayout> {
        let ty = unwrap_future_type(ty);
        if let Some(sl) = scalar_layout(ty) {
            return Some(sl);
        }
        match ty {
            TypeId::Vec4f32 => Some(TypeLayout {
                size: 16,
                align: 16,
            }),
            TypeId::Vec4i64 => Some(TypeLayout {
                size: 32,
                align: 16,
            }),
            TypeId::Vec8u8 => Some(TypeLayout {
                size: 16,
                align: 16,
            }),
            TypeId::Struct(sid) => {
                let s = self.compute_struct(sid, visited_s, visited_e)?;
                Some(TypeLayout {
                    size: s.size,
                    align: s.align,
                })
            }
            TypeId::Enum(eid) => {
                let e = self.compute_enum(eid, visited_s, visited_e)?;
                Some(TypeLayout {
                    size: e.size,
                    align: e.align,
                })
            }
            TypeId::OptionI64
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionString
            | TypeId::OptionStruct(_)
            | TypeId::OptionEnum(_) => {
                let pty = match ty {
                    TypeId::OptionI64 => TypeId::I64,
                    TypeId::OptionF64 => TypeId::F64,
                    TypeId::OptionBool => TypeId::Bool,
                    TypeId::OptionString => TypeId::String,
                    TypeId::OptionStruct(sid) => TypeId::Struct(sid),
                    TypeId::OptionEnum(eid) => TypeId::Enum(eid),
                    _ => return None,
                };
                let pl = self.compute_type_rec(pty, visited_s, visited_e)?;
                let payload_offset = align_up(1, pl.align);
                let align = pl.align.max(1);
                let size = align_up(payload_offset + pl.size, align);
                Some(TypeLayout { size, align })
            }
            TypeId::ResultI64
            | TypeId::ResultF64
            | TypeId::ResultBool
            | TypeId::ResultString
            | TypeId::ResultBytes
            | TypeId::ResultStruct(_)
            | TypeId::ResultEnum(_) => {
                let ok_ty = match ty {
                    TypeId::ResultI64 => TypeId::I64,
                    TypeId::ResultF64 => TypeId::F64,
                    TypeId::ResultBool => TypeId::Bool,
                    TypeId::ResultString => TypeId::String,
                    TypeId::ResultBytes => TypeId::Bytes,
                    TypeId::ResultStruct(sid) => TypeId::Struct(sid),
                    TypeId::ResultEnum(eid) => TypeId::Enum(eid),
                    _ => return None,
                };
                let pl = self.compute_type_rec(ok_ty, visited_s, visited_e)?;
                let align = pl.align.max(4);
                let payload_offset = align_up(1, align);
                let payload_size = pl.size.max(4);
                let size = align_up(payload_offset + payload_size, align);
                Some(TypeLayout { size, align })
            }
            _ => None,
        }
    }

    fn compute_struct(
        &mut self,
        sid: StructId,
        visited_s: &mut HashSet<StructId>,
        visited_e: &mut HashSet<EnumId>,
    ) -> Option<StructLayout> {
        if let Some(cached) = self.structs.get(&sid) {
            return Some(cached.clone());
        }
        if !visited_s.insert(sid) {
            return None;
        }
        let defs = self.struct_defs.get(&sid)?.clone();
        let mut fields = Vec::with_capacity(defs.len());
        let mut cursor = 0u32;
        let mut max_align = 1u32;
        for (fname, fty) in defs {
            let Some(fl) = self.compute_type_rec(fty, visited_s, visited_e) else {
                visited_s.remove(&sid);
                return None;
            };
            cursor = align_up(cursor, fl.align);
            let offset = cursor;
            cursor += fl.size;
            if fl.align > max_align {
                max_align = fl.align;
            }
            fields.push(FieldLayout {
                name: fname,
                ty: fty,
                offset,
                size: fl.size,
            });
        }
        visited_s.remove(&sid);
        let size = align_up(cursor, max_align);
        let layout = StructLayout {
            fields,
            size,
            align: max_align,
        };
        self.structs.insert(sid, layout.clone());
        Some(layout)
    }

    fn compute_enum(
        &mut self,
        eid: EnumId,
        visited_s: &mut HashSet<StructId>,
        visited_e: &mut HashSet<EnumId>,
    ) -> Option<EnumLayout> {
        if let Some(cached) = self.enums.get(&eid) {
            return Some(cached.clone());
        }
        if !visited_e.insert(eid) {
            return None;
        }
        let variants = self.enum_defs.get(&eid)?.clone();
        let mut max_payload_size = 0u32;
        let mut max_payload_align = 1u32;
        for pty in variants.iter().flatten() {
            let Some(pl) = self.compute_type_rec(*pty, visited_s, visited_e) else {
                visited_e.remove(&eid);
                return None;
            };
            if pl.size > max_payload_size {
                max_payload_size = pl.size;
            }
            if pl.align > max_payload_align {
                max_payload_align = pl.align;
            }
        }
        visited_e.remove(&eid);
        let payload_offset = align_up(4, max_payload_align);
        let align = max_payload_align.max(4);
        let size = align_up(payload_offset + max_payload_size, align);
        let layout = EnumLayout {
            payload_offset,
            variants,
            size,
            align,
        };
        self.enums.insert(eid, layout.clone());
        Some(layout)
    }
}

pub(crate) fn fn_needs_memory(func: &HirFn) -> bool {
    if func.param_inouts.iter().any(|&b| b) {
        return true;
    }
    if is_aggregate_type(func.return_type) {
        return true;
    }
    if func.params.iter().any(|(_, ty)| is_aggregate_type(*ty)) {
        return true;
    }
    for req in &func.requires {
        if expr_needs_memory(req) {
            return true;
        }
    }
    for ens in &func.ensures {
        if expr_needs_memory(ens) {
            return true;
        }
    }
    stmts_need_memory(&func.body)
}

fn stmts_need_memory(stmts: &[HirStmt]) -> bool {
    for stmt in stmts {
        match &stmt.kind {
            HirStmtKind::Let { ty, expr, .. } => {
                if is_aggregate_type(*ty) || expr_needs_memory(expr) {
                    return true;
                }
            }
            HirStmtKind::Assign { expr, .. }
            | HirStmtKind::Print(expr)
            | HirStmtKind::Assert(expr)
            | HirStmtKind::Expr(expr) => {
                if expr_needs_memory(expr) {
                    return true;
                }
            }
            HirStmtKind::FieldAssign { .. } => return true,
            HirStmtKind::IndexAssign { index, expr, .. } => {
                if expr_needs_memory(index) || expr_needs_memory(expr) {
                    return true;
                }
            }
            HirStmtKind::AssertEq { left, right } => {
                if is_aggregate_type(left.ty)
                    || is_aggregate_type(right.ty)
                    || expr_needs_memory(left)
                    || expr_needs_memory(right)
                {
                    return true;
                }
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                if expr_needs_memory(cond)
                    || stmts_need_memory(then_stmts)
                    || stmts_need_memory(else_stmts)
                {
                    return true;
                }
            }
            HirStmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                if expr_needs_memory(cond)
                    || invariants.iter().any(expr_needs_memory)
                    || decreases.as_ref().is_some_and(expr_needs_memory)
                    || stmts_need_memory(body)
                {
                    return true;
                }
            }
            HirStmtKind::For { iter, body, .. } => {
                if expr_needs_memory(iter) || stmts_need_memory(body) {
                    return true;
                }
            }
            HirStmtKind::ForRange {
                start, end, body, ..
            } => {
                if expr_needs_memory(start) || expr_needs_memory(end) || stmts_need_memory(body) {
                    return true;
                }
            }
            HirStmtKind::Match { scrutinee, arms } => {
                if is_aggregate_type(scrutinee.ty) || expr_needs_memory(scrutinee) {
                    return true;
                }
                for arm in arms {
                    if arm.guard.as_ref().is_some_and(|g| expr_needs_memory(g))
                        || stmts_need_memory(&arm.body)
                    {
                        return true;
                    }
                }
            }
            HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => {
                if stmts_need_memory(body) {
                    return true;
                }
            }
            HirStmtKind::Return(Some(e)) => {
                if expr_needs_memory(e) {
                    return true;
                }
            }
            HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => {}
        }
    }
    false
}

fn expr_needs_memory(expr: &HirExpr) -> bool {
    if is_aggregate_type(expr.ty) {
        return true;
    }
    match &expr.kind {
        HirExprKind::StructInit { .. }
        | HirExprKind::FieldAccess { .. }
        | HirExprKind::Some(_)
        | HirExprKind::NoneLit
        | HirExprKind::Ok(_)
        | HirExprKind::Err(_)
        | HirExprKind::Try(_)
        | HirExprKind::EnumVariant { .. }
        | HirExprKind::InoutVar(_) => true,
        HirExprKind::Call { args, .. } | HirExprKind::Builtin { args, .. } => {
            args.iter().any(expr_needs_memory)
        }
        HirExprKind::Unary { operand, .. }
        | HirExprKind::Len(operand)
        | HirExprKind::ToString(operand)
        | HirExprKind::DbGet(operand)
        | HirExprKind::HttpStatus(operand)
        | HirExprKind::Await(operand) => expr_needs_memory(operand),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => expr_needs_memory(left) || expr_needs_memory(right),
        HirExprKind::ListLit(elems) => elems.iter().any(expr_needs_memory),
        HirExprKind::MapLit(entries) => entries
            .iter()
            .any(|(k, v)| expr_needs_memory(k) || expr_needs_memory(v)),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_needs_memory(cond) || expr_needs_memory(then_expr) || expr_needs_memory(else_expr)
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            expr_needs_memory(scrutinee)
                || arms.iter().any(|arm| {
                    arm.guard.as_ref().is_some_and(|g| expr_needs_memory(g))
                        || expr_needs_memory(&arm.body)
                })
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            expr_needs_memory(list) || expr_needs_memory(body)
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => expr_needs_memory(list) || expr_needs_memory(init) || expr_needs_memory(body),
        _ => false,
    }
}

pub(crate) fn write_memarg(out: &mut Vec<u8>, offset: u32) {
    // align_log2 = 0 (byte-aligned): valid and trap-free in Wasm 1.0 MVP for all offsets.
    write_uleb128(out, 0);
    write_uleb128(out, u64::from(offset));
}

pub(crate) fn emit_mem_copy(out: &mut Vec<u8>, dst_ptr_loc: u32, src_ptr_loc: u32, size: u32) {
    if size == 0 {
        return;
    }
    // Guard against self-copy aliasing (`if dst != src { ... }`).
    out.push(0x20); // local.get dst
    write_uleb128(out, u64::from(dst_ptr_loc));
    out.push(0x20); // local.get src
    write_uleb128(out, u64::from(src_ptr_loc));
    out.push(0x47); // i32.ne
    out.push(0x04); // if (void)
    out.push(0x40);

    let mut off = 0u32;
    while off + 8 <= size {
        out.push(0x20); // local.get dst
        write_uleb128(out, u64::from(dst_ptr_loc));
        out.push(0x20); // local.get src
        write_uleb128(out, u64::from(src_ptr_loc));
        out.push(0x29); // i64.load
        write_memarg(out, off);
        out.push(0x37); // i64.store
        write_memarg(out, off);
        off += 8;
    }
    while off + 4 <= size {
        out.push(0x20); // local.get dst
        write_uleb128(out, u64::from(dst_ptr_loc));
        out.push(0x20); // local.get src
        write_uleb128(out, u64::from(src_ptr_loc));
        out.push(0x28); // i32.load
        write_memarg(out, off);
        out.push(0x36); // i32.store
        write_memarg(out, off);
        off += 4;
    }
    while off + 2 <= size {
        out.push(0x20); // local.get dst
        write_uleb128(out, u64::from(dst_ptr_loc));
        out.push(0x20); // local.get src
        write_uleb128(out, u64::from(src_ptr_loc));
        out.push(0x2F); // i32.load16_u
        write_memarg(out, off);
        out.push(0x3B); // i32.store16
        write_memarg(out, off);
        off += 2;
    }
    while off < size {
        out.push(0x20); // local.get dst
        write_uleb128(out, u64::from(dst_ptr_loc));
        out.push(0x20); // local.get src
        write_uleb128(out, u64::from(src_ptr_loc));
        out.push(0x2D); // i32.load8_u
        write_memarg(out, off);
        out.push(0x3A); // i32.store8
        write_memarg(out, off);
        off += 1;
    }

    out.push(0x0B); // end if
}

pub(crate) fn emit_load_scalar(
    emitter: &mut FnEmitter<'_>,
    base_ptr_loc: u32,
    offset: u32,
    ty: TypeId,
) -> Result<(), WasmError> {
    if ty == TypeId::Unit {
        return Ok(());
    }
    let op = match ty {
        TypeId::I8 => 0x2C,                // i32.load8_s
        TypeId::U8 | TypeId::Bool => 0x2D, // i32.load8_u
        TypeId::I16 => 0x2E,               // i32.load16_s
        TypeId::U16 => 0x2F,               // i32.load16_u
        TypeId::I32 | TypeId::U32 | TypeId::ListI64 | TypeId::Bytes | TypeId::String => 0x28, // i32.load
        TypeId::I64 | TypeId::U64 => 0x29, // i64.load
        TypeId::F32 => 0x2A,               // f32.load
        TypeId::F64 => 0x2B,               // f64.load
        other => {
            return Err(WasmError::Unsupported(format!(
                "carga escalar de tipo '{}' no soportada en nex-wasm",
                other.display_name()
            )));
        }
    };
    emitter.emit_local_get(base_ptr_loc);
    emitter.code.push(op);
    write_memarg(&mut emitter.code, offset);
    Ok(())
}

pub(crate) fn emit_store_scalar(
    emitter: &mut FnEmitter<'_>,
    base_ptr_loc: u32,
    offset: u32,
    val_loc: u32,
    ty: TypeId,
) -> Result<(), WasmError> {
    if ty == TypeId::Unit {
        return Ok(());
    }
    let op = match ty {
        TypeId::I8 | TypeId::U8 | TypeId::Bool => 0x3A, // i32.store8
        TypeId::I16 | TypeId::U16 => 0x3B,              // i32.store16
        TypeId::I32 | TypeId::U32 | TypeId::ListI64 | TypeId::Bytes | TypeId::String => 0x36, // i32.store
        TypeId::I64 | TypeId::U64 => 0x37, // i64.store
        TypeId::F32 => 0x38,               // f32.store
        TypeId::F64 => 0x39,               // f64.store
        other => {
            return Err(WasmError::Unsupported(format!(
                "escritura escalar de tipo '{}' no soportada en nex-wasm",
                other.display_name()
            )));
        }
    };
    emitter.emit_local_get(base_ptr_loc);
    emitter.emit_local_get(val_loc);
    emitter.code.push(op);
    write_memarg(&mut emitter.code, offset);
    Ok(())
}

pub(crate) fn emit_store_u8_const(
    emitter: &mut FnEmitter<'_>,
    base_ptr_loc: u32,
    offset: u32,
    v: u8,
) {
    emitter.emit_local_get(base_ptr_loc);
    emitter.code.push(0x41); // i32.const
    write_sleb128_i32(&mut emitter.code, i32::from(v));
    emitter.code.push(0x3A); // i32.store8
    write_memarg(&mut emitter.code, offset);
}

pub(crate) fn emit_store_u32_const(
    emitter: &mut FnEmitter<'_>,
    base_ptr_loc: u32,
    offset: u32,
    v: u32,
) {
    emitter.emit_local_get(base_ptr_loc);
    emitter.code.push(0x41); // i32.const
    write_sleb128_i32(&mut emitter.code, v as i32);
    emitter.code.push(0x36); // i32.store
    write_memarg(&mut emitter.code, offset);
}

fn emit_scalar_eq_vals(
    emitter: &mut FnEmitter<'_>,
    lhs_loc: u32,
    rhs_loc: u32,
    ty: TypeId,
) -> Result<(), WasmError> {
    if ty == TypeId::Unit {
        emitter.code.push(0x41); // i32.const 1
        emitter.code.push(0x01);
        return Ok(());
    }
    if is_heap_handle_type(ty) {
        let Some(hh) = emitter.heap else {
            return Err(WasmError::Unsupported(
                "runtime heap no inicializado para igualdad estructural".to_string(),
            ));
        };
        let fidx = if ty == TypeId::ListI64 {
            hh.idx.list_eq
        } else {
            hh.idx.bytes_eq
        };
        emitter.emit_local_get(lhs_loc);
        emitter.emit_local_get(rhs_loc);
        emitter.code.push(0x10); // call
        write_uleb128(&mut emitter.code, u64::from(fidx));
        return Ok(());
    }
    let op = match ty {
        TypeId::I64 | TypeId::U64 => 0x51, // i64.eq
        TypeId::I8
        | TypeId::U8
        | TypeId::I16
        | TypeId::U16
        | TypeId::I32
        | TypeId::U32
        | TypeId::Bool => 0x46, // i32.eq
        TypeId::F32 => 0x5B,               // f32.eq
        TypeId::F64 => 0x61,               // f64.eq
        other => {
            return Err(WasmError::Unsupported(format!(
                "comparación de igualdad para '{}' no soportada en nex-wasm",
                other.display_name()
            )));
        }
    };
    emitter.emit_local_get(lhs_loc);
    emitter.emit_local_get(rhs_loc);
    emitter.code.push(op);
    Ok(())
}

fn emit_field_eq_at(
    emitter: &mut FnEmitter<'_>,
    lhs_base: u32,
    rhs_base: u32,
    offset: u32,
    ty: TypeId,
) -> Result<(), WasmError> {
    if ty == TypeId::Unit {
        emitter.code.push(0x41); // i32.const 1
        emitter.code.push(0x01);
        return Ok(());
    }
    if is_aggregate_type(ty) {
        let flhs = emitter.alloc_local(WASM_I32);
        let frhs = emitter.alloc_local(WASM_I32);
        emitter.emit_ptr_add_into(lhs_base, offset, flhs);
        emitter.emit_ptr_add_into(rhs_base, offset, frhs);
        emit_agg_eq(emitter, flhs, frhs, ty)
    } else {
        let Some(wt) = crate::wasm_val_type(ty)? else {
            emitter.code.push(0x41); // i32.const 1
            emitter.code.push(0x01);
            return Ok(());
        };
        let flhs = emitter.alloc_local(wt);
        let frhs = emitter.alloc_local(wt);
        emit_load_scalar(emitter, lhs_base, offset, ty)?;
        emitter.emit_local_set(flhs);
        emit_load_scalar(emitter, rhs_base, offset, ty)?;
        emitter.emit_local_set(frhs);
        emit_scalar_eq_vals(emitter, flhs, frhs, ty)
    }
}

fn emit_struct_fields_eq(
    emitter: &mut FnEmitter<'_>,
    lhs_loc: u32,
    rhs_loc: u32,
    fields: &[(u32, TypeId)],
) -> Result<(), WasmError> {
    let Some(((first_off, first_ty), rest)) = fields.split_first() else {
        emitter.code.push(0x41); // i32.const 1
        emitter.code.push(0x01);
        return Ok(());
    };
    emit_field_eq_at(emitter, lhs_loc, rhs_loc, *first_off, *first_ty)?;
    if rest.is_empty() {
        return Ok(());
    }
    emitter.code.push(0x04); // if (result i32)
    emitter.code.push(WASM_I32);
    emitter.control_depth += 1;
    emit_struct_fields_eq(emitter, lhs_loc, rhs_loc, rest)?;
    emitter.code.push(0x05); // else
    emitter.code.push(0x41); // i32.const 0
    emitter.code.push(0x00);
    emitter.code.push(0x0B); // end
    emitter.control_depth -= 1;
    Ok(())
}

fn emit_enum_payloads_eq(
    emitter: &mut FnEmitter<'_>,
    tag_loc: u32,
    lhs_loc: u32,
    rhs_loc: u32,
    payload_offset: u32,
    variants: &[(u32, TypeId)],
) -> Result<(), WasmError> {
    let Some(((vidx, pty), rest)) = variants.split_first() else {
        // Unit variant with matching tags -> equal.
        emitter.code.push(0x41); // i32.const 1
        emitter.code.push(0x01);
        return Ok(());
    };
    emitter.emit_local_get(tag_loc);
    emitter.code.push(0x41); // i32.const
    write_sleb128_i32(&mut emitter.code, *vidx as i32);
    emitter.code.push(0x46); // i32.eq
    emitter.code.push(0x04); // if (result i32)
    emitter.code.push(WASM_I32);
    emitter.control_depth += 1;
    emit_field_eq_at(emitter, lhs_loc, rhs_loc, payload_offset, *pty)?;
    emitter.code.push(0x05); // else
    emit_enum_payloads_eq(emitter, tag_loc, lhs_loc, rhs_loc, payload_offset, rest)?;
    emitter.code.push(0x0B); // end
    emitter.control_depth -= 1;
    Ok(())
}

/// Emits structural equality comparison leaving exactly one `i32` (`0` or `1`) on the stack.
/// Never uses raw `memcmp`: compares field-by-field and uses IEEE-754 `f32.eq`/`f64.eq` for floats.
#[inline(never)]
pub(crate) fn emit_agg_eq(
    emitter: &mut FnEmitter<'_>,
    lhs_loc: u32,
    rhs_loc: u32,
    ty: TypeId,
) -> Result<(), WasmError> {
    let ty = unwrap_future_type(ty);
    if !is_aggregate_type(ty) {
        return emit_scalar_eq_vals(emitter, lhs_loc, rhs_loc, ty);
    }
    match ty {
        TypeId::Vec4f32 => {
            emit_vec4f32_eq(emitter, lhs_loc, rhs_loc);
            Ok(())
        }
        TypeId::Vec4i64 => {
            emit_vec4i64_eq(emitter, lhs_loc, rhs_loc);
            Ok(())
        }
        TypeId::Vec8u8 => {
            emit_vec8u8_eq(emitter, lhs_loc, rhs_loc);
            Ok(())
        }
        TypeId::Struct(sid) => {
            let fields: Vec<(u32, TypeId)> = emitter
                .layouts
                .struct_layout(sid)?
                .fields
                .iter()
                .filter(|f| f.ty != TypeId::Unit)
                .map(|f| (f.offset, f.ty))
                .collect();
            emit_struct_fields_eq(emitter, lhs_loc, rhs_loc, &fields)
        }
        TypeId::OptionI64
        | TypeId::OptionF64
        | TypeId::OptionBool
        | TypeId::OptionString
        | TypeId::OptionStruct(_)
        | TypeId::OptionEnum(_) => {
            let opt = emitter.layouts.option_layout(ty)?;
            let tag_l = emitter.alloc_local(WASM_I32);
            let tag_r = emitter.alloc_local(WASM_I32);
            emitter.emit_local_get(lhs_loc);
            emitter.code.push(0x2D); // i32.load8_u
            write_memarg(&mut emitter.code, 0);
            emitter.emit_local_set(tag_l);
            emitter.emit_local_get(rhs_loc);
            emitter.code.push(0x2D); // i32.load8_u
            write_memarg(&mut emitter.code, 0);
            emitter.emit_local_set(tag_r);

            emitter.emit_local_get(tag_l);
            emitter.emit_local_get(tag_r);
            emitter.code.push(0x46); // i32.eq
            emitter.code.push(0x04); // if (result i32)
            emitter.code.push(WASM_I32);
            emitter.control_depth += 1;

            emitter.emit_local_get(tag_l);
            emitter.code.push(0x41); // i32.const 1
            emitter.code.push(0x01);
            emitter.code.push(0x46); // i32.eq
            emitter.code.push(0x04); // if (result i32)
            emitter.code.push(WASM_I32);
            emitter.control_depth += 1;
            emit_field_eq_at(
                emitter,
                lhs_loc,
                rhs_loc,
                opt.payload_offset,
                opt.payload_ty,
            )?;
            emitter.code.push(0x05); // else (both None)
            emitter.code.push(0x41); // i32.const 1
            emitter.code.push(0x01);
            emitter.code.push(0x0B); // end inner if
            emitter.control_depth -= 1;

            emitter.code.push(0x05); // else (tags differ)
            emitter.code.push(0x41); // i32.const 0
            emitter.code.push(0x00);
            emitter.code.push(0x0B); // end outer if
            emitter.control_depth -= 1;
            Ok(())
        }
        TypeId::ResultI64
        | TypeId::ResultF64
        | TypeId::ResultBool
        | TypeId::ResultString
        | TypeId::ResultBytes
        | TypeId::ResultStruct(_)
        | TypeId::ResultEnum(_) => {
            let rl = emitter.layouts.result_layout(ty)?;
            let tag_l = emitter.alloc_local(WASM_I32);
            let tag_r = emitter.alloc_local(WASM_I32);
            emitter.emit_local_get(lhs_loc);
            emitter.code.push(0x2D); // i32.load8_u
            write_memarg(&mut emitter.code, 0);
            emitter.emit_local_set(tag_l);
            emitter.emit_local_get(rhs_loc);
            emitter.code.push(0x2D); // i32.load8_u
            write_memarg(&mut emitter.code, 0);
            emitter.emit_local_set(tag_r);

            emitter.emit_local_get(tag_l);
            emitter.emit_local_get(tag_r);
            emitter.code.push(0x46); // i32.eq
            emitter.code.push(0x04); // if (result i32)
            emitter.code.push(WASM_I32);
            emitter.control_depth += 1;

            emitter.emit_local_get(tag_l);
            emitter.code.push(0x45); // i32.eqz (tag == 0 => Ok)
            emitter.code.push(0x04); // if (result i32)
            emitter.code.push(WASM_I32);
            emitter.control_depth += 1;
            emit_field_eq_at(emitter, lhs_loc, rhs_loc, rl.payload_offset, rl.ok_ty)?;
            emitter.code.push(0x05); // else (both Err)
            emit_field_eq_at(emitter, lhs_loc, rhs_loc, rl.payload_offset, TypeId::String)?;
            emitter.code.push(0x0B); // end inner if
            emitter.control_depth -= 1;

            emitter.code.push(0x05); // else (tags differ)
            emitter.code.push(0x41); // i32.const 0
            emitter.code.push(0x00);
            emitter.code.push(0x0B); // end outer if
            emitter.control_depth -= 1;
            Ok(())
        }
        TypeId::Enum(eid) => {
            let en = emitter.layouts.enum_layout(eid)?;
            let payload_offset = en.payload_offset;
            let payload_variants: Vec<(u32, TypeId)> = en
                .variants
                .iter()
                .enumerate()
                .filter_map(|(idx, p)| {
                    p.and_then(|pty| {
                        if pty == TypeId::Unit {
                            None
                        } else {
                            Some((idx as u32, pty))
                        }
                    })
                })
                .collect();
            let tag_l = emitter.alloc_local(WASM_I32);
            let tag_r = emitter.alloc_local(WASM_I32);
            emitter.emit_local_get(lhs_loc);
            emitter.code.push(0x28); // i32.load
            write_memarg(&mut emitter.code, 0);
            emitter.emit_local_set(tag_l);
            emitter.emit_local_get(rhs_loc);
            emitter.code.push(0x28); // i32.load
            write_memarg(&mut emitter.code, 0);
            emitter.emit_local_set(tag_r);

            emitter.emit_local_get(tag_l);
            emitter.emit_local_get(tag_r);
            emitter.code.push(0x46); // i32.eq
            if payload_variants.is_empty() {
                return Ok(());
            }
            emitter.code.push(0x04); // if (result i32)
            emitter.code.push(WASM_I32);
            emitter.control_depth += 1;
            emit_enum_payloads_eq(
                emitter,
                tag_l,
                lhs_loc,
                rhs_loc,
                payload_offset,
                &payload_variants,
            )?;
            emitter.code.push(0x05); // else (tags differ)
            emitter.code.push(0x41); // i32.const 0
            emitter.code.push(0x00);
            emitter.code.push(0x0B); // end
            emitter.control_depth -= 1;
            Ok(())
        }
        other => Err(WasmError::Unsupported(format!(
            "igualdad estructural de tipo '{}' no soportada en nex-wasm",
            other.display_name()
        ))),
    }
}

fn emit_sub_loc_at(
    emitter: &mut FnEmitter<'_>,
    base_ptr_loc: u32,
    offset: u32,
    ty: TypeId,
) -> Result<u32, WasmError> {
    if is_aggregate_type(ty) {
        let ptr_loc = emitter.alloc_local(WASM_I32);
        emitter.emit_ptr_add_into(base_ptr_loc, offset, ptr_loc);
        Ok(ptr_loc)
    } else {
        let Some(wt) = crate::wasm_val_type(ty)? else {
            return Ok(0);
        };
        let val_loc = emitter.alloc_local(wt);
        emit_load_scalar(emitter, base_ptr_loc, offset, ty)?;
        emitter.emit_local_set(val_loc);
        Ok(val_loc)
    }
}

fn emit_field_patterns_and(
    emitter: &mut FnEmitter<'_>,
    sc_loc: u32,
    fields: &[(u32, TypeId, &HirPattern)],
) -> Result<(), WasmError> {
    let Some(((off, fty, pat), rest)) = fields.split_first() else {
        emitter.code.push(0x41); // i32.const 1
        emitter.code.push(0x01);
        return Ok(());
    };
    let elem_loc = emit_sub_loc_at(emitter, sc_loc, *off, *fty)?;
    emit_pattern_match(emitter, elem_loc, pat, *fty)?;
    if rest.is_empty() {
        return Ok(());
    }
    emitter.code.push(0x04); // if (result i32)
    emitter.code.push(WASM_I32);
    emitter.control_depth += 1;
    emit_field_patterns_and(emitter, sc_loc, rest)?;
    emitter.code.push(0x05); // else
    emitter.code.push(0x41); // i32.const 0
    emitter.code.push(0x00);
    emitter.code.push(0x0B); // end
    emitter.control_depth -= 1;
    Ok(())
}

fn emit_or_patterns(
    emitter: &mut FnEmitter<'_>,
    sc_loc: u32,
    alts: &[HirPattern],
    sc_ty: TypeId,
) -> Result<(), WasmError> {
    let Some((first, rest)) = alts.split_first() else {
        emitter.code.push(0x41); // i32.const 0
        emitter.code.push(0x00);
        return Ok(());
    };
    emit_pattern_match(emitter, sc_loc, first, sc_ty)?;
    if rest.is_empty() {
        return Ok(());
    }
    emitter.code.push(0x04); // if (result i32)
    emitter.code.push(WASM_I32);
    emitter.control_depth += 1;
    emitter.code.push(0x41); // i32.const 1
    emitter.code.push(0x01);
    emitter.code.push(0x05); // else
    emit_or_patterns(emitter, sc_loc, rest, sc_ty)?;
    emitter.code.push(0x0B); // end
    emitter.control_depth -= 1;
    Ok(())
}

/// Emits Wasm 1.0 MVP matching code for any non-`Result` pattern, leaving exactly one `i32`
/// (`0` or `1`) on the operand stack.
///
/// For aggregate `sc_ty`, `sc_loc` must be a `WASM_I32` local holding the scrutinee address.
/// For scalar `sc_ty`, `sc_loc` must hold the scalar value itself.
/// Payloads are NEVER read unless the discriminant tag matches.
#[inline(never)]
pub(crate) fn emit_pattern_match(
    emitter: &mut FnEmitter<'_>,
    sc_loc: u32,
    pat: &HirPattern,
    sc_ty: TypeId,
) -> Result<(), WasmError> {
    match pat {
        HirPattern::Wildcard => {
            emitter.code.push(0x41); // i32.const 1
            emitter.code.push(0x01);
            Ok(())
        }
        HirPattern::Bind(sid) => {
            if sc_ty == TypeId::Unit {
                emitter.code.push(0x41); // i32.const 1
                emitter.code.push(0x01);
                return Ok(());
            }
            if is_aggregate_type(sc_ty) {
                let tl = emitter.layouts.type_layout(sc_ty)?;
                let dst_loc = if let Some(&existing) = emitter.locals.get(sid) {
                    existing
                } else {
                    let loc = emitter.alloc_slot_ptr_local(tl.size, tl.align);
                    emitter.locals.insert(*sid, loc);
                    loc
                };
                emit_mem_copy(&mut emitter.code, dst_loc, sc_loc, tl.size);
            } else {
                let Some(wt) = crate::wasm_val_type(sc_ty)? else {
                    emitter.code.push(0x41); // i32.const 1
                    emitter.code.push(0x01);
                    return Ok(());
                };
                let dst_loc = if let Some(&existing) = emitter.locals.get(sid) {
                    existing
                } else {
                    let loc = emitter.alloc_local(wt);
                    emitter.locals.insert(*sid, loc);
                    loc
                };
                emitter.emit_local_get(sc_loc);
                emitter.emit_local_set(dst_loc);
            }
            emitter.code.push(0x41); // i32.const 1
            emitter.code.push(0x01);
            Ok(())
        }
        HirPattern::Bool(true) if sc_ty == TypeId::Bool => {
            emitter.emit_local_get(sc_loc);
            Ok(())
        }
        HirPattern::Bool(false) if sc_ty == TypeId::Bool => {
            emitter.emit_local_get(sc_loc);
            emitter.code.push(0x45); // i32.eqz
            Ok(())
        }
        HirPattern::Int(k) if sc_ty.is_int() => match sc_ty {
            TypeId::I8 | TypeId::I16 | TypeId::I32 => {
                emitter.emit_local_get(sc_loc);
                emitter.code.push(0x41); // i32.const
                write_sleb128_i32(&mut emitter.code, *k as i32);
                emitter.code.push(0x46); // i32.eq
                Ok(())
            }
            TypeId::U8 | TypeId::U16 | TypeId::U32 => {
                let max = match sc_ty {
                    TypeId::U8 => i64::from(u8::MAX),
                    TypeId::U16 => i64::from(u16::MAX),
                    _ => i64::from(u32::MAX),
                };
                if *k < 0 || *k > max {
                    emitter.code.push(0x41); // i32.const 0
                    emitter.code.push(0x00);
                } else {
                    emitter.emit_local_get(sc_loc);
                    emitter.code.push(0x41); // i32.const
                    write_sleb128_i32(&mut emitter.code, (*k as u32) as i32);
                    emitter.code.push(0x46); // i32.eq
                }
                Ok(())
            }
            TypeId::I64 => {
                emitter.emit_local_get(sc_loc);
                emitter.code.push(0x42); // i64.const
                write_sleb128_i64(&mut emitter.code, *k);
                emitter.code.push(0x51); // i64.eq
                Ok(())
            }
            TypeId::U64 => {
                if *k < 0 {
                    emitter.code.push(0x41); // i32.const 0
                    emitter.code.push(0x00);
                } else {
                    emitter.emit_local_get(sc_loc);
                    emitter.code.push(0x42); // i64.const
                    write_sleb128_i64(&mut emitter.code, *k);
                    emitter.code.push(0x51); // i64.eq
                }
                Ok(())
            }
            _ => Err(WasmError::Unsupported(
                "patrón entero no soportado en nex-wasm".to_string(),
            )),
        },
        HirPattern::IntRange(lo, hi) if sc_ty.is_int() => match sc_ty {
            TypeId::I8 | TypeId::I16 | TypeId::I32 => {
                emitter.emit_local_get(sc_loc);
                emitter.code.push(0x41); // i32.const
                write_sleb128_i32(&mut emitter.code, *lo as i32);
                emitter.code.push(0x4E); // i32.ge_s
                emitter.emit_local_get(sc_loc);
                emitter.code.push(0x41); // i32.const
                write_sleb128_i32(&mut emitter.code, *hi as i32);
                emitter.code.push(0x4C); // i32.le_s
                emitter.code.push(0x71); // i32.and
                Ok(())
            }
            TypeId::U8 | TypeId::U16 | TypeId::U32 => {
                let max = match sc_ty {
                    TypeId::U8 => i64::from(u8::MAX),
                    TypeId::U16 => i64::from(u16::MAX),
                    _ => i64::from(u32::MAX),
                };
                if *hi < 0 || *lo > max || *lo > *hi {
                    emitter.code.push(0x41); // i32.const 0
                    emitter.code.push(0x00);
                } else {
                    let lo_u = (*lo).max(0) as u32 as i32;
                    let hi_u = (*hi).min(max) as u32 as i32;
                    emitter.emit_local_get(sc_loc);
                    emitter.code.push(0x41); // i32.const
                    write_sleb128_i32(&mut emitter.code, lo_u);
                    emitter.code.push(0x4F); // i32.ge_u
                    emitter.emit_local_get(sc_loc);
                    emitter.code.push(0x41); // i32.const
                    write_sleb128_i32(&mut emitter.code, hi_u);
                    emitter.code.push(0x4D); // i32.le_u
                    emitter.code.push(0x71); // i32.and
                }
                Ok(())
            }
            TypeId::I64 => {
                emitter.emit_local_get(sc_loc);
                emitter.code.push(0x42); // i64.const
                write_sleb128_i64(&mut emitter.code, *lo);
                emitter.code.push(0x59); // i64.ge_s
                emitter.emit_local_get(sc_loc);
                emitter.code.push(0x42); // i64.const
                write_sleb128_i64(&mut emitter.code, *hi);
                emitter.code.push(0x57); // i64.le_s
                emitter.code.push(0x71); // i32.and
                Ok(())
            }
            TypeId::U64 => {
                if *hi < 0 || *lo > *hi {
                    emitter.code.push(0x41); // i32.const 0
                    emitter.code.push(0x00);
                } else {
                    let lo_u = (*lo).max(0);
                    emitter.emit_local_get(sc_loc);
                    emitter.code.push(0x42); // i64.const
                    write_sleb128_i64(&mut emitter.code, lo_u);
                    emitter.code.push(0x5A); // i64.ge_u
                    emitter.emit_local_get(sc_loc);
                    emitter.code.push(0x42); // i64.const
                    write_sleb128_i64(&mut emitter.code, *hi);
                    emitter.code.push(0x58); // i64.le_u
                    emitter.code.push(0x71); // i32.and
                }
                Ok(())
            }
            _ => Err(WasmError::Unsupported(
                "rango entero en patrón match no soportado en nex-wasm".to_string(),
            )),
        },
        HirPattern::None => {
            let _ = emitter.layouts.option_layout(sc_ty)?;
            emitter.emit_local_get(sc_loc);
            emitter.code.push(0x2D); // i32.load8_u
            write_memarg(&mut emitter.code, 0);
            emitter.code.push(0x45); // i32.eqz
            Ok(())
        }
        HirPattern::Some(inner) => {
            let opt = emitter.layouts.option_layout(sc_ty)?;
            emitter.emit_local_get(sc_loc);
            emitter.code.push(0x2D); // i32.load8_u
            write_memarg(&mut emitter.code, 0);
            emitter.code.push(0x41); // i32.const 1
            emitter.code.push(0x01);
            emitter.code.push(0x46); // i32.eq
            if matches!(inner.as_ref(), HirPattern::Wildcard) {
                return Ok(());
            }
            emitter.code.push(0x04); // if (result i32)
            emitter.code.push(WASM_I32);
            emitter.control_depth += 1;
            let inner_loc = emit_sub_loc_at(emitter, sc_loc, opt.payload_offset, opt.payload_ty)?;
            emit_pattern_match(emitter, inner_loc, inner, opt.payload_ty)?;
            emitter.code.push(0x05); // else
            emitter.code.push(0x41); // i32.const 0
            emitter.code.push(0x00);
            emitter.code.push(0x0B); // end
            emitter.control_depth -= 1;
            Ok(())
        }
        HirPattern::EnumVariant {
            enum_id,
            variant_idx,
            bind,
        } => {
            if sc_ty != TypeId::Enum(*enum_id) {
                return Err(WasmError::Unsupported(
                    "patrón EnumVariant no coincide con tipo scrutinee".to_string(),
                ));
            }
            let (payload_offset, payload_ty) = {
                let en = emitter.layouts.enum_layout(*enum_id)?;
                let pty = en.variants.get(*variant_idx as usize).copied().flatten();
                (en.payload_offset, pty)
            };
            emitter.emit_local_get(sc_loc);
            emitter.code.push(0x28); // i32.load
            write_memarg(&mut emitter.code, 0);
            emitter.code.push(0x41); // i32.const
            write_sleb128_i32(&mut emitter.code, *variant_idx as i32);
            emitter.code.push(0x46); // i32.eq
            let Some(inner) = bind else {
                return Ok(());
            };
            if matches!(inner.as_ref(), HirPattern::Wildcard) {
                return Ok(());
            }
            let Some(pty) = payload_ty else {
                return Err(WasmError::Unsupported(
                    "variante unitaria no admite patrón de payload".to_string(),
                ));
            };
            emitter.code.push(0x04); // if (result i32)
            emitter.code.push(WASM_I32);
            emitter.control_depth += 1;
            let inner_loc = emit_sub_loc_at(emitter, sc_loc, payload_offset, pty)?;
            emit_pattern_match(emitter, inner_loc, inner, pty)?;
            emitter.code.push(0x05); // else
            emitter.code.push(0x41); // i32.const 0
            emitter.code.push(0x00);
            emitter.code.push(0x0B); // end
            emitter.control_depth -= 1;
            Ok(())
        }
        HirPattern::Tuple { struct_id, elems } => {
            if sc_ty != TypeId::Struct(*struct_id) {
                return Err(WasmError::Unsupported(
                    "patrón Tuple no coincide con tipo scrutinee".to_string(),
                ));
            }
            let st = emitter.layouts.struct_layout(*struct_id)?;
            if elems.len() != st.fields.len() {
                return Err(WasmError::Unsupported(
                    "aridad de patrón Tuple no coincide con struct".to_string(),
                ));
            }
            let field_pats: Vec<(u32, TypeId, &HirPattern)> = st
                .fields
                .iter()
                .zip(elems.iter())
                .filter(|(_, p)| !matches!(p, HirPattern::Wildcard))
                .map(|(f, p)| (f.offset, f.ty, p))
                .collect();
            emit_field_patterns_and(emitter, sc_loc, &field_pats)
        }
        HirPattern::Struct {
            struct_id, fields, ..
        } => {
            if sc_ty != TypeId::Struct(*struct_id) {
                return Err(WasmError::Unsupported(
                    "patrón Struct no coincide con tipo scrutinee".to_string(),
                ));
            }
            let st = emitter.layouts.struct_layout(*struct_id)?;
            let mut field_pats: Vec<(u32, TypeId, &HirPattern)> = Vec::with_capacity(fields.len());
            for (fname, fidx, fpat) in fields {
                if matches!(fpat, HirPattern::Wildcard) {
                    continue;
                }
                let fl = st
                    .fields
                    .get(*fidx)
                    .or_else(|| st.fields.iter().find(|f| f.name == *fname))
                    .ok_or_else(|| {
                        WasmError::Unsupported(format!(
                            "campo '{fname}' no encontrado en patrón struct"
                        ))
                    })?;
                field_pats.push((fl.offset, fl.ty, fpat));
            }
            emit_field_patterns_and(emitter, sc_loc, &field_pats)
        }
        HirPattern::Or(alts) => emit_or_patterns(emitter, sc_loc, alts, sc_ty),
        HirPattern::Bool(_) | HirPattern::Int(_) | HirPattern::IntRange(_, _) => {
            Err(WasmError::Unsupported(format!(
                "patrón literal no coincide con tipo scrutinee '{}'",
                sc_ty.display_name()
            )))
        }
        HirPattern::Ok(inner) => {
            let rl = emitter.layouts.result_layout(sc_ty)?;
            emitter.emit_local_get(sc_loc);
            emitter.code.push(0x2D); // i32.load8_u
            write_memarg(&mut emitter.code, 0);
            emitter.code.push(0x45); // i32.eqz (tag == 0)
            if matches!(inner.as_ref(), HirPattern::Wildcard) {
                return Ok(());
            }
            emitter.code.push(0x04); // if (result i32)
            emitter.code.push(WASM_I32);
            emitter.control_depth += 1;
            let inner_loc = emit_sub_loc_at(emitter, sc_loc, rl.payload_offset, rl.ok_ty)?;
            emit_pattern_match(emitter, inner_loc, inner, rl.ok_ty)?;
            emitter.code.push(0x05); // else
            emitter.code.push(0x41); // i32.const 0
            emitter.code.push(0x00);
            emitter.code.push(0x0B); // end
            emitter.control_depth -= 1;
            Ok(())
        }
        HirPattern::Err(inner) => {
            let rl = emitter.layouts.result_layout(sc_ty)?;
            emitter.emit_local_get(sc_loc);
            emitter.code.push(0x2D); // i32.load8_u
            write_memarg(&mut emitter.code, 0);
            emitter.code.push(0x41); // i32.const 1
            emitter.code.push(0x01);
            emitter.code.push(0x46); // i32.eq (tag == 1)
            if matches!(inner.as_ref(), HirPattern::Wildcard) {
                return Ok(());
            }
            emitter.code.push(0x04); // if (result i32)
            emitter.code.push(WASM_I32);
            emitter.control_depth += 1;
            let inner_loc = emit_sub_loc_at(emitter, sc_loc, rl.payload_offset, TypeId::String)?;
            emit_pattern_match(emitter, inner_loc, inner, TypeId::String)?;
            emitter.code.push(0x05); // else
            emitter.code.push(0x41); // i32.const 0
            emitter.code.push(0x00);
            emitter.code.push(0x0B); // end
            emitter.control_depth -= 1;
            Ok(())
        }
    }
}
