//! Native aggregate layout, copy, equality, pattern matching, and reachability helpers
//! for `nex-cranelift` (`struct`, tuples, `Option<T>`, unit and payload `enum`).

use std::collections::{HashMap, HashSet};

use cranelift_codegen::ir::condcodes::{FloatCC, IntCC};
use cranelift_codegen::ir::{
    types, InstBuilder, MemFlags, StackSlot, StackSlotData, StackSlotKind, Type, Value,
};
use cranelift_frontend::FunctionBuilder;
use nex_sema::{
    EnumId, FnId, HirExpr, HirExprKind, HirFn, HirPattern, HirProgram, HirStmt, HirStmtKind,
    StructId, TypeId,
};

use crate::runtime::{emit_heap_eq, is_heap_handle_type};
use crate::simd::{emit_vec4f32_eq, emit_vec4i64_eq, emit_vec8u8_eq, VEC4I64_LAYOUT};
use crate::{clif_type, masked_int_imm, ClifVal, CraneliftError, Lowerer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TypeLayout {
    pub(crate) size: u32,
    pub(crate) align: u32,
}

#[derive(Debug, Clone)]
pub(crate) struct StructLayout {
    pub(crate) layout: TypeLayout,
    pub(crate) fields: Vec<(String, u32, TypeId)>,
}

impl StructLayout {
    pub(crate) fn field_by_name(&self, name: &str) -> Option<(u32, TypeId)> {
        self.fields
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, off, ty)| (*off, *ty))
    }

    pub(crate) fn field_by_idx(&self, idx: usize) -> Option<(u32, TypeId)> {
        self.fields.get(idx).map(|(_, off, ty)| (*off, *ty))
    }
}

