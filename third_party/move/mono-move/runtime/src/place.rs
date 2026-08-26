// Copyright (c) Aptos Foundation
// Licensed pursuant to the Innovation-Enabling Source Code License, available at https://github.com/aptos-labs/aptos-core/blob/main/LICENSE

//! Places a Rust value directly into the VM's in-memory value representation,
//! skipping the BCS encode/decode round trip. The target Move type's layout
//! drives the walk, and the value's `serde` serialization events must match it
//! exactly: any `T: Serialize` whose BCS encoding is what the Move type
//! deserializes from can be placed, and `place_into(&x)` writes the same value
//! as `deserialize_into(&bcs::to_bytes(&x))`.

use crate::{
    error::{RuntimeError, RuntimeInvariantViolation},
    heap::{heap_alloc, Heap},
    memory::{write_enum_tag, write_ptr, write_u64},
    types::{VEC_DATA_OFFSET, VEC_LENGTH_OFFSET},
};
use mono_move_core::{
    types::InternedType, FieldValueLayout, LayoutKind, LayoutProvider, VMInternalError, VMResult,
    ValueLayout, ENUM_DATA_OFFSET, OBJECT_HEADER_SIZE,
};
use serde::{
    ser::{self, Impossible},
    Serialize,
};
use std::fmt;

/// Places `value` at `dst` as a VM value of type `ty`, allocating any nested
/// heap data on `heap`. Does not run GC on heap exhaustion; the caller must
/// ensure the heap has room.
///
/// # Safety
///
/// `dst` must be writable for `ty`'s in-memory size and outlive the call, and
/// `ty` must not be a reference.
pub(crate) unsafe fn place_into<L: LayoutProvider + ?Sized, T: Serialize + ?Sized>(
    layouts: &L,
    heap: &mut Heap,
    ty: InternedType,
    value: &T,
    dst: *mut u8,
) -> VMResult<()> {
    let layout = layouts.layout_by_ty(ty).ok_or_else(|| {
        VMInternalError::new(mismatch("the type has no published layout").into_runtime_error())
    })?;
    value
        .serialize(Placer {
            layouts,
            heap,
            layout,
            dst,
        })
        .map_err(|e| VMInternalError::new(e.into_runtime_error()))
}

/// Why a placement failed: a real runtime failure (e.g. out of heap memory) or
/// a disagreement between the value's shape and the target layout, which means
/// the caller's Rust type does not mirror the Move type.
#[derive(Debug)]
enum PlaceError {
    Runtime(RuntimeError),
    Mismatch(String),
}

impl PlaceError {
    fn into_runtime_error(self) -> RuntimeError {
        match self {
            PlaceError::Runtime(e) => e,
            PlaceError::Mismatch(m) => {
                RuntimeError::InvariantViolation(RuntimeInvariantViolation::Unreachable(format!(
                    "value does not match its parameter's layout: {m}"
                )))
            },
        }
    }
}

fn mismatch(msg: impl Into<String>) -> PlaceError {
    PlaceError::Mismatch(msg.into())
}

impl fmt::Display for PlaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PlaceError::Runtime(e) => write!(f, "{e}"),
            PlaceError::Mismatch(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for PlaceError {}

impl ser::Error for PlaceError {
    fn custom<T: fmt::Display>(msg: T) -> Self {
        PlaceError::Mismatch(msg.to_string())
    }
}

impl From<crate::heap::AllocationError> for PlaceError {
    fn from(e: crate::heap::AllocationError) -> Self {
        PlaceError::Runtime(e.into_runtime_error())
    }
}

/// A short name for a layout's shape, for mismatch diagnostics.
fn kind_name(kind: &LayoutKind) -> &'static str {
    match kind {
        LayoutKind::Bool => "bool",
        LayoutKind::UnsignedInt => "unsigned integer",
        LayoutKind::SignedInt => "signed integer",
        LayoutKind::Address => "address",
        LayoutKind::Signer => "signer",
        LayoutKind::Struct { .. } => "struct",
        LayoutKind::Vector { .. } => "vector",
        LayoutKind::FrozenEnum { .. } => "enum",
        LayoutKind::Ref => "reference",
        LayoutKind::Function => "function value",
    }
}

fn missing_layout() -> PlaceError {
    mismatch("a reachable layout is not published")
}

/// Allocates a vector object for `len` elements of `elem_size` bytes and
/// stamps its length; the caller fills the data region and stores the pointer.
fn alloc_vector(
    heap: &mut Heap,
    len: usize,
    elem_size: usize,
    descriptor_id: mono_move_core::DescriptorId,
) -> Result<*mut u8, PlaceError> {
    if len as u64 > bcs::MAX_SEQUENCE_LENGTH as u64 {
        return Err(PlaceError::Runtime(RuntimeError::BCSSequenceTooLong {
            len: len as u64,
        }));
    }
    let data_size = len
        .checked_mul(elem_size)
        .ok_or(PlaceError::Runtime(RuntimeError::VecAllocSizeOverflow))?;
    let total_size = data_size
        .checked_add(OBJECT_HEADER_SIZE + VEC_DATA_OFFSET)
        .ok_or(PlaceError::Runtime(RuntimeError::VecAllocSizeOverflow))?;
    let vec_ptr = heap_alloc(heap, total_size, descriptor_id)?;
    // SAFETY: the allocation stores the vector length at this offset.
    unsafe { write_u64(vec_ptr, VEC_LENGTH_OFFSET, len as u64) };
    Ok(vec_ptr)
}

