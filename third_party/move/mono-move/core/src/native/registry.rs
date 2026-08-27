// Copyright (c) Aptos Foundation
// Licensed pursuant to the Innovation-Enabling Source Code License, available at https://github.com/aptos-labs/aptos-core/blob/main/LICENSE

//! Native function registry: a lookup table the VM uses to resolve a
//! native function from either its fully-qualified name (during
//! specialization) or its [`NativeIdx`] (at runtime dispatch).
//!
//! The registry is split into two aligned halves that share [`NativeIdx`]
//! positions:
//! - [`NativeNameTable`] maps arena-interned names to indices. It is
//!   independent of the native context family, so it can live in the global
//!   context and be rebuilt each arena epoch.
//! - The function table (raw fn pointers, family-typed) lives with the runtime.
//!
//! Both halves are built from the same list of [`NativeDescriptor`]s in the
//! same order, so a [`NativeIdx`] names the same native in each.

use super::context::NativeContext;
use crate::{
    interner::{InternedIdentifier, InternedModuleId},
    native::NativeStatus,
    types::{InternedType, InternedTypeList},
    VMResult,
};
use move_core_types::account_address::AccountAddress;
use shared_dsa::UnorderedMap;
use thiserror::Error;

/// Index into the natives registry's table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct NativeIdx(pub u32);

/// Key under which a native is registered in a [`NativeNameTable`].
///
/// A native is either a template that serves every instantiation, or a body
/// specialized to one concrete instantiation. The two variants let
/// type-agnostic natives register once while type-sensitive natives register a
/// separate body per concrete type. Resolution tries the monomorphic key first
/// and falls back to the polymorphic one (see [`NativeNameTable::resolve`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum NativeName {
    /// One implementation for all instantiations.
    Polymorphic {
        module: InternedModuleId,
        function: InternedIdentifier,
    },
    /// Implementation specialized to one concrete instantiation, matched only
    /// when the call's type arguments equal `ty_args`.
    Monomorphic {
        module: InternedModuleId,
        function: InternedIdentifier,
        ty_args: InternedTypeList,
    },
}

impl NativeName {
    /// The module the native is declared in.
    pub fn module(&self) -> InternedModuleId {
        match self {
            NativeName::Polymorphic { module, .. } | NativeName::Monomorphic { module, .. } => {
                *module
            },
        }
    }
}

/// Describes a family of [`NativeContext`] types indexed by a lifetime.
///
/// See [`NativeFunction`] for why this is needed.
pub trait NativeContextFamily {
    /// The native context type for a per-call borrow of lifetime `'a`.
    type Of<'a>: NativeContext + 'a;
}

/// A native function pointer stored in the runtime's function table.
///
/// It is parametric over not just a single context type, but an entire family
/// of context types ([`NativeContextFamily`]) indexed by a lifetime (the
/// lifetime of the borrows of VM components like the gas meter, determined at
/// individual native call sites). Without this, native functions could not
/// share one table, since that would mandate a fixed lifetime.
///
/// This is a plain `fn` pointer, not a boxed closure: the 85 native bodies are
/// generic free functions (`fn native_x<C: NativeContext>(ctx: &C)`), and a
/// small generic wrapper (see the `native_entry!` macro in `mono-move-natives`)
/// coerces each to this higher-ranked pointer. Fn pointers are `Copy` and
/// always `Send + Sync`.
pub type NativeFunction<F> =
    for<'a> fn(&<F as NativeContextFamily>::Of<'a>) -> VMResult<NativeStatus>;

/// How a native is dispatched against a call's type arguments.
///
/// A native that serves every instantiation is [`Dispatch::Polymorphic`]; one
/// specialized to a single concrete instantiation is [`Dispatch::Monomorphic`]
/// and carries that instantiation's type arguments as [`TypeArgs`].
///
/// This lives here (not with the interned [`NativeName`] keys) because native
/// descriptors are built statically, before any arena or [`InternedType`]
/// exists.
#[derive(Clone, Copy)]
pub enum Dispatch {
    Polymorphic,
    Monomorphic(TypeArgs),
}

