// Copyright (c) Aptos Foundation
// Licensed pursuant to the Innovation-Enabling Source Code License, available at https://github.com/aptos-labs/aptos-core/blob/main/LICENSE

use aptos_types::state_store::state_storage_usage::StateStorageUsage;
use mono_move_core::native::{NativeDescriptor, NativeExtensions};
use mono_move_global_context::ExecutionGuard;
use mono_move_natives::{
    make_all_production_natives, native_descriptors, EventStore, NativeEntry,
    ObjectContextExtension, StorageUsageAtEpochBoundary, TransactionContextExtension,
};
use mono_move_runtime::{
    ProductionContextFamily, ProductionNativeFunction, ProductionNativeRegistry,
};
use std::sync::LazyLock;

/// The immutable production native function table, built once for the process.
/// Entry order defines the canonical [`NativeIdx`], shared with the name table
/// the global context builds from [`production_native_descriptors`].
///
/// [`NativeIdx`]: mono_move_core::native::NativeIdx
static PRODUCTION_NATIVES: LazyLock<Vec<NativeEntry<ProductionContextFamily>>> =
    LazyLock::new(make_all_production_natives::<ProductionContextFamily>);

/// The raw fn pointers of [`PRODUCTION_NATIVES`], in the same order. This is the
/// function half of the registry view; the interned name half lives in the
/// global context.
static PRODUCTION_NATIVE_FUNCS: LazyLock<Vec<ProductionNativeFunction>> =
    LazyLock::new(|| PRODUCTION_NATIVES.iter().map(|entry| entry.func).collect());

/// The family-independent descriptors for the production native set. Passed to
/// [`GlobalContext`] at construction so it can build (and rebuild per arena
/// epoch) the name table aligned with [`PRODUCTION_NATIVES`].
///
/// [`GlobalContext`]: mono_move_global_context::GlobalContext
pub fn production_native_descriptors() -> Vec<NativeDescriptor> {
    native_descriptors(&PRODUCTION_NATIVES)
}

/// Builds the production native registry view: the process-wide function table
/// paired with the guard's per-epoch interned name table. This is two pointer
/// copies — no allocation, no interning — so it is safe to call per executor.
pub fn production_natives<'a>(guard: &'a ExecutionGuard<'_>) -> ProductionNativeRegistry<'a> {
    ProductionNativeRegistry::view(&PRODUCTION_NATIVE_FUNCS, guard.native_table())
}

/// The native extensions every transaction kind runs with, around its own
/// transaction-context extension.
pub(crate) fn extensions_with(
    txn_context: TransactionContextExtension,
    usage: StateStorageUsage,
) -> NativeExtensions {
    let mut extensions = NativeExtensions::new();
    extensions.add(txn_context);
    extensions.add(ObjectContextExtension::new());
    extensions.add(StorageUsageAtEpochBoundary::new(
        usage.items() as u64,
        usage.bytes() as u64,
    ));
    extensions.add(EventStore::new());
    extensions
}