/// One placement step: writes the value described by the next `serde` event
/// as a VM value of `layout` at `dst`.
struct Placer<'a, L: ?Sized> {
    layouts: &'a L,
    heap: &'a mut Heap,
    layout: &'a ValueLayout,
    dst: *mut u8,
}

impl<'a, L: LayoutProvider + ?Sized> Placer<'a, L> {
    /// BCS encodes a single-field struct as its bare field, so a non-struct
    /// event may target such a wrapper (`0x1::string::String`,
    /// `0x1::option::Option`, a one-field enum variant): descend to the field
    /// the event actually describes.
    fn unwrap_singletons(mut self) -> Result<Self, PlaceError> {
        loop {
            match &self.layout.kind {
                LayoutKind::Struct { fields } if fields.len() == 1 => {
                    let field = &fields[0];
                    // SAFETY: a field offset lies within its parent's size, for
                    // which `dst` is writable.
                    self.dst = unsafe { self.dst.add(field.offset as usize) };
                    self.layout = self.layouts.layout(field.id).ok_or_else(missing_layout)?;
                },
                _ => return Ok(self),
            }
        }
    }

    /// Writes an integer's little-endian bytes into a matching integer slot.
    //
    // TODO(correctness): like the deserialize walk, this assumes a
    // little-endian host.
    fn place_int(self, signed: bool, bytes: &[u8]) -> Result<(), PlaceError> {
        let this = self.unwrap_singletons()?;
        let kind_matches = match this.layout.kind {
            LayoutKind::UnsignedInt => !signed,
            LayoutKind::SignedInt => signed,
            _ => false,
        };
        if !kind_matches || this.layout.size as usize != bytes.len() {
            return Err(mismatch(format!(
                "a {}-byte {} integer against a {}-byte {}",
                bytes.len(),
                if signed { "signed" } else { "unsigned" },
                this.layout.size,
                kind_name(&this.layout.kind),
            )));
        }
        // SAFETY: `dst` is writable for the layout's size, checked equal to
        // the byte count.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), this.dst, bytes.len()) };
        Ok(())
    }

    /// Places a byte string as a `vector<u8>`.
    fn place_bytes(self, bytes: &[u8]) -> Result<(), PlaceError> {
        let this = self.unwrap_singletons()?;
        let LayoutKind::Vector {
            elem_id,
            descriptor_id,
        } = &this.layout.kind
        else {
            return Err(mismatch(format!(
                "a byte string against a {}",
                kind_name(&this.layout.kind)
            )));
        };
        let elem = this.layouts.layout(*elem_id).ok_or_else(missing_layout)?;
        if !matches!(elem.kind, LayoutKind::UnsignedInt) || elem.size != 1 {
            return Err(mismatch("a byte string against a non-`vector<u8>` vector"));
        }
        if bytes.is_empty() {
            // The empty vector is the null pointer.
            // SAFETY: `dst` is writable for the vector's pointer slot.
            unsafe { write_ptr(this.dst, 0usize, std::ptr::null()) };
            return Ok(());
        }
        let vec_ptr = alloc_vector(this.heap, bytes.len(), 1, *descriptor_id)?;
        // SAFETY: the data region was allocated for exactly `bytes.len()` bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), vec_ptr.add(VEC_DATA_OFFSET), bytes.len())
        };
        // SAFETY: `dst` is writable for the vector's pointer slot.
        unsafe { write_ptr(this.dst, 0usize, vec_ptr) };
        Ok(())
    }

    /// Allocates the enum object for `variant_index` with its tag stamped;
    /// the caller fills the variant body and links the pointer slot.
    fn begin_variant(self, variant_index: u32) -> Result<VariantSite<'a, L>, PlaceError> {
        let this = self.unwrap_singletons()?;
        let LayoutKind::FrozenEnum {
            descriptor_id,
            variants,
            max_size_across_variants,
        } = &this.layout.kind
        else {
            return Err(mismatch(format!(
                "an enum variant against a {}",
                kind_name(&this.layout.kind)
            )));
        };
        let variant_id = *variants.get(variant_index as usize).ok_or_else(|| {
            mismatch(format!(
                "variant index {variant_index} out of range for an enum with {} variants",
                variants.len()
            ))
        })?;
        let variant_layout = this.layouts.layout(variant_id).ok_or_else(missing_layout)?;
        let total_size = OBJECT_HEADER_SIZE + *max_size_across_variants as usize;
        let obj_ptr = heap_alloc(this.heap, total_size, *descriptor_id)?;
        // SAFETY: the allocation has enough size to write the tag.
        unsafe { write_enum_tag(obj_ptr, variant_index as u64) };
        // SAFETY: the variant body lives at this offset within the allocation.
        let data_ptr = unsafe { obj_ptr.add(ENUM_DATA_OFFSET) };
        Ok(VariantSite {
            layouts: this.layouts,
            heap: this.heap,
            obj_ptr,
            data_ptr,
            variant_layout,
            slot: this.dst,
        })
    }
}

/// A freshly allocated enum object awaiting its variant body.
struct VariantSite<'a, L: ?Sized> {
    layouts: &'a L,
    heap: &'a mut Heap,
    obj_ptr: *mut u8,
    data_ptr: *mut u8,
    variant_layout: &'a ValueLayout,
    slot: *mut u8,
}

/// Writes each element of a sequence into a pre-allocated vector object.
struct SeqPlacer<'a, L: ?Sized> {
    layouts: &'a L,
    heap: &'a mut Heap,
    elem_layout: &'a ValueLayout,
    /// The vector object; null for the empty vector.
    vec_ptr: *mut u8,
    /// The pointer slot to fill once every element is written.
    dst: *mut u8,
    expected: usize,
    written: usize,
}