/// Type arguments of a monomorphic native. Monomorphic natives take zero or one
/// type argument today; a future native needing more forces a new variant here
/// rather than silently widening.
///
/// The single type argument is a `&'static InternedType`, which must be a
/// canonical primitive constant (e.g. [`U64_TY`]). This bound is load-bearing:
/// arena-interned types are recreated every epoch with fresh pointers, so an
/// epoch-scoped `InternedType` must never enter a process-static descriptor
/// table. Only the `from_static` primitive constants — whose pointers survive
/// arena resets — are admissible. The name table converts a [`TypeArgs`] into an
/// arena `InternedTypeList` when it is built, matching how the specializer
/// builds a call site's type arguments so pointer identity holds.
///
/// [`U64_TY`]: crate::types::U64_TY
#[derive(Clone, Copy)]
pub enum TypeArgs {
    Empty,
    Singleton(&'static InternedType),
}

/// A family-independent description of one native registration: its qualified
/// name parts and its dispatch kind. Building a [`NativeNameTable`] interns
/// these into the current arena. The function pointer is stored separately (it
/// is family-typed) and shares [`NativeIdx`] positions with this list.
pub struct NativeDescriptor {
    pub address: AccountAddress,
    pub module: &'static str,
    pub function: &'static str,
    pub dispatch: Dispatch,
}

/// Resolves a native call to its [`NativeIdx`] from the callee's qualified name
/// and the call's concrete type arguments.
pub trait NativeResolver {
    fn resolve(
        &self,
        module: InternedModuleId,
        function: InternedIdentifier,
        ty_args: InternedTypeList,
    ) -> Option<NativeIdx>;
}

/// A [`NativeResolver`] that resolves nothing -- useful for tests and simulations that
/// don't have any natives.
pub struct NoNatives;

impl NativeResolver for NoNatives {
    fn resolve(
        &self,
        _module: InternedModuleId,
        _function: InternedIdentifier,
        _ty_args: InternedTypeList,
    ) -> Option<NativeIdx> {
        None
    }
}

#[derive(Debug, Error)]
pub enum NativeRegistryError {
    #[error("native already registered under this name")]
    DuplicateName,
}

/// Maps native names to their [`NativeIdx`] and back.
///
/// Independent of the native context family: it holds only arena-interned
/// names, so it can live in the global context and be rebuilt each arena epoch.
/// The parallel function table (family-typed) lives with the runtime; the two
/// share [`NativeIdx`] positions and must be built from the same descriptor
/// list in the same order.
pub struct NativeNameTable {
    /// Name registered at each [`NativeIdx`] (index = position).
    names: Vec<NativeName>,
    /// Reverse map used to resolve a name to its index.
    by_name: UnorderedMap<NativeName, NativeIdx>,
}

impl NativeNameTable {
    /// Creates an empty name table.
    pub fn new() -> Self {
        Self {
            names: Vec::new(),
            by_name: UnorderedMap::default(),
        }
    }

    /// Number of registered natives.
    pub fn len(&self) -> usize {
        self.names.len()
    }

    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    /// Drops all registered names, leaving the table empty.
    pub fn clear(&mut self) {
        self.names.clear();
        self.by_name.clear();
    }

    /// Appends a native name, assigning it the next [`NativeIdx`]. Fails if the
    /// name is already registered.
    pub fn push(&mut self, name: NativeName) -> Result<NativeIdx, NativeRegistryError> {
        if self.by_name.contains_key(&name) {
            return Err(NativeRegistryError::DuplicateName);
        }
        let idx = NativeIdx(self.names.len() as u32);
        self.names.push(name);
        self.by_name.insert(name, idx);
        Ok(idx)
    }

    /// The module of the native registered at [`NativeIdx`].
    pub fn module_by_idx(&self, idx: NativeIdx) -> Option<InternedModuleId> {
        self.name_by_idx(idx).map(|name| name.module())
    }

    /// The fully-qualified name of the native registered at [`NativeIdx`].
    pub fn name_by_idx(&self, idx: NativeIdx) -> Option<NativeName> {
        self.names.get(idx.0 as usize).copied()
    }

    /// Look up the [`NativeIdx`] of a fully-qualified name.
    pub fn lookup_by_name(&self, name: &NativeName) -> Option<NativeIdx> {
        self.by_name.get(name).copied()
    }
}

impl Default for NativeNameTable {
    fn default() -> Self {
        Self::new()
    }
}

impl NativeResolver for NativeNameTable {
    /// Resolves the monomorphic registration for `ty_args` if one exists,
    /// otherwise falls back to a polymorphic (template) registration.
    fn resolve(
        &self,
        module: InternedModuleId,
        function: InternedIdentifier,
        ty_args: InternedTypeList,
    ) -> Option<NativeIdx> {
        self.lookup_by_name(&NativeName::Monomorphic {
            module,
            function,
            ty_args,
        })
        .or_else(|| self.lookup_by_name(&NativeName::Polymorphic { module, function }))
    }
}