#[derive(Debug, Clone)]
pub(crate) struct EnumLayout {
    pub(crate) layout: TypeLayout,
    pub(crate) payload_offset: u32,
    pub(crate) variants: Vec<Option<TypeId>>,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct OptionLayout {
    pub(crate) layout: TypeLayout,
    pub(crate) payload_offset: u32,
    pub(crate) payload_ty: TypeId,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ResultLayout {
    pub(crate) layout: TypeLayout,
    pub(crate) payload_offset: u32,
    pub(crate) ok_ty: TypeId,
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

pub(crate) fn result_ok_type(ty: TypeId) -> Option<TypeId> {
    let ty = unwrap_future_type(ty);
    match ty {
        TypeId::ResultI64 => Some(TypeId::I64),
        TypeId::ResultF64 => Some(TypeId::F64),
        TypeId::ResultBool => Some(TypeId::Bool),
        TypeId::ResultString => Some(TypeId::String),
        TypeId::ResultBytes => Some(TypeId::Bytes),
        TypeId::ResultStruct(sid) => Some(TypeId::Struct(sid)),
        TypeId::ResultEnum(eid) => Some(TypeId::Enum(eid)),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub(crate) struct LayoutTable {
    structs: HashMap<StructId, StructLayout>,
    enums: HashMap<EnumId, EnumLayout>,
}

pub(crate) fn align_up(offset: u32, align: u32) -> u32 {
    if align <= 1 {
        return offset;
    }
    let rem = offset % align;
    if rem == 0 {
        offset
    } else {
        offset.saturating_add(align - rem)
    }
}

pub(crate) fn align_shift(align: u32) -> u8 {
    match align {
        0 | 1 => 0,
        2 => 1,
        4 => 2,
        8 => 3,
        _ => 4,
    }
}

pub(crate) fn is_aggregate_type(ty: TypeId) -> bool {
    let ty = unwrap_future_type(ty);
    matches!(
        ty,
        TypeId::Struct(_)
            | TypeId::Enum(_)
            | TypeId::Vec4i64
            | TypeId::OptionI64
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

fn scalar_layout(ty: TypeId) -> Option<TypeLayout> {
    let ty = unwrap_future_type(ty);
    match ty {
        TypeId::I8 | TypeId::U8 | TypeId::Bool | TypeId::Unit => {
            Some(TypeLayout { size: 1, align: 1 })
        }
        TypeId::I16 | TypeId::U16 => Some(TypeLayout { size: 2, align: 2 }),
        TypeId::I32 | TypeId::U32 | TypeId::F32 => Some(TypeLayout { size: 4, align: 4 }),
        TypeId::I64
        | TypeId::U64
        | TypeId::F64
        | TypeId::ListI64
        | TypeId::Bytes
        | TypeId::String
        | TypeId::MapStringI64
        | TypeId::MapStringString => Some(TypeLayout { size: 8, align: 8 }),
        TypeId::Vec4f32 | TypeId::Vec8u8 => Some(TypeLayout {
            size: 16,
            align: 16,
        }),
        _ => None,
    }
}

fn option_payload_type(ty: TypeId) -> Option<TypeId> {
    let ty = unwrap_future_type(ty);
    match ty {
        TypeId::OptionI64 => Some(TypeId::I64),
        TypeId::OptionF64 => Some(TypeId::F64),
        TypeId::OptionBool => Some(TypeId::Bool),
        TypeId::OptionString => Some(TypeId::String),
        TypeId::OptionStruct(sid) => Some(TypeId::Struct(sid)),
        TypeId::OptionEnum(eid) => Some(TypeId::Enum(eid)),
        _ => None,
    }
}

fn off_i32(off: u32) -> Result<i32, CraneliftError> {
    i32::try_from(off).map_err(|_| {
        CraneliftError::UnsupportedFeature(format!("desplazamiento de campo excesivo: {off}"))
    })
}

struct LayoutBuilder<'a> {
    struct_defs: HashMap<StructId, &'a [(String, TypeId)]>,
    enum_defs: HashMap<EnumId, Vec<Option<TypeId>>>,
    struct_cache: HashMap<StructId, Option<StructLayout>>,
    enum_cache: HashMap<EnumId, Option<EnumLayout>>,
    visiting: HashSet<TypeId>,
}

impl<'a> LayoutBuilder<'a> {
    fn type_layout(&mut self, ty: TypeId) -> Option<TypeLayout> {
        let ty = unwrap_future_type(ty);
        if let Some(sl) = scalar_layout(ty) {
            return Some(sl);
        }
        match ty {
            TypeId::OptionI64 => Some(option_layout_from_payload(
                TypeId::I64,
                TypeLayout { size: 8, align: 8 },
            )),
            TypeId::OptionF64 => Some(option_layout_from_payload(
                TypeId::F64,
                TypeLayout { size: 8, align: 8 },
            )),
            TypeId::OptionBool => Some(option_layout_from_payload(
                TypeId::Bool,
                TypeLayout { size: 1, align: 1 },
            )),
            TypeId::OptionString => Some(option_layout_from_payload(
                TypeId::String,
                TypeLayout { size: 8, align: 8 },
            )),
            TypeId::ResultI64 | TypeId::ResultF64 | TypeId::ResultString | TypeId::ResultBytes => {
                Some(result_layout_from_ok_payload(TypeLayout {
                    size: 8,
                    align: 8,
                }))
            }
            TypeId::ResultBool => Some(result_layout_from_ok_payload(TypeLayout {
                size: 1,
                align: 1,
            })),
            TypeId::Vec4i64 => Some(VEC4I64_LAYOUT),
            TypeId::Struct(sid) => self.build_struct(sid).map(|s| s.layout),
            TypeId::Enum(eid) => self.build_enum(eid).map(|e| e.layout),
            TypeId::OptionStruct(sid) => {
                let pl = self.build_struct(sid).map(|s| s.layout)?;
                Some(option_layout_from_payload(TypeId::Struct(sid), pl))
            }
            TypeId::OptionEnum(eid) => {
                let pl = self.build_enum(eid).map(|e| e.layout)?;
                Some(option_layout_from_payload(TypeId::Enum(eid), pl))
            }
            TypeId::ResultStruct(sid) => {
                let pl = self.build_struct(sid).map(|s| s.layout)?;
                Some(result_layout_from_ok_payload(pl))
            }
            TypeId::ResultEnum(eid) => {
                let pl = self.build_enum(eid).map(|e| e.layout)?;
                Some(result_layout_from_ok_payload(pl))
            }
            _ => None,
        }
    }

    fn build_struct(&mut self, sid: StructId) -> Option<StructLayout> {
        if let Some(cached) = self.struct_cache.get(&sid) {
            return cached.clone();
        }
        let key = TypeId::Struct(sid);
        if !self.visiting.insert(key) {
            return None;
        }
        let result = self.build_struct_inner(sid);
        self.visiting.remove(&key);
        self.struct_cache.insert(sid, result.clone());
        result
    }

    fn build_struct_inner(&mut self, sid: StructId) -> Option<StructLayout> {
        let field_defs = *self.struct_defs.get(&sid)?;
        let mut off = 0u32;
        let mut max_align = 1u32;
        let mut fields = Vec::with_capacity(field_defs.len());
        for (fname, fty) in field_defs {
            if *fty == TypeId::Unit {
                fields.push((fname.clone(), off, *fty));
                continue;
            }
            let fl = self.type_layout(*fty)?;
            off = align_up(off, fl.align);
            fields.push((fname.clone(), off, *fty));
            off = off.checked_add(fl.size)?;
            max_align = max_align.max(fl.align);
        }
        let size = align_up(off.max(1), max_align);
        Some(StructLayout {
            layout: TypeLayout {
                size,
                align: max_align,
            },
            fields,
        })
    }

    fn build_enum(&mut self, eid: EnumId) -> Option<EnumLayout> {
        if let Some(cached) = self.enum_cache.get(&eid) {
            return cached.clone();
        }
        let key = TypeId::Enum(eid);
        if !self.visiting.insert(key) {
            return None;
        }
        let result = self.build_enum_inner(eid);
        self.visiting.remove(&key);
        self.enum_cache.insert(eid, result.clone());
        result
    }

    fn build_enum_inner(&mut self, eid: EnumId) -> Option<EnumLayout> {
        let variants = self.enum_defs.get(&eid)?.clone();
        let mut max_payload_size = 0u32;
        let mut max_payload_align = 1u32;
        for pty in variants.iter().flatten() {
            if *pty == TypeId::Unit {
                continue;
            }
            let pl = self.type_layout(*pty)?;
            max_payload_size = max_payload_size.max(pl.size);
            max_payload_align = max_payload_align.max(pl.align);
        }
        let enum_align = 4u32.max(max_payload_align);
        let payload_offset = align_up(4, max_payload_align);
        let raw_size = if max_payload_size == 0 {
            4
        } else {
            payload_offset.checked_add(max_payload_size)?
        };
        let size = align_up(raw_size, enum_align);
        Some(EnumLayout {
            layout: TypeLayout {
                size,
                align: enum_align,
            },
            payload_offset,
            variants,
        })
    }
}

fn option_layout_from_payload(_payload_ty: TypeId, pl: TypeLayout) -> TypeLayout {
    let payload_offset = align_up(1, pl.align);
    let size = align_up(payload_offset.saturating_add(pl.size), pl.align);
    TypeLayout {
        size: size.max(1),
        align: pl.align,
    }
}

fn result_layout_from_ok_payload(ok_pl: TypeLayout) -> TypeLayout {
    // Err payload is always a `String` handle (`i64`, size 8, align 8).
    let align = ok_pl.align.max(8);
    let payload_offset = align_up(1, align);
    let payload_size = ok_pl.size.max(8);
    let size = align_up(payload_offset.saturating_add(payload_size), align);
    TypeLayout {
        size: size.max(16),
        align,
    }
}

impl LayoutTable {
    pub(crate) fn from_hir(hir: &HirProgram) -> Self {
        let mut struct_defs: HashMap<StructId, &[(String, TypeId)]> = HashMap::new();
        for s in &hir.structs {
            struct_defs.insert(s.id, &s.fields);
        }
        let mut enum_defs: HashMap<EnumId, Vec<Option<TypeId>>> = HashMap::new();
        for e in &hir.enums {
            enum_defs.insert(e.id, e.variants.iter().map(|v| v.payload).collect());
        }
        let struct_ids: Vec<StructId> = hir.structs.iter().map(|s| s.id).collect();
        let enum_ids: Vec<EnumId> = hir.enums.iter().map(|e| e.id).collect();

        let mut builder = LayoutBuilder {
            struct_defs,
            enum_defs,
            struct_cache: HashMap::new(),
            enum_cache: HashMap::new(),
            visiting: HashSet::new(),
        };
        for sid in struct_ids {
            let _ = builder.build_struct(sid);
        }
        for eid in enum_ids {
            let _ = builder.build_enum(eid);
        }

        let structs = builder
            .struct_cache
            .into_iter()
            .filter_map(|(k, v)| v.map(|sl| (k, sl)))
            .collect();
        let enums = builder
            .enum_cache
            .into_iter()
            .filter_map(|(k, v)| v.map(|el| (k, el)))
            .collect();
        Self { structs, enums }
    }

    pub(crate) fn is_native_type(&self, ty: TypeId) -> bool {
        let mut visited = HashSet::new();
        self.is_native_type_rec(ty, &mut visited)
    }

    fn is_native_type_rec(&self, ty: TypeId, visited: &mut HashSet<TypeId>) -> bool {
        let ty = unwrap_future_type(ty);
        if matches!(
            ty,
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
                | TypeId::MapStringI64
                | TypeId::MapStringString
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
                | TypeId::ResultBytes
        ) {
            return true;
        }
        if !visited.insert(ty) {
            return false;
        }
        let ok = match ty {
            TypeId::Struct(sid) | TypeId::OptionStruct(sid) | TypeId::ResultStruct(sid) => {
                self.structs.get(&sid).is_some_and(|sl| {
                    sl.fields
                        .iter()
                        .all(|(_, _, fty)| self.is_native_type_rec(*fty, visited))
                })
            }
            TypeId::Enum(eid) | TypeId::OptionEnum(eid) | TypeId::ResultEnum(eid) => {
                self.enums.get(&eid).is_some_and(|el| {
                    el.variants
                        .iter()
                        .all(|p| p.is_none_or(|pty| self.is_native_type_rec(pty, visited)))
                })
            }
            _ => false,
        };
        visited.remove(&ty);
        ok
    }

    pub(crate) fn is_native_fn(&self, f: &HirFn) -> bool {
        f.params.iter().all(|(_, ty)| self.is_native_type(*ty))
            && self.is_native_type(f.return_type)
    }

    pub(crate) fn struct_layout(&self, sid: StructId) -> Result<&StructLayout, CraneliftError> {
        self.structs.get(&sid).ok_or_else(|| {
            CraneliftError::UnsupportedFeature(format!(
                "struct #{} no es nativo en backend Cranelift",
                sid.0
            ))
        })
    }

    pub(crate) fn enum_layout(&self, eid: EnumId) -> Result<&EnumLayout, CraneliftError> {
        self.enums.get(&eid).ok_or_else(|| {
            CraneliftError::UnsupportedFeature(format!(
                "enum #{} no es nativo en backend Cranelift",
                eid.0
            ))
        })
    }

    pub(crate) fn option_layout(&self, ty: TypeId) -> Result<OptionLayout, CraneliftError> {
        let payload_ty = option_payload_type(ty).ok_or_else(|| {
            CraneliftError::UnsupportedFeature(format!(
                "tipo '{}' no es Option nativa en backend Cranelift",
                ty.display_name()
            ))
        })?;
        let pl = self.layout_of(payload_ty)?;
        let payload_offset = align_up(1, pl.align);
        let size = align_up(payload_offset.saturating_add(pl.size), pl.align).max(1);
        Ok(OptionLayout {
            layout: TypeLayout {
                size,
                align: pl.align,
            },
            payload_offset,
            payload_ty,
        })
    }

    pub(crate) fn result_layout(&self, ty: TypeId) -> Result<ResultLayout, CraneliftError> {
        let ok_ty = result_ok_type(ty).ok_or_else(|| {
            CraneliftError::UnsupportedFeature(format!(
                "tipo '{}' no es Result nativo en backend Cranelift",
                ty.display_name()
            ))
        })?;
        let ok_pl = self.layout_of(ok_ty)?;
        let layout = result_layout_from_ok_payload(ok_pl);
        let payload_offset = align_up(1, layout.align);
        Ok(ResultLayout {
            layout,
            payload_offset,
            ok_ty,
        })
    }

    pub(crate) fn layout_of(&self, ty: TypeId) -> Result<TypeLayout, CraneliftError> {
        let ty = unwrap_future_type(ty);
        if let Some(sl) = scalar_layout(ty) {
            return Ok(sl);
        }
        match ty {
            TypeId::Vec4i64 => Ok(VEC4I64_LAYOUT),
            TypeId::Struct(sid) => Ok(self.struct_layout(sid)?.layout),
            TypeId::Enum(eid) => Ok(self.enum_layout(eid)?.layout),
            TypeId::OptionI64
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionString
            | TypeId::OptionStruct(_)
            | TypeId::OptionEnum(_) => Ok(self.option_layout(ty)?.layout),
            TypeId::ResultI64
            | TypeId::ResultF64
            | TypeId::ResultBool
            | TypeId::ResultString
            | TypeId::ResultBytes
            | TypeId::ResultStruct(_)
            | TypeId::ResultEnum(_) => Ok(self.result_layout(ty)?.layout),
            other => Err(CraneliftError::UnsupportedFeature(format!(
                "tipo '{}' no soportado en backend Cranelift",
                other.display_name()
            ))),
        }
    }
}

pub(crate) fn alloc_agg_slot_handle(
    builder: &mut FunctionBuilder<'_>,
    layout: TypeLayout,
) -> StackSlot {
    let size = layout.size.max(1);
    let shift = align_shift(layout.align);
    builder.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, size, shift))
}

pub(crate) fn alloc_agg_slot(
    builder: &mut FunctionBuilder<'_>,
    ptr_type: Type,
    layout: TypeLayout,
) -> Value {
    let slot = alloc_agg_slot_handle(builder, layout);
    builder.ins().stack_addr(ptr_type, slot, 0)
}

pub(crate) fn emit_memcpy(
    builder: &mut FunctionBuilder<'_>,
    dst_ptr: Value,
    src_ptr: Value,
    size: u32,
) {
    let mut off: i32 = 0;
    let mut rem = size;
    let flags = MemFlags::new();
    while rem >= 8 {
        let v = builder.ins().load(types::I64, flags, src_ptr, off);
        builder.ins().store(flags, v, dst_ptr, off);
        off += 8;
        rem -= 8;
    }
    if rem >= 4 {
        let v = builder.ins().load(types::I32, flags, src_ptr, off);
        builder.ins().store(flags, v, dst_ptr, off);
        off += 4;
        rem -= 4;
    }
    if rem >= 2 {
        let v = builder.ins().load(types::I16, flags, src_ptr, off);
        builder.ins().store(flags, v, dst_ptr, off);
        off += 2;
        rem -= 2;
    }
    if rem >= 1 {
        let v = builder.ins().load(types::I8, flags, src_ptr, off);
        builder.ins().store(flags, v, dst_ptr, off);
    }
}

pub(crate) fn emit_memzero(builder: &mut FunctionBuilder<'_>, dst_ptr: Value, size: u32) {
    let mut off: i32 = 0;
    let mut rem = size;
    let flags = MemFlags::new();
    while rem >= 8 {
        let z = builder.ins().iconst(types::I64, 0);
        builder.ins().store(flags, z, dst_ptr, off);
        off += 8;
        rem -= 8;
    }
    if rem >= 4 {
        let z = builder.ins().iconst(types::I32, 0);
        builder.ins().store(flags, z, dst_ptr, off);
        off += 4;
        rem -= 4;
    }
    if rem >= 2 {
        let z = builder.ins().iconst(types::I16, 0);
        builder.ins().store(flags, z, dst_ptr, off);
        off += 2;
        rem -= 2;
    }
    if rem >= 1 {
        let z = builder.ins().iconst(types::I8, 0);
        builder.ins().store(flags, z, dst_ptr, off);
    }
}

fn offset_ptr(builder: &mut FunctionBuilder<'_>, base: Value, off: u32) -> Value {
    if off == 0 {
        base
    } else {
        builder.ins().iadd_imm(base, i64::from(off))
    }
}

pub(crate) fn load_from_mem(
    lowerer: &mut Lowerer<'_, '_>,
    ptr: Value,
    off: u32,
    ty: TypeId,
) -> Result<ClifVal, CraneliftError> {
    if ty == TypeId::Unit {
        return Ok(ClifVal::Unit);
    }
    if is_aggregate_type(ty) {
        return Ok(ClifVal::AggPtr(offset_ptr(lowerer.builder, ptr, off)));
    }
    let cty = clif_type(ty)?;
    let imm = off_i32(off)?;
    let val = lowerer.builder.ins().load(cty, MemFlags::new(), ptr, imm);
    Ok(ClifVal::Scalar(val))
}

pub(crate) fn store_to_mem(
    lowerer: &mut Lowerer<'_, '_>,
    ptr: Value,
    off: u32,
    ty: TypeId,
    val: ClifVal,
) -> Result<(), CraneliftError> {
    if ty == TypeId::Unit {
        return Ok(());
    }
    if is_aggregate_type(ty) {
        let src_ptr = val.expect_agg_ptr()?;
        let layout = lowerer.layouts.layout_of(ty)?;
        let dst_ptr = offset_ptr(lowerer.builder, ptr, off);
        emit_memcpy(lowerer.builder, dst_ptr, src_ptr, layout.size);
        return Ok(());
    }
    let sv = val.expect_scalar()?;
    let imm = off_i32(off)?;
    lowerer.builder.ins().store(MemFlags::new(), sv, ptr, imm);
    Ok(())
}

fn emit_value_eq_at_offset(
    lowerer: &mut Lowerer<'_, '_>,
    lhs_ptr: Value,
    rhs_ptr: Value,
    off: u32,
    ty: TypeId,
) -> Result<Value, CraneliftError> {
    if ty == TypeId::Unit {
        return Ok(lowerer.builder.ins().iconst(types::I8, 1));
    }
    if is_aggregate_type(ty) {
        let lp = offset_ptr(lowerer.builder, lhs_ptr, off);
        let rp = offset_ptr(lowerer.builder, rhs_ptr, off);
        return emit_agg_eq(lowerer, lp, rp, ty);
    }
    let cty = clif_type(ty)?;
    let imm = off_i32(off)?;
    let lv = lowerer
        .builder
        .ins()
        .load(cty, MemFlags::new(), lhs_ptr, imm);
    let rv = lowerer
        .builder
        .ins()
        .load(cty, MemFlags::new(), rhs_ptr, imm);
    if is_heap_handle_type(ty) {
        emit_heap_eq(lowerer, lv, rv, ty)
    } else if ty == TypeId::Vec4f32 {
        Ok(emit_vec4f32_eq(lowerer, lv, rv))
    } else if ty == TypeId::Vec8u8 {
        Ok(emit_vec8u8_eq(lowerer, lv, rv))
    } else if ty.is_float() {
        Ok(lowerer.builder.ins().fcmp(FloatCC::Equal, lv, rv))
    } else {
        Ok(lowerer.builder.ins().icmp(IntCC::Equal, lv, rv))
    }
}

#[inline(never)]
pub(crate) fn emit_agg_eq(
    lowerer: &mut Lowerer<'_, '_>,
    lhs_ptr: Value,
    rhs_ptr: Value,
    ty: TypeId,
) -> Result<Value, CraneliftError> {
    let ty = unwrap_future_type(ty);
    match ty {
        TypeId::Unit => Ok(lowerer.builder.ins().iconst(types::I8, 1)),
        TypeId::Vec4i64 => Ok(emit_vec4i64_eq(lowerer, lhs_ptr, rhs_ptr)),
        TypeId::Struct(sid) => {
            let fields: Vec<(u32, TypeId)> = lowerer
                .layouts
                .struct_layout(sid)?
                .fields
                .iter()
                .map(|(_, off, fty)| (*off, *fty))
                .collect();
            let zero = lowerer.builder.ins().iconst(types::I8, 0);
            let one = lowerer.builder.ins().iconst(types::I8, 1);
            let done_bb = lowerer.builder.create_block();
            lowerer.builder.append_block_param(done_bb, types::I8);

            for (off, fty) in fields {
                if fty == TypeId::Unit {
                    continue;
                }
                let eq = emit_value_eq_at_offset(lowerer, lhs_ptr, rhs_ptr, off, fty)?;
                let next_bb = lowerer.builder.create_block();
                lowerer
                    .builder
                    .ins()
                    .brif(eq, next_bb, &[], done_bb, &[zero]);
                lowerer.builder.switch_to_block(next_bb);
                lowerer.builder.seal_block(next_bb);
            }
            lowerer.builder.ins().jump(done_bb, &[one]);
            lowerer.builder.switch_to_block(done_bb);
            lowerer.builder.seal_block(done_bb);
            Ok(lowerer.builder.block_params(done_bb)[0])
        }
        TypeId::OptionI64
        | TypeId::OptionF64
        | TypeId::OptionBool
        | TypeId::OptionString
        | TypeId::OptionStruct(_)
        | TypeId::OptionEnum(_) => {
            let ol = lowerer.layouts.option_layout(ty)?;
            let zero = lowerer.builder.ins().iconst(types::I8, 0);
            let one = lowerer.builder.ins().iconst(types::I8, 1);
            let lt = lowerer
                .builder
                .ins()
                .load(types::I8, MemFlags::new(), lhs_ptr, 0);
            let rt = lowerer
                .builder
                .ins()
                .load(types::I8, MemFlags::new(), rhs_ptr, 0);
            let tags_eq = lowerer.builder.ins().icmp(IntCC::Equal, lt, rt);

            let same_tag_bb = lowerer.builder.create_block();
            let some_bb = lowerer.builder.create_block();
            let done_bb = lowerer.builder.create_block();
            lowerer.builder.append_block_param(done_bb, types::I8);

            lowerer
                .builder
                .ins()
                .brif(tags_eq, same_tag_bb, &[], done_bb, &[zero]);

            lowerer.builder.switch_to_block(same_tag_bb);
            lowerer.builder.seal_block(same_tag_bb);
            let is_some = lowerer.builder.ins().icmp_imm(IntCC::Equal, lt, 1);
            lowerer
                .builder
                .ins()
                .brif(is_some, some_bb, &[], done_bb, &[one]);

            lowerer.builder.switch_to_block(some_bb);
            lowerer.builder.seal_block(some_bb);
            let peq = emit_value_eq_at_offset(
                lowerer,
                lhs_ptr,
                rhs_ptr,
                ol.payload_offset,
                ol.payload_ty,
            )?;
            lowerer.builder.ins().jump(done_bb, &[peq]);

            lowerer.builder.switch_to_block(done_bb);
            lowerer.builder.seal_block(done_bb);
            Ok(lowerer.builder.block_params(done_bb)[0])
        }
        TypeId::ResultI64
        | TypeId::ResultF64
        | TypeId::ResultBool
        | TypeId::ResultString
        | TypeId::ResultBytes
        | TypeId::ResultStruct(_)
        | TypeId::ResultEnum(_) => {
            let rl = lowerer.layouts.result_layout(ty)?;
            let zero = lowerer.builder.ins().iconst(types::I8, 0);
            let lt = lowerer
                .builder
                .ins()
                .load(types::I8, MemFlags::new(), lhs_ptr, 0);
            let rt = lowerer
                .builder
                .ins()
                .load(types::I8, MemFlags::new(), rhs_ptr, 0);
            let tags_eq = lowerer.builder.ins().icmp(IntCC::Equal, lt, rt);

            let same_tag_bb = lowerer.builder.create_block();
            let ok_bb = lowerer.builder.create_block();
            let err_bb = lowerer.builder.create_block();
            let done_bb = lowerer.builder.create_block();
            lowerer.builder.append_block_param(done_bb, types::I8);

            lowerer
                .builder
                .ins()
                .brif(tags_eq, same_tag_bb, &[], done_bb, &[zero]);

            lowerer.builder.switch_to_block(same_tag_bb);
            lowerer.builder.seal_block(same_tag_bb);
            let is_ok = lowerer.builder.ins().icmp_imm(IntCC::Equal, lt, 0);
            lowerer.builder.ins().brif(is_ok, ok_bb, &[], err_bb, &[]);

            lowerer.builder.switch_to_block(ok_bb);
            lowerer.builder.seal_block(ok_bb);
            let ok_eq =
                emit_value_eq_at_offset(lowerer, lhs_ptr, rhs_ptr, rl.payload_offset, rl.ok_ty)?;
            lowerer.builder.ins().jump(done_bb, &[ok_eq]);

            lowerer.builder.switch_to_block(err_bb);
            lowerer.builder.seal_block(err_bb);
            let err_eq = emit_value_eq_at_offset(
                lowerer,
                lhs_ptr,
                rhs_ptr,
                rl.payload_offset,
                TypeId::String,
            )?;
            lowerer.builder.ins().jump(done_bb, &[err_eq]);

            lowerer.builder.switch_to_block(done_bb);
            lowerer.builder.seal_block(done_bb);
            Ok(lowerer.builder.block_params(done_bb)[0])
        }
        TypeId::Enum(eid) => {
            let el = lowerer.layouts.enum_layout(eid)?.clone();
            let zero = lowerer.builder.ins().iconst(types::I8, 0);
            let one = lowerer.builder.ins().iconst(types::I8, 1);
            let lt = lowerer
                .builder
                .ins()
                .load(types::I32, MemFlags::new(), lhs_ptr, 0);
            let rt = lowerer
                .builder
                .ins()
                .load(types::I32, MemFlags::new(), rhs_ptr, 0);
            let tags_eq = lowerer.builder.ins().icmp(IntCC::Equal, lt, rt);

            let same_tag_bb = lowerer.builder.create_block();
            let done_bb = lowerer.builder.create_block();
            lowerer.builder.append_block_param(done_bb, types::I8);

            lowerer
                .builder
                .ins()
                .brif(tags_eq, same_tag_bb, &[], done_bb, &[zero]);

            lowerer.builder.switch_to_block(same_tag_bb);
            lowerer.builder.seal_block(same_tag_bb);
            for (vidx, payload_opt) in el.variants.iter().enumerate() {
                let Some(pty) = payload_opt else {
                    continue;
                };
                if *pty == TypeId::Unit {
                    continue;
                }
                let is_v = lowerer
                    .builder
                    .ins()
                    .icmp_imm(IntCC::Equal, lt, vidx as i64);
                let match_bb = lowerer.builder.create_block();
                let next_bb = lowerer.builder.create_block();
                lowerer
                    .builder
                    .ins()
                    .brif(is_v, match_bb, &[], next_bb, &[]);

                lowerer.builder.switch_to_block(match_bb);
                lowerer.builder.seal_block(match_bb);
                let peq =
                    emit_value_eq_at_offset(lowerer, lhs_ptr, rhs_ptr, el.payload_offset, *pty)?;
                lowerer.builder.ins().jump(done_bb, &[peq]);

                lowerer.builder.switch_to_block(next_bb);
                lowerer.builder.seal_block(next_bb);
            }
            lowerer.builder.ins().jump(done_bb, &[one]);

            lowerer.builder.switch_to_block(done_bb);
            lowerer.builder.seal_block(done_bb);
            Ok(lowerer.builder.block_params(done_bb)[0])
        }
        other => Err(CraneliftError::UnsupportedFeature(format!(
            "igualdad estructural sobre '{}' no soportada en backend Cranelift",
            other.display_name()
        ))),
    }
}

/// Pre-declares and zero-initializes all pattern bindings in the current dominating block
/// so Cranelift SSA dominance holds cleanly across short-circuit AND/OR branches and guards.
pub(crate) fn predeclare_pattern_bindings(
    lowerer: &mut Lowerer<'_, '_>,
    pat: &HirPattern,
    sc_ty: TypeId,
) -> Result<(), CraneliftError> {
    match pat {
        HirPattern::Bind(sid) => {
            if sc_ty == TypeId::Unit {
                lowerer.unit_vars.insert(*sid);
            } else if is_aggregate_type(sc_ty) {
                if !lowerer.agg_slots.contains_key(sid) {
                    let layout = lowerer.layouts.layout_of(sc_ty)?;
                    let slot = alloc_agg_slot_handle(lowerer.builder, layout);
                    lowerer.agg_slots.insert(*sid, (slot, sc_ty));
                }
            } else if !lowerer.vars.contains_key(sid) {
                let var = lowerer.declare_var(*sid, sc_ty)?;
                let zero = match sc_ty {
                    TypeId::F64 => lowerer.builder.ins().f64const(0.0),
                    TypeId::F32 => lowerer.builder.ins().f32const(0.0),
                    other => lowerer.builder.ins().iconst(clif_type(other)?, 0),
                };
                lowerer.builder.def_var(var, zero);
            }
            Ok(())
        }
        HirPattern::Some(inner) => {
            let ol = lowerer.layouts.option_layout(sc_ty)?;
            predeclare_pattern_bindings(lowerer, inner, ol.payload_ty)
        }
        HirPattern::EnumVariant {
            enum_id,
            variant_idx,
            bind: Some(inner),
        } => {
            let pty = lowerer
                .layouts
                .enum_layout(*enum_id)?
                .variants
                .get(*variant_idx as usize)
                .and_then(|o| *o)
                .ok_or_else(|| {
                    CraneliftError::Backend("variante enum sin payload en patrón".to_string())
                })?;
            predeclare_pattern_bindings(lowerer, inner, pty)
        }
        HirPattern::Tuple { struct_id, elems } => {
            let field_tys: Vec<TypeId> = lowerer
                .layouts
                .struct_layout(*struct_id)?
                .fields
                .iter()
                .map(|(_, _, fty)| *fty)
                .collect();
            for (ep, fty) in elems.iter().zip(field_tys.iter()) {
                predeclare_pattern_bindings(lowerer, ep, *fty)?;
            }
            Ok(())
        }
        HirPattern::Struct {
            struct_id, fields, ..
        } => {
            let resolved: Vec<TypeId> = {
                let sl = lowerer.layouts.struct_layout(*struct_id)?;
                let mut out = Vec::with_capacity(fields.len());
                for (fname, fidx, _) in fields {
                    let (_, fty) = sl
                        .field_by_name(fname)
                        .or_else(|| sl.field_by_idx(*fidx))
                        .ok_or_else(|| {
                            CraneliftError::Backend(format!(
                                "campo '{fname}' no encontrado en patrón struct"
                            ))
                        })?;
                    out.push(fty);
                }
                out
            };
            for ((_, _, fpat), fty) in fields.iter().zip(resolved.iter()) {
                predeclare_pattern_bindings(lowerer, fpat, *fty)?;
            }
            Ok(())
        }
        HirPattern::Or(alts) => {
            for alt in alts {
                predeclare_pattern_bindings(lowerer, alt, sc_ty)?;
            }
            Ok(())
        }
        HirPattern::Ok(inner) => {
            let rl = lowerer.layouts.result_layout(sc_ty)?;
            predeclare_pattern_bindings(lowerer, inner, rl.ok_ty)
        }
        HirPattern::Err(inner) => predeclare_pattern_bindings(lowerer, inner, TypeId::String),
        HirPattern::Wildcard
        | HirPattern::None
        | HirPattern::Bool(_)
        | HirPattern::Int(_)
        | HirPattern::IntRange(_, _)
        | HirPattern::EnumVariant { bind: None, .. } => Ok(()),
    }
}

#[inline(never)]
pub(crate) fn lower_pattern_match(
    lowerer: &mut Lowerer<'_, '_>,
    sc_val: ClifVal,
    pat: &HirPattern,
    sc_ty: TypeId,
) -> Result<Value, CraneliftError> {
    match pat {
        HirPattern::Wildcard => Ok(lowerer.builder.ins().iconst(types::I8, 1)),
        HirPattern::Bind(sid) => {
            if sc_ty == TypeId::Unit {
                lowerer.unit_vars.insert(*sid);
            } else if is_aggregate_type(sc_ty) {
                let src_ptr = sc_val.expect_agg_ptr()?;
                let layout = lowerer.layouts.layout_of(sc_ty)?;
                let slot = if let Some(&(existing, _)) = lowerer.agg_slots.get(sid) {
                    existing
                } else {
                    let s = alloc_agg_slot_handle(lowerer.builder, layout);
                    lowerer.agg_slots.insert(*sid, (s, sc_ty));
                    s
                };
                let dst_ptr = lowerer.builder.ins().stack_addr(lowerer.ptr_type, slot, 0);
                emit_memcpy(lowerer.builder, dst_ptr, src_ptr, layout.size);
            } else {
                let sv = sc_val.expect_scalar()?;
                let var = if let Some(&existing) = lowerer.vars.get(sid) {
                    existing
                } else {
                    lowerer.declare_var(*sid, sc_ty)?
                };
                lowerer.builder.def_var(var, sv);
            }
            Ok(lowerer.builder.ins().iconst(types::I8, 1))
        }
        HirPattern::Bool(expected) => {
            let sv = sc_val.expect_scalar()?;
            if *expected {
                Ok(sv)
            } else {
                let one = lowerer.builder.ins().iconst(types::I8, 1);
                Ok(lowerer.builder.ins().bxor(sv, one))
            }
        }
        HirPattern::Int(k) => {
            if !sc_ty.is_int() {
                return Err(CraneliftError::UnsupportedFeature(format!(
                    "patrón entero no válido para '{}'",
                    sc_ty.display_name()
                )));
            }
            if sc_ty.is_unsigned_int() && *k < 0 {
                return Ok(lowerer.builder.ins().iconst(types::I8, 0));
            }
            let sv = sc_val.expect_scalar()?;
            let cty = clif_type(sc_ty)?;
            let kval = lowerer
                .builder
                .ins()
                .iconst(cty, masked_int_imm(sc_ty, *k as u64));
            Ok(lowerer.builder.ins().icmp(IntCC::Equal, sv, kval))
        }
        HirPattern::IntRange(lo, hi) => {
            if !sc_ty.is_int() {
                return Err(CraneliftError::UnsupportedFeature(format!(
                    "patrón rango no válido para '{}'",
                    sc_ty.display_name()
                )));
            }
            if *lo > *hi {
                return Ok(lowerer.builder.ins().iconst(types::I8, 0));
            }
            let sv = sc_val.expect_scalar()?;
            let cty = clif_type(sc_ty)?;
            if sc_ty.is_unsigned_int() {
                if *hi < 0 {
                    return Ok(lowerer.builder.ins().iconst(types::I8, 0));
                }
                let eff_lo = i128::from(*lo).max(0) as u64;
                let eff_hi = i128::from(*hi) as u64;
                let lov = lowerer
                    .builder
                    .ins()
                    .iconst(cty, masked_int_imm(sc_ty, eff_lo));
                let hiv = lowerer
                    .builder
                    .ins()
                    .iconst(cty, masked_int_imm(sc_ty, eff_hi));
                let ge = lowerer
                    .builder
                    .ins()
                    .icmp(IntCC::UnsignedGreaterThanOrEqual, sv, lov);
                let le = lowerer
                    .builder
                    .ins()
                    .icmp(IntCC::UnsignedLessThanOrEqual, sv, hiv);
                Ok(lowerer.builder.ins().band(ge, le))
            } else {
                let lov = lowerer
                    .builder
                    .ins()
                    .iconst(cty, masked_int_imm(sc_ty, *lo as u64));
                let hiv = lowerer
                    .builder
                    .ins()
                    .iconst(cty, masked_int_imm(sc_ty, *hi as u64));
                let ge = lowerer
                    .builder
                    .ins()
                    .icmp(IntCC::SignedGreaterThanOrEqual, sv, lov);
                let le = lowerer
                    .builder
                    .ins()
                    .icmp(IntCC::SignedLessThanOrEqual, sv, hiv);
                Ok(lowerer.builder.ins().band(ge, le))
            }
        }
        HirPattern::None => {
            if !is_option_type(sc_ty) {
                return Err(CraneliftError::UnsupportedFeature(format!(
                    "patrón None no válido para '{}'",
                    sc_ty.display_name()
                )));
            }
            let sc_ptr = sc_val.expect_agg_ptr()?;
            let tag = lowerer
                .builder
                .ins()
                .load(types::I8, MemFlags::new(), sc_ptr, 0);
            Ok(lowerer.builder.ins().icmp_imm(IntCC::Equal, tag, 0))
        }
        HirPattern::Some(inner) => {
            let ol = lowerer.layouts.option_layout(sc_ty)?;
            let sc_ptr = sc_val.expect_agg_ptr()?;
            let zero = lowerer.builder.ins().iconst(types::I8, 0);
            let tag = lowerer
                .builder
                .ins()
                .load(types::I8, MemFlags::new(), sc_ptr, 0);
            let is_some = lowerer.builder.ins().icmp_imm(IntCC::Equal, tag, 1);

            let some_bb = lowerer.builder.create_block();
            let done_bb = lowerer.builder.create_block();
            lowerer.builder.append_block_param(done_bb, types::I8);
            lowerer
                .builder
                .ins()
                .brif(is_some, some_bb, &[], done_bb, &[zero]);

            lowerer.builder.switch_to_block(some_bb);
            lowerer.builder.seal_block(some_bb);
            let pv = load_from_mem(lowerer, sc_ptr, ol.payload_offset, ol.payload_ty)?;
            let matched = lower_pattern_match(lowerer, pv, inner, ol.payload_ty)?;
            lowerer.builder.ins().jump(done_bb, &[matched]);

            lowerer.builder.switch_to_block(done_bb);
            lowerer.builder.seal_block(done_bb);
            Ok(lowerer.builder.block_params(done_bb)[0])
        }
        HirPattern::EnumVariant {
            enum_id,
            variant_idx,
            bind,
        } => {
            let el = lowerer.layouts.enum_layout(*enum_id)?.clone();
            let sc_ptr = sc_val.expect_agg_ptr()?;
            let tag = lowerer
                .builder
                .ins()
                .load(types::I32, MemFlags::new(), sc_ptr, 0);
            let is_var = lowerer
                .builder
                .ins()
                .icmp_imm(IntCC::Equal, tag, i64::from(*variant_idx));
            let Some(inner) = bind else {
                return Ok(is_var);
            };
            let pty = el
                .variants
                .get(*variant_idx as usize)
                .and_then(|o| *o)
                .ok_or_else(|| {
                    CraneliftError::Backend("variante enum sin payload en patrón".to_string())
                })?;
            let zero = lowerer.builder.ins().iconst(types::I8, 0);
            let var_bb = lowerer.builder.create_block();
            let done_bb = lowerer.builder.create_block();
            lowerer.builder.append_block_param(done_bb, types::I8);
            lowerer
                .builder
                .ins()
                .brif(is_var, var_bb, &[], done_bb, &[zero]);

            lowerer.builder.switch_to_block(var_bb);
            lowerer.builder.seal_block(var_bb);
            let pv = load_from_mem(lowerer, sc_ptr, el.payload_offset, pty)?;
            let matched = lower_pattern_match(lowerer, pv, inner, pty)?;
            lowerer.builder.ins().jump(done_bb, &[matched]);

            lowerer.builder.switch_to_block(done_bb);
            lowerer.builder.seal_block(done_bb);
            Ok(lowerer.builder.block_params(done_bb)[0])
        }
        HirPattern::Tuple { struct_id, elems } => {
            let field_info: Vec<(u32, TypeId)> = lowerer
                .layouts
                .struct_layout(*struct_id)?
                .fields
                .iter()
                .map(|(_, off, fty)| (*off, *fty))
                .collect();
            if elems.len() != field_info.len() {
                return Ok(lowerer.builder.ins().iconst(types::I8, 0));
            }
            let sc_ptr = sc_val.expect_agg_ptr()?;
            let zero = lowerer.builder.ins().iconst(types::I8, 0);
            let one = lowerer.builder.ins().iconst(types::I8, 1);
            let done_bb = lowerer.builder.create_block();
            lowerer.builder.append_block_param(done_bb, types::I8);

            for (elem_pat, &(off, fty)) in elems.iter().zip(field_info.iter()) {
                if matches!(elem_pat, HirPattern::Wildcard) {
                    continue;
                }
                let fv = load_from_mem(lowerer, sc_ptr, off, fty)?;
                let matched = lower_pattern_match(lowerer, fv, elem_pat, fty)?;
                let next_bb = lowerer.builder.create_block();
                lowerer
                    .builder
                    .ins()
                    .brif(matched, next_bb, &[], done_bb, &[zero]);
                lowerer.builder.switch_to_block(next_bb);
                lowerer.builder.seal_block(next_bb);
            }
            lowerer.builder.ins().jump(done_bb, &[one]);
            lowerer.builder.switch_to_block(done_bb);
            lowerer.builder.seal_block(done_bb);
            Ok(lowerer.builder.block_params(done_bb)[0])
        }
        HirPattern::Struct {
            struct_id, fields, ..
        } => {
            let resolved: Vec<(u32, TypeId)> = {
                let sl = lowerer.layouts.struct_layout(*struct_id)?;
                let mut out = Vec::with_capacity(fields.len());
                for (fname, fidx, _) in fields {
                    let info = sl
                        .field_by_name(fname)
                        .or_else(|| sl.field_by_idx(*fidx))
                        .ok_or_else(|| {
                            CraneliftError::Backend(format!(
                                "campo '{fname}' no encontrado en patrón struct"
                            ))
                        })?;
                    out.push(info);
                }
                out
            };
            let sc_ptr = sc_val.expect_agg_ptr()?;
            let zero = lowerer.builder.ins().iconst(types::I8, 0);
            let one = lowerer.builder.ins().iconst(types::I8, 1);
            let done_bb = lowerer.builder.create_block();
            lowerer.builder.append_block_param(done_bb, types::I8);

            for ((_, _, fpat), &(off, fty)) in fields.iter().zip(resolved.iter()) {
                if matches!(fpat, HirPattern::Wildcard) {
                    continue;
                }
                let fv = load_from_mem(lowerer, sc_ptr, off, fty)?;
                let matched = lower_pattern_match(lowerer, fv, fpat, fty)?;
                let next_bb = lowerer.builder.create_block();
                lowerer
                    .builder
                    .ins()
                    .brif(matched, next_bb, &[], done_bb, &[zero]);
                lowerer.builder.switch_to_block(next_bb);
                lowerer.builder.seal_block(next_bb);
            }
            lowerer.builder.ins().jump(done_bb, &[one]);
            lowerer.builder.switch_to_block(done_bb);
            lowerer.builder.seal_block(done_bb);
            Ok(lowerer.builder.block_params(done_bb)[0])
        }
        HirPattern::Or(alts) => {
            if alts.is_empty() {
                return Ok(lowerer.builder.ins().iconst(types::I8, 0));
            }
            let zero = lowerer.builder.ins().iconst(types::I8, 0);
            let one = lowerer.builder.ins().iconst(types::I8, 1);
            let done_bb = lowerer.builder.create_block();
            lowerer.builder.append_block_param(done_bb, types::I8);

            for alt in alts {
                let matched = lower_pattern_match(lowerer, sc_val, alt, sc_ty)?;
                let next_bb = lowerer.builder.create_block();
                lowerer
                    .builder
                    .ins()
                    .brif(matched, done_bb, &[one], next_bb, &[]);
                lowerer.builder.switch_to_block(next_bb);
                lowerer.builder.seal_block(next_bb);
            }
            lowerer.builder.ins().jump(done_bb, &[zero]);
            lowerer.builder.switch_to_block(done_bb);
            lowerer.builder.seal_block(done_bb);
            Ok(lowerer.builder.block_params(done_bb)[0])
        }
        HirPattern::Ok(inner) => {
            let rl = lowerer.layouts.result_layout(sc_ty)?;
            let sc_ptr = sc_val.expect_agg_ptr()?;
            let zero = lowerer.builder.ins().iconst(types::I8, 0);
            let tag = lowerer
                .builder
                .ins()
                .load(types::I8, MemFlags::new(), sc_ptr, 0);
            let is_ok = lowerer.builder.ins().icmp_imm(IntCC::Equal, tag, 0);

            let ok_bb = lowerer.builder.create_block();
            let done_bb = lowerer.builder.create_block();
            lowerer.builder.append_block_param(done_bb, types::I8);
            lowerer
                .builder
                .ins()
                .brif(is_ok, ok_bb, &[], done_bb, &[zero]);

            lowerer.builder.switch_to_block(ok_bb);
            lowerer.builder.seal_block(ok_bb);
            let pv = load_from_mem(lowerer, sc_ptr, rl.payload_offset, rl.ok_ty)?;
            let matched = lower_pattern_match(lowerer, pv, inner, rl.ok_ty)?;
            lowerer.builder.ins().jump(done_bb, &[matched]);

            lowerer.builder.switch_to_block(done_bb);
            lowerer.builder.seal_block(done_bb);
            Ok(lowerer.builder.block_params(done_bb)[0])
        }
        HirPattern::Err(inner) => {
            let rl = lowerer.layouts.result_layout(sc_ty)?;
            let sc_ptr = sc_val.expect_agg_ptr()?;
            let zero = lowerer.builder.ins().iconst(types::I8, 0);
            let tag = lowerer
                .builder
                .ins()
                .load(types::I8, MemFlags::new(), sc_ptr, 0);
            let is_err = lowerer.builder.ins().icmp_imm(IntCC::Equal, tag, 1);

            let err_bb = lowerer.builder.create_block();
            let done_bb = lowerer.builder.create_block();
            lowerer.builder.append_block_param(done_bb, types::I8);
            lowerer
                .builder
                .ins()
                .brif(is_err, err_bb, &[], done_bb, &[zero]);

            lowerer.builder.switch_to_block(err_bb);
            lowerer.builder.seal_block(err_bb);
            let pv = load_from_mem(lowerer, sc_ptr, rl.payload_offset, TypeId::String)?;
            let matched = lower_pattern_match(lowerer, pv, inner, TypeId::String)?;
            lowerer.builder.ins().jump(done_bb, &[matched]);

            lowerer.builder.switch_to_block(done_bb);
            lowerer.builder.seal_block(done_bb);
            Ok(lowerer.builder.block_params(done_bb)[0])
        }
    }
}

pub(crate) fn collect_fn_callees(func: &HirFn) -> Vec<FnId> {
    let mut out = Vec::new();
    for req in &func.requires {
        collect_expr_callees(req, &mut out);
    }
    for ens in &func.ensures {
        collect_expr_callees(ens, &mut out);
    }
    collect_stmts_callees(&func.body, &mut out);
    out
}

pub(crate) fn collect_stmts_callees(stmts: &[HirStmt], out: &mut Vec<FnId>) {
    for stmt in stmts {
        match &stmt.kind {
            HirStmtKind::Let { expr, .. }
            | HirStmtKind::Assign { expr, .. }
            | HirStmtKind::FieldAssign { expr, .. }
            | HirStmtKind::Print(expr)
            | HirStmtKind::Assert(expr)
            | HirStmtKind::Expr(expr) => collect_expr_callees(expr, out),
            HirStmtKind::AssertEq { left, right } => {
                collect_expr_callees(left, out);
                collect_expr_callees(right, out);
            }
            HirStmtKind::IndexAssign { index, expr, .. } => {
                collect_expr_callees(index, out);
                collect_expr_callees(expr, out);
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                collect_expr_callees(cond, out);
                collect_stmts_callees(then_stmts, out);
                collect_stmts_callees(else_stmts, out);
            }
            HirStmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                collect_expr_callees(cond, out);
                for inv in invariants {
                    collect_expr_callees(inv, out);
                }
                if let Some(dec) = decreases {
                    collect_expr_callees(dec, out);
                }
                collect_stmts_callees(body, out);
            }
            HirStmtKind::For { iter, body, .. } => {
                collect_expr_callees(iter, out);
                collect_stmts_callees(body, out);
            }
            HirStmtKind::ForRange {
                start, end, body, ..
            } => {
                collect_expr_callees(start, out);
                collect_expr_callees(end, out);
                collect_stmts_callees(body, out);
            }
            HirStmtKind::Match { scrutinee, arms } => {
                collect_expr_callees(scrutinee, out);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        collect_expr_callees(g, out);
                    }
                    collect_stmts_callees(&arm.body, out);
                }
            }
            HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => collect_stmts_callees(body, out),
            HirStmtKind::Return(Some(e)) => collect_expr_callees(e, out),
            HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => {}
        }
    }
}

fn collect_expr_callees(expr: &HirExpr, out: &mut Vec<FnId>) {
    match &expr.kind {
        HirExprKind::Call { callee, args } => {
            out.push(*callee);
            for arg in args {
                collect_expr_callees(arg, out);
            }
        }
        HirExprKind::Builtin { args, .. } | HirExprKind::ListLit(args) => {
            for arg in args {
                collect_expr_callees(arg, out);
            }
        }
        HirExprKind::Unary { operand, .. }
        | HirExprKind::Some(operand)
        | HirExprKind::Ok(operand)
        | HirExprKind::Err(operand)
        | HirExprKind::Len(operand)
        | HirExprKind::ToString(operand)
        | HirExprKind::DbGet(operand)
        | HirExprKind::HttpStatus(operand)
        | HirExprKind::FieldAccess {
            target: operand, ..
        }
        | HirExprKind::Try(operand)
        | HirExprKind::Await(operand) => collect_expr_callees(operand, out),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => {
            collect_expr_callees(left, out);
            collect_expr_callees(right, out);
        }
        HirExprKind::MapLit(entries) => {
            for (k, v) in entries {
                collect_expr_callees(k, out);
                collect_expr_callees(v, out);
            }
        }
        HirExprKind::StructInit { fields, .. } => {
            for (_, e) in fields {
                collect_expr_callees(e, out);
            }
        }
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => collect_expr_callees(p, out),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_expr_callees(cond, out);
            collect_expr_callees(then_expr, out);
            collect_expr_callees(else_expr, out);
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            collect_expr_callees(scrutinee, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_expr_callees(g, out);
                }
                collect_expr_callees(&arm.body, out);
            }
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            collect_expr_callees(list, out);
            collect_expr_callees(body, out);
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => {
            collect_expr_callees(list, out);
            collect_expr_callees(init, out);
            collect_expr_callees(body, out);
        }
        HirExprKind::IntLit(_)
        | HirExprKind::UIntLit(_)
        | HirExprKind::FloatLit(_)
        | HirExprKind::Float32Lit(_)
        | HirExprKind::BoolLit(_)
        | HirExprKind::StringLit(_)
        | HirExprKind::Var(_)
        | HirExprKind::NoneLit
        | HirExprKind::InoutVar(_)
        | HirExprKind::EnumVariant { payload: None, .. } => {}
    }
}