impl<L: LayoutProvider + ?Sized> ser::SerializeSeq for SeqPlacer<'_, L> {
    type Error = PlaceError;
    type Ok = ();

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), PlaceError> {
        if self.written >= self.expected {
            return Err(mismatch("more sequence elements than the declared length"));
        }
        // SAFETY: the data region was allocated for `expected` elements and
        // `written < expected`.
        let elem_dst = unsafe {
            self.vec_ptr
                .add(VEC_DATA_OFFSET + self.written * self.elem_layout.size as usize)
        };
        value.serialize(Placer {
            layouts: self.layouts,
            heap: self.heap,
            layout: self.elem_layout,
            dst: elem_dst,
        })?;
        self.written += 1;
        Ok(())
    }

    fn end(self) -> Result<(), PlaceError> {
        if self.written != self.expected {
            return Err(mismatch("fewer sequence elements than the declared length"));
        }
        // SAFETY: `dst` is writable for the vector's pointer slot.
        unsafe { write_ptr(self.dst, 0usize, self.vec_ptr) };
        Ok(())
    }
}

/// Writes a struct's (or enum variant body's) fields in declaration order.
struct FieldsPlacer<'a, L: ?Sized> {
    layouts: &'a L,
    heap: &'a mut Heap,
    fields: &'a [FieldValueLayout],
    /// Base of the field region: the value's slot, or an enum's data region.
    base: *mut u8,
    next: usize,
    /// For an enum variant: the object and the pointer slot to link at the end.
    finish: Option<(*mut u8, *mut u8)>,
}

impl<L: LayoutProvider + ?Sized> FieldsPlacer<'_, L> {
    fn place_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), PlaceError> {
        let field = self
            .fields
            .get(self.next)
            .ok_or_else(|| mismatch("more fields than the target struct declares"))?;
        let layout = self.layouts.layout(field.id).ok_or_else(missing_layout)?;
        // SAFETY: a field offset lies within the field region, which was
        // sized for the whole struct.
        let dst = unsafe { self.base.add(field.offset as usize) };
        value.serialize(Placer {
            layouts: self.layouts,
            heap: self.heap,
            layout,
            dst,
        })?;
        self.next += 1;
        Ok(())
    }

    fn finish(self) -> Result<(), PlaceError> {
        if self.next != self.fields.len() {
            return Err(mismatch("fewer fields than the target struct declares"));
        }
        if let Some((obj_ptr, slot)) = self.finish {
            // SAFETY: `slot` is writable for the enum's pointer slot.
            unsafe { write_ptr(slot, 0usize, obj_ptr) };
        }
        Ok(())
    }
}

impl<L: LayoutProvider + ?Sized> ser::SerializeStruct for FieldsPlacer<'_, L> {
    type Error = PlaceError;
    type Ok = ();

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<(), PlaceError> {
        self.place_field(value)
    }

    fn end(self) -> Result<(), PlaceError> {
        self.finish()
    }
}

impl<L: LayoutProvider + ?Sized> ser::SerializeStructVariant for FieldsPlacer<'_, L> {
    type Error = PlaceError;
    type Ok = ();

    fn serialize_field<T: Serialize + ?Sized>(
        &mut self,
        _key: &'static str,
        value: &T,
    ) -> Result<(), PlaceError> {
        self.place_field(value)
    }

    fn end(self) -> Result<(), PlaceError> {
        self.finish()
    }
}

impl<L: LayoutProvider + ?Sized> ser::SerializeTupleStruct for FieldsPlacer<'_, L> {
    type Error = PlaceError;
    type Ok = ();

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), PlaceError> {
        self.place_field(value)
    }

    fn end(self) -> Result<(), PlaceError> {
        self.finish()
    }
}

impl<L: LayoutProvider + ?Sized> ser::SerializeTupleVariant for FieldsPlacer<'_, L> {
    type Error = PlaceError;
    type Ok = ();

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), PlaceError> {
        self.place_field(value)
    }

    fn end(self) -> Result<(), PlaceError> {
        self.finish()
    }
}

/// A tuple either mirrors a positional struct or, for `[u8; N]` (how a
/// 32-byte address serializes), spells out a fixed-size scalar byte by byte.
enum TuplePlacer<'a, L: ?Sized> {
    Fields(FieldsPlacer<'a, L>),
    Bytes { dst: *mut u8, remaining: usize },
}

impl<L: LayoutProvider + ?Sized> ser::SerializeTuple for TuplePlacer<'_, L> {
    type Error = PlaceError;
    type Ok = ();

    fn serialize_element<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), PlaceError> {
        match self {
            TuplePlacer::Fields(fields) => fields.place_field(value),
            TuplePlacer::Bytes { dst, remaining } => {
                if *remaining == 0 {
                    return Err(mismatch("more tuple elements than the scalar's size"));
                }
                value.serialize(ByteSink { dst: *dst })?;
                // SAFETY: `remaining > 0` bytes of the scalar slot are left.
                *dst = unsafe { dst.add(1) };
                *remaining -= 1;
                Ok(())
            },
        }
    }

    fn end(self) -> Result<(), PlaceError> {
        match self {
            TuplePlacer::Fields(fields) => fields.finish(),
            TuplePlacer::Bytes { remaining, .. } => {
                if remaining != 0 {
                    return Err(mismatch("fewer tuple elements than the scalar's size"));
                }
                Ok(())
            },
        }
    }
}

impl<L: LayoutProvider + ?Sized> ser::SerializeTupleStruct for TuplePlacer<'_, L> {
    type Error = PlaceError;
    type Ok = ();

    fn serialize_field<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), PlaceError> {
        ser::SerializeTuple::serialize_element(self, value)
    }

    fn end(self) -> Result<(), PlaceError> {
        ser::SerializeTuple::end(self)
    }
}

/// Accepts exactly one `u8` and writes it at `dst`: the element serializer of
/// the `[u8; N]`-as-scalar tuple form.
struct ByteSink {
    dst: *mut u8,
}

impl ser::Serializer for ByteSink {
    type Error = PlaceError;
    type Ok = ();
    type SerializeMap = Impossible<(), PlaceError>;
    type SerializeSeq = Impossible<(), PlaceError>;
    type SerializeStruct = Impossible<(), PlaceError>;
    type SerializeStructVariant = Impossible<(), PlaceError>;
    type SerializeTuple = Impossible<(), PlaceError>;
    type SerializeTupleStruct = Impossible<(), PlaceError>;
    type SerializeTupleVariant = Impossible<(), PlaceError>;

    fn serialize_u8(self, v: u8) -> Result<(), PlaceError> {
        // SAFETY: `dst` points into the scalar slot, within its size.
        unsafe { std::ptr::write(self.dst, v) };
        Ok(())
    }

    fn is_human_readable(&self) -> bool {
        false
    }

    fn serialize_i128(self, _: i128) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_u128(self, _: u128) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_bool(self, _: bool) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_i8(self, _: i8) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_i16(self, _: i16) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_i32(self, _: i32) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_i64(self, _: i64) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_u16(self, _: u16) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_u32(self, _: u32) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_u64(self, _: u64) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_f32(self, _: f32) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_f64(self, _: f64) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_char(self, _: char) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_str(self, _: &str) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_bytes(self, _: &[u8]) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_none(self) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_some<T: Serialize + ?Sized>(self, _: &T) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_unit(self) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
    ) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<(), PlaceError> {
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: &T,
    ) -> Result<(), PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_seq(self, _: Option<usize>) -> Result<Self::SerializeSeq, PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_tuple(self, _: usize) -> Result<Self::SerializeTuple, PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_tuple_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleStruct, PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeTupleVariant, PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_struct(
        self,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStruct, PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        _: u32,
        _: &'static str,
        _: usize,
    ) -> Result<Self::SerializeStructVariant, PlaceError> {
        Err(mismatch("a scalar byte array may only contain bytes"))
    }
}

impl<'a, L: LayoutProvider + ?Sized> ser::Serializer for Placer<'a, L> {
    type Error = PlaceError;
    type Ok = ();
    type SerializeMap = Impossible<(), PlaceError>;
    type SerializeSeq = SeqPlacer<'a, L>;
    type SerializeStruct = FieldsPlacer<'a, L>;
    type SerializeStructVariant = FieldsPlacer<'a, L>;
    type SerializeTuple = TuplePlacer<'a, L>;
    type SerializeTupleStruct = TuplePlacer<'a, L>;
    type SerializeTupleVariant = FieldsPlacer<'a, L>;

    fn is_human_readable(&self) -> bool {
        // Match BCS, so types that pick their representation by format (e.g.
        // `AccountAddress`) serialize identically here and there.
        false
    }

    fn serialize_bool(self, v: bool) -> Result<(), PlaceError> {
        let this = self.unwrap_singletons()?;
        if !matches!(this.layout.kind, LayoutKind::Bool) {
            return Err(mismatch(format!(
                "a bool against a {}",
                kind_name(&this.layout.kind)
            )));
        }
        // SAFETY: `dst` is writable for the 1-byte bool slot.
        unsafe { std::ptr::write(this.dst, v as u8) };
        Ok(())
    }

    fn serialize_u8(self, v: u8) -> Result<(), PlaceError> {
        self.place_int(false, &v.to_le_bytes())
    }

    fn serialize_u16(self, v: u16) -> Result<(), PlaceError> {
        self.place_int(false, &v.to_le_bytes())
    }

    fn serialize_u32(self, v: u32) -> Result<(), PlaceError> {
        self.place_int(false, &v.to_le_bytes())
    }

    fn serialize_u64(self, v: u64) -> Result<(), PlaceError> {
        self.place_int(false, &v.to_le_bytes())
    }

    fn serialize_i8(self, v: i8) -> Result<(), PlaceError> {
        self.place_int(true, &v.to_le_bytes())
    }

    fn serialize_i16(self, v: i16) -> Result<(), PlaceError> {
        self.place_int(true, &v.to_le_bytes())
    }

    fn serialize_i32(self, v: i32) -> Result<(), PlaceError> {
        self.place_int(true, &v.to_le_bytes())
    }

    fn serialize_i64(self, v: i64) -> Result<(), PlaceError> {
        self.place_int(true, &v.to_le_bytes())
    }

    fn serialize_u128(self, v: u128) -> Result<(), PlaceError> {
        self.place_int(false, &v.to_le_bytes())
    }

    fn serialize_i128(self, v: i128) -> Result<(), PlaceError> {
        self.place_int(true, &v.to_le_bytes())
    }

    fn serialize_f32(self, _: f32) -> Result<(), PlaceError> {
        Err(mismatch("Move has no floating-point values"))
    }

    fn serialize_f64(self, _: f64) -> Result<(), PlaceError> {
        Err(mismatch("Move has no floating-point values"))
    }

    fn serialize_char(self, _: char) -> Result<(), PlaceError> {
        Err(mismatch("Move has no char values"))
    }

    fn serialize_str(self, v: &str) -> Result<(), PlaceError> {
        self.place_bytes(v.as_bytes())
    }

    fn serialize_bytes(self, v: &[u8]) -> Result<(), PlaceError> {
        self.place_bytes(v)
    }

    // An `Option` mirrors Move's `0x1::option::Option` — today the two-variant
    // `None`/`Some` enum, historically a one-field struct holding a zero-or-
    // one-element vector. Both encode to the same BCS, so both are accepted.
    fn serialize_none(self) -> Result<(), PlaceError> {
        let this = self.unwrap_singletons()?;
        match &this.layout.kind {
            LayoutKind::Vector { .. } => {
                // The empty vector is the null pointer.
                // SAFETY: `dst` is writable for the vector's pointer slot.
                unsafe { write_ptr(this.dst, 0usize, std::ptr::null()) };
                Ok(())
            },
            LayoutKind::FrozenEnum { .. } => {
                let site = this.begin_variant(0)?;
                if site.variant_layout.size != 0 {
                    return Err(mismatch("`None` against a variant with fields"));
                }
                // SAFETY: `slot` is writable for the enum's pointer slot.
                unsafe { write_ptr(site.slot, 0usize, site.obj_ptr) };
                Ok(())
            },
            kind => Err(mismatch(format!("an Option against a {}", kind_name(kind)))),
        }
    }

    fn serialize_some<T: Serialize + ?Sized>(self, value: &T) -> Result<(), PlaceError> {
        let this = self.unwrap_singletons()?;
        match &this.layout.kind {
            LayoutKind::Vector {
                elem_id,
                descriptor_id,
            } => {
                let elem_layout = this.layouts.layout(*elem_id).ok_or_else(missing_layout)?;
                let descriptor_id = *descriptor_id;
                let vec_ptr = alloc_vector(this.heap, 1, elem_layout.size as usize, descriptor_id)?;
                // SAFETY: the data region was allocated for one element.
                let elem_dst = unsafe { vec_ptr.add(VEC_DATA_OFFSET) };
                value.serialize(Placer {
                    layouts: this.layouts,
                    heap: this.heap,
                    layout: elem_layout,
                    dst: elem_dst,
                })?;
                // SAFETY: `dst` is writable for the vector's pointer slot.
                unsafe { write_ptr(this.dst, 0usize, vec_ptr) };
                Ok(())
            },
            LayoutKind::FrozenEnum { .. } => {
                let site = this.begin_variant(1)?;
                value.serialize(Placer {
                    layouts: site.layouts,
                    heap: site.heap,
                    layout: site.variant_layout,
                    dst: site.data_ptr,
                })?;
                // SAFETY: `slot` is writable for the enum's pointer slot.
                unsafe { write_ptr(site.slot, 0usize, site.obj_ptr) };
                Ok(())
            },
            kind => Err(mismatch(format!("an Option against a {}", kind_name(kind)))),
        }
    }

    fn serialize_unit(self) -> Result<(), PlaceError> {
        let this = self.unwrap_singletons()?;
        match &this.layout.kind {
            LayoutKind::Struct { fields } if fields.is_empty() => Ok(()),
            kind => Err(mismatch(format!("a unit against a {}", kind_name(kind)))),
        }
    }

    fn serialize_unit_struct(self, _: &'static str) -> Result<(), PlaceError> {
        self.serialize_unit()
    }

    fn serialize_unit_variant(
        self,
        _: &'static str,
        variant_index: u32,
        _: &'static str,
    ) -> Result<(), PlaceError> {
        let site = self.begin_variant(variant_index)?;
        if site.variant_layout.size != 0 {
            return Err(mismatch("a unit variant against a variant with fields"));
        }
        // SAFETY: `slot` is writable for the enum's pointer slot.
        unsafe { write_ptr(site.slot, 0usize, site.obj_ptr) };
        Ok(())
    }

    fn serialize_newtype_struct<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        value: &T,
    ) -> Result<(), PlaceError> {
        // BCS-transparent, like a `#[serde(transparent)]` wrapper.
        value.serialize(self)
    }

    fn serialize_newtype_variant<T: Serialize + ?Sized>(
        self,
        _: &'static str,
        variant_index: u32,
        _: &'static str,
        value: &T,
    ) -> Result<(), PlaceError> {
        let site = self.begin_variant(variant_index)?;
        value.serialize(Placer {
            layouts: site.layouts,
            heap: site.heap,
            layout: site.variant_layout,
            dst: site.data_ptr,
        })?;
        // SAFETY: `slot` is writable for the enum's pointer slot.
        unsafe { write_ptr(site.slot, 0usize, site.obj_ptr) };
        Ok(())
    }

    fn serialize_seq(self, len: Option<usize>) -> Result<Self::SerializeSeq, PlaceError> {
        let len = len.ok_or_else(|| mismatch("a sequence must declare its length up front"))?;
        let this = self.unwrap_singletons()?;
        let LayoutKind::Vector {
            elem_id,
            descriptor_id,
        } = &this.layout.kind
        else {
            return Err(mismatch(format!(
                "a sequence against a {}",
                kind_name(&this.layout.kind)
            )));
        };
        let elem_layout = this.layouts.layout(*elem_id).ok_or_else(missing_layout)?;
        let vec_ptr = if len == 0 {
            // The empty vector is the null pointer, written at `end()`.
            std::ptr::null_mut()
        } else {
            alloc_vector(this.heap, len, elem_layout.size as usize, *descriptor_id)?
        };
        Ok(SeqPlacer {
            layouts: this.layouts,
            heap: this.heap,
            elem_layout,
            vec_ptr,
            dst: this.dst,
            expected: len,
            written: 0,
        })
    }

    fn serialize_tuple(self, len: usize) -> Result<Self::SerializeTuple, PlaceError> {
        let this = self.unwrap_singletons()?;
        // `[u8; N]` (e.g. an address's inner bytes) serializes as a tuple of
        // `N` bytes: against a scalar of exactly that size, write it byte by
        // byte. Any other tuple mirrors a positional struct.
        match &this.layout.kind {
            LayoutKind::Address | LayoutKind::UnsignedInt | LayoutKind::SignedInt
                if this.layout.size as usize == len =>
            {
                Ok(TuplePlacer::Bytes {
                    dst: this.dst,
                    remaining: len,
                })
            },
            LayoutKind::Struct { fields } if fields.len() == len => {
                Ok(TuplePlacer::Fields(FieldsPlacer {
                    layouts: this.layouts,
                    heap: this.heap,
                    fields,
                    base: this.dst,
                    next: 0,
                    finish: None,
                }))
            },
            kind => Err(mismatch(format!(
                "a {len}-element tuple against a {}",
                kind_name(kind)
            ))),
        }
    }

    fn serialize_tuple_struct(
        self,
        _: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleStruct, PlaceError> {
        self.serialize_tuple(len)
    }

    fn serialize_tuple_variant(
        self,
        _: &'static str,
        variant_index: u32,
        _: &'static str,
        len: usize,
    ) -> Result<Self::SerializeTupleVariant, PlaceError> {
        let site = self.begin_variant(variant_index)?;
        let LayoutKind::Struct { fields } = &site.variant_layout.kind else {
            return Err(mismatch("a tuple variant against a field-less variant"));
        };
        if fields.len() != len {
            return Err(mismatch("variant field counts differ"));
        }
        Ok(FieldsPlacer {
            layouts: site.layouts,
            heap: site.heap,
            fields,
            base: site.data_ptr,
            next: 0,
            finish: Some((site.obj_ptr, site.slot)),
        })
    }

    fn serialize_map(self, _: Option<usize>) -> Result<Self::SerializeMap, PlaceError> {
        Err(mismatch("Move has no map values"))
    }

    fn serialize_struct(
        self,
        _: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStruct, PlaceError> {
        match &self.layout.kind {
            LayoutKind::Struct { fields } if fields.len() == len => Ok(FieldsPlacer {
                layouts: self.layouts,
                heap: self.heap,
                fields,
                base: self.dst,
                next: 0,
                finish: None,
            }),
            kind => Err(mismatch(format!(
                "a {len}-field struct against a {}",
                kind_name(kind)
            ))),
        }
    }

    fn serialize_struct_variant(
        self,
        _: &'static str,
        variant_index: u32,
        _: &'static str,
        len: usize,
    ) -> Result<Self::SerializeStructVariant, PlaceError> {
        let site = self.begin_variant(variant_index)?;
        let LayoutKind::Struct { fields } = &site.variant_layout.kind else {
            return Err(mismatch("a struct variant against a field-less variant"));
        };
        if fields.len() != len {
            return Err(mismatch("variant field counts differ"));
        }
        Ok(FieldsPlacer {
            layouts: site.layouts,
            heap: site.heap,
            fields,
            base: site.data_ptr,
            next: 0,
            finish: Some((site.obj_ptr, site.slot)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mono_move_core::{
        intern_type_tag, reserved_layout_id, types::Type, DescriptorId, LayoutFlags, LayoutId,
    };
    use mono_move_global_context::{ExecutionGuard, GlobalContext};
    use move_core_types::{
        account_address::AccountAddress,
        identifier::Identifier,
        language_storage::{StructTag, TypeTag},
    };

    /// A pointer-slot layout (vector, enum): 8 bytes, data-dependent BCS size.
    fn ptr_layout(kind: LayoutKind) -> ValueLayout {
        ValueLayout::new(8, 8, None, LayoutFlags::empty(), kind)
    }

    fn struct_layout(size: u32, align: u32, fields: Vec<FieldValueLayout>) -> ValueLayout {
        ValueLayout::new(
            size,
            align,
            None,
            LayoutFlags::empty(),
            LayoutKind::Struct {
                fields: fields.into_boxed_slice(),
            },
        )
    }

    fn field(offset: u32, id: LayoutId) -> FieldValueLayout {
        FieldValueLayout { offset, id }
    }

    fn tag(module: &str, name: &str, type_args: Vec<TypeTag>) -> TypeTag {
        TypeTag::Struct(Box::new(StructTag {
            address: AccountAddress::ONE,
            module: Identifier::new(module).unwrap(),
            name: Identifier::new(name).unwrap(),
            type_args,
        }))
    }

    fn reserved(ty: &Type) -> LayoutId {
        reserved_layout_id(ty).expect("reserved layout")
    }

    /// Publishes the layout for `vector<elem_tag>` and returns its type.
    fn publish_vector(
        guard: &ExecutionGuard<'_>,
        elem_tag: &TypeTag,
        elem_id: LayoutId,
    ) -> InternedType {
        let ty = intern_type_tag(&TypeTag::Vector(Box::new(elem_tag.clone())), guard).unwrap();
        guard.publish_layout(
            ty,
            ptr_layout(LayoutKind::Vector {
                elem_id,
                descriptor_id: DescriptorId(0),
            }),
        );
        ty
    }

    /// Publishes an `Option<elem>` mirroring the stdlib's `None`/`Some` enum.
    fn publish_option(
        guard: &ExecutionGuard<'_>,
        elem_tag: &TypeTag,
        elem_id: LayoutId,
        elem_size: u32,
    ) -> InternedType {
        let ty = intern_type_tag(&tag("option", "Option", vec![elem_tag.clone()]), guard).unwrap();
        let variants = guard.publish_variant_layouts(ty, vec![
            struct_layout(0, 1, vec![]),
            struct_layout(elem_size, elem_size.max(1), vec![field(0, elem_id)]),
        ]);
        guard.publish_layout(
            ty,
            ptr_layout(LayoutKind::FrozenEnum {
                descriptor_id: DescriptorId(0),
                variants,
                max_size_across_variants: 8 + elem_size,
            }),
        );
        ty
    }

    /// Places `value` directly and via the BCS path, and checks both agree
    /// with the value's BCS encoding when serialized back.
    fn check_place<T: Serialize>(guard: &ExecutionGuard<'_>, ty: InternedType, value: &T) {
        let bytes = bcs::to_bytes(value).expect("value BCS-encodes");
        let mut placed_heap = Heap::new(1 << 20);
        let mut decoded_heap = Heap::new(1 << 20);
        let mut placed_slot = [0u8; 48];
        let mut decoded_slot = [0u8; 48];
        // SAFETY: the slots are wider than any test type's in-memory size.
        unsafe {
            place_into(guard, &mut placed_heap, ty, value, placed_slot.as_mut_ptr())
                .expect("place_into succeeds");
            crate::value_utils::deserialize_into(
                guard,
                &mut decoded_heap,
                ty,
                &bytes,
                decoded_slot.as_mut_ptr(),
            )
            .expect("deserialize_into succeeds");
        }
        // SAFETY: the slots hold fully initialized values of `ty`, and both
        // heaps stay alive across the reads.
        let (placed, decoded) = unsafe {
            (
                crate::value_utils::serialize(guard, placed_slot.as_ptr(), ty)
                    .expect("placed value serializes"),
                crate::value_utils::serialize(guard, decoded_slot.as_ptr(), ty)
                    .expect("decoded value serializes"),
            )
        };
        assert_eq!(placed, bytes, "direct placement diverges from the BCS path");
        assert_eq!(decoded, bytes, "BCS placement does not round-trip");
    }

    #[test]
    fn places_primitives() {
        let ctx = GlobalContext::with_num_execution_workers(1);
        let guard = ctx.try_execution_context(0).unwrap();
        check_place(
            &guard,
            intern_type_tag(&TypeTag::U8, &guard).unwrap(),
            &42u8,
        );
        check_place(
            &guard,
            intern_type_tag(&TypeTag::U64, &guard).unwrap(),
            &u64::MAX,
        );
        check_place(
            &guard,
            intern_type_tag(&TypeTag::U128, &guard).unwrap(),
            &(u128::MAX - 7),
        );
        let bool_ty = intern_type_tag(&TypeTag::Bool, &guard).unwrap();
        check_place(&guard, bool_ty, &true);
        check_place(&guard, bool_ty, &false);
        check_place(
            &guard,
            intern_type_tag(&TypeTag::Address, &guard).unwrap(),
            &AccountAddress::from_hex_literal("0xabcdef1").unwrap(),
        );
    }

    #[test]
    fn places_vectors() {
        let ctx = GlobalContext::with_num_execution_workers(1);
        let guard = ctx.try_execution_context(0).unwrap();
        let vec_u64 = publish_vector(&guard, &TypeTag::U64, reserved(&Type::U64));
        check_place(&guard, vec_u64, &vec![1u64, 2, u64::MAX]);
        check_place(&guard, vec_u64, &Vec::<u64>::new());
        let vec_u8 = publish_vector(&guard, &TypeTag::U8, reserved(&Type::U8));
        check_place(&guard, vec_u8, &vec![7u8; 300]);
        let vec_addr = publish_vector(&guard, &TypeTag::Address, reserved(&Type::Address));
        check_place(&guard, vec_addr, &vec![
            AccountAddress::ONE,
            AccountAddress::from_hex_literal("0xcafe").unwrap(),
        ]);
    }

    #[test]
    fn places_nested_vectors() {
        let ctx = GlobalContext::with_num_execution_workers(1);
        let guard = ctx.try_execution_context(0).unwrap();
        let vec_u8_tag = TypeTag::Vector(Box::new(TypeTag::U8));
        let vec_u8 = publish_vector(&guard, &TypeTag::U8, reserved(&Type::U8));
        let vec_u8_id = guard.layout_id(vec_u8).unwrap();
        let vec_vec_u8 = publish_vector(&guard, &vec_u8_tag, vec_u8_id);
        check_place(&guard, vec_vec_u8, &vec![vec![1u8, 2], vec![], vec![3u8]]);
    }

    #[test]
    fn places_options_as_enums() {
        let ctx = GlobalContext::with_num_execution_workers(1);
        let guard = ctx.try_execution_context(0).unwrap();
        let opt_u64 = publish_option(&guard, &TypeTag::U64, reserved(&Type::U64), 8);
        check_place(&guard, opt_u64, &Some(99u64));
        check_place(&guard, opt_u64, &None::<u64>);

        let vec_u8_tag = TypeTag::Vector(Box::new(TypeTag::U8));
        let vec_u8 = publish_vector(&guard, &TypeTag::U8, reserved(&Type::U8));
        let vec_u8_id = guard.layout_id(vec_u8).unwrap();
        let opt_vec_u8 = publish_option(&guard, &vec_u8_tag, vec_u8_id, 8);
        check_place(&guard, opt_vec_u8, &Some(vec![5u8, 6, 7]));
        check_place(&guard, opt_vec_u8, &None::<Vec<u8>>);
    }

    #[test]
    fn places_strings_through_singleton_structs() {
        let ctx = GlobalContext::with_num_execution_workers(1);
        let guard = ctx.try_execution_context(0).unwrap();
        // Move's `0x1::string::String`: a one-field struct holding the bytes.
        let vec_u8 = publish_vector(&guard, &TypeTag::U8, reserved(&Type::U8));
        let vec_u8_id = guard.layout_id(vec_u8).unwrap();
        let string_ty = intern_type_tag(&tag("string", "String", vec![]), &guard).unwrap();
        guard.publish_layout(string_ty, struct_layout(8, 8, vec![field(0, vec_u8_id)]));
        check_place(&guard, string_ty, &"hello Move".to_string());
    }

    /// A mirror of the validation-args shape: a struct variant mixing scalars,
    /// options, a nested enum, and vectors.
    #[derive(Serialize)]
    enum TestProtector {
        Nonce(u64),
        SequenceNumber(u64),
    }

    #[derive(Serialize)]
    enum TestArgs {
        V1 {
            flag: bool,
            key: Option<Vec<u8>>,
            protector: TestProtector,
            addrs: Vec<AccountAddress>,
            price: u64,
        },
    }

    #[test]
    fn places_a_validation_args_shape() {
        let ctx = GlobalContext::with_num_execution_workers(1);
        let guard = ctx.try_execution_context(0).unwrap();

        let vec_u8 = publish_vector(&guard, &TypeTag::U8, reserved(&Type::U8));
        let vec_u8_id = guard.layout_id(vec_u8).unwrap();
        let vec_u8_tag = TypeTag::Vector(Box::new(TypeTag::U8));
        let opt_vec_u8 = publish_option(&guard, &vec_u8_tag, vec_u8_id, 8);
        let opt_vec_u8_id = guard.layout_id(opt_vec_u8).unwrap();
        let vec_addr = publish_vector(&guard, &TypeTag::Address, reserved(&Type::Address));
        let vec_addr_id = guard.layout_id(vec_addr).unwrap();

        let protector_ty = intern_type_tag(&tag("m", "Protector", vec![]), &guard).unwrap();
        let u64_variant = || struct_layout(8, 8, vec![field(0, reserved(&Type::U64))]);
        let protector_variants =
            guard.publish_variant_layouts(protector_ty, vec![u64_variant(), u64_variant()]);
        guard.publish_layout(
            protector_ty,
            ptr_layout(LayoutKind::FrozenEnum {
                descriptor_id: DescriptorId(0),
                variants: protector_variants,
                max_size_across_variants: 16,
            }),
        );
        let protector_id = guard.layout_id(protector_ty).unwrap();

        // V1 { flag @0, key @8, protector @16, addrs @24, price @32 }.
        let args_ty = intern_type_tag(&tag("m", "Args", vec![]), &guard).unwrap();
        let v1 = struct_layout(40, 8, vec![
            field(0, reserved(&Type::Bool)),
            field(8, opt_vec_u8_id),
            field(16, protector_id),
            field(24, vec_addr_id),
            field(32, reserved(&Type::U64)),
        ]);
        let args_variants = guard.publish_variant_layouts(args_ty, vec![v1]);
        guard.publish_layout(
            args_ty,
            ptr_layout(LayoutKind::FrozenEnum {
                descriptor_id: DescriptorId(0),
                variants: args_variants,
                max_size_across_variants: 48,
            }),
        );

        for protector in [TestProtector::Nonce(7), TestProtector::SequenceNumber(11)] {
            check_place(&guard, args_ty, &TestArgs::V1 {
                flag: true,
                key: Some(vec![1, 2, 3]),
                protector,
                addrs: vec![AccountAddress::TEN, AccountAddress::ONE],
                price: 100,
            });
        }
        check_place(&guard, args_ty, &TestArgs::V1 {
            flag: false,
            key: None,
            protector: TestProtector::Nonce(0),
            addrs: vec![],
            price: 0,
        });
    }

    #[test]
    fn rejects_shape_mismatches() {
        let ctx = GlobalContext::with_num_execution_workers(1);
        let guard = ctx.try_execution_context(0).unwrap();
        let u64_ty = intern_type_tag(&TypeTag::U64, &guard).unwrap();
        let mut heap = Heap::new(1 << 20);
        let mut slot = [0u8; 48];
        // SAFETY: the slot is wider than any test type's in-memory size.
        unsafe {
            // Wrong integer width.
            place_into(&guard, &mut heap, u64_ty, &1u32, slot.as_mut_ptr())
                .expect_err("a u32 must not place as u64");
            // A sequence against a scalar.
            place_into(&guard, &mut heap, u64_ty, &vec![1u64], slot.as_mut_ptr())
                .expect_err("a vector must not place as u64");
            // An Option against a scalar.
            place_into(&guard, &mut heap, u64_ty, &Some(1u64), slot.as_mut_ptr())
                .expect_err("an Option must not place as u64");
        }
    }
}
