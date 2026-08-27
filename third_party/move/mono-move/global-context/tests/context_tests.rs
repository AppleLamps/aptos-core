// Copyright (c) Aptos Foundation
// Licensed pursuant to the Innovation-Enabling Source Code License, available at https://github.com/aptos-labs/aptos-core/blob/main/LICENSE

//! Integration tests for acquiring execution or maintenance guards from global
//! context.

use mono_move_core::{
    native::{Dispatch, NativeDescriptor, NativeIdx, NativeResolver, TypeArgs},
    Interner,
};
use mono_move_global_context::{ExecutionGuard, GlobalContext};
use move_core_types::{account_address::AccountAddress, ident_str};
use std::{
    sync::{Arc, Barrier},
    thread,
};

#[test]
fn test_contexts() {
    let mut ctx = GlobalContext::with_num_execution_workers(4);

    {
        let _guard = ctx.try_execution_context(0).unwrap();
    }
    {
        let _guard = ctx.maintenance_context();
    }
    {
        let _guard1 = ctx.try_execution_context(0).unwrap();
        let _guard2 = ctx.try_execution_context(1).unwrap();
        let _guard3 = ctx.try_execution_context(2).unwrap();
        let _guard4 = ctx.try_execution_context(3).unwrap();

        // Arena shard at 0 is already locked.
        assert!(ctx.try_execution_context(0).is_none())
    }
}

#[test]
fn test_concurrent_execution_contexts() {
    let num_threads = 4;

    let ctx = Arc::new(GlobalContext::with_num_execution_workers(num_threads));
    let ready = Arc::new(Barrier::new(num_threads));
    let holding = Arc::new(Barrier::new(num_threads));

    let handles: Vec<_> = (0..num_threads)
        .map(|worker_id| {
            let ctx: Arc<GlobalContext> = Arc::clone(&ctx);
            let ready = Arc::clone(&ready);
            let holding = Arc::clone(&holding);
            thread::spawn(move || {
                // Wait for all threads to be ready.
                ready.wait();

                // All threads should be able to acquire execution context simultaneously.
                let guard = ctx.try_execution_context(worker_id);

                // Hold every guard until all threads have one. Every worker must
                // reach this barrier even when acquisition fails, or the others
                // block here forever and the failure becomes a hang.
                holding.wait();
                guard.is_some()
            })
        })
        .collect();

    for handle in handles {
        assert!(
            handle.join().unwrap(),
            "worker could not acquire its context"
        );
    }
}

#[test]
fn test_block_execution_simulation() {
    let num_threads = 4;
    let mut ctx = Arc::new(GlobalContext::with_num_execution_workers(num_threads));

    for _ in 0..5 {
        // Execution phase: every worker holds its guard until all of them do.
        let holding = Arc::new(Barrier::new(num_threads));
        let handles: Vec<_> = (0..num_threads)
            .map(|worker_id| {
                let ctx: Arc<GlobalContext> = Arc::clone(&ctx);
                let holding = Arc::clone(&holding);
                thread::spawn(move || {
                    let guard = ctx.try_execution_context(worker_id);
                    // Reached even on failure; see `test_concurrent_execution_contexts`.
                    holding.wait();
                    guard.is_some()
                })
            })
            .collect();

        for handle in handles {
            assert!(
                handle.join().unwrap(),
                "worker could not acquire its context"
            );
        }

        // Maintenance phase: single thread with exclusive access.
        let ctx = Arc::get_mut(&mut ctx).unwrap();
        let _guard = ctx.maintenance_context();
    }
}

#[test]
fn test_global_arena_reset() {
    let mut ctx = GlobalContext::with_num_execution_workers(1);

    {
        let guard = ctx.try_execution_context(0).unwrap();
        guard.intern_identifier(ident_str!("foo"));
        guard.intern_address_name(&AccountAddress::ZERO, ident_str!("bar"));
    }

    let mut guard = ctx.maintenance_context();
    assert_eq!(guard.interned_identifiers_count(), 2);
    assert_eq!(guard.interned_module_ids_count(), 1);

    guard.reset_arena_pool();
    assert_eq!(guard.interned_identifiers_count(), 0);
    assert_eq!(guard.interned_module_ids_count(), 0);
}

/// The native name table resolves the descriptors passed at construction, and
/// is rebuilt with stable indices after an arena reset invalidates its keys.
#[test]
fn test_native_table_resolves_and_rebuilds_after_reset() {
    let descriptors = vec![
        NativeDescriptor {
            address: AccountAddress::ONE,
            module: "test_mod",
            function: "poly_fn",
            dispatch: Dispatch::Polymorphic,
        },
        NativeDescriptor {
            address: AccountAddress::ONE,
            module: "test_mod",
            function: "mono_fn",
            dispatch: Dispatch::Monomorphic(TypeArgs::Empty),
        },
    ];
    let mut ctx = GlobalContext::with_num_execution_workers_and_natives(1, descriptors);

    // Descriptor order defines the index: `poly_fn` is 0, `mono_fn` is 1.
    let expected = (Some(NativeIdx(0)), Some(NativeIdx(1)));

    {
        let guard = ctx.try_execution_context(0).unwrap();
        assert_eq!(resolve_native_indices(&guard), expected);
    }

    ctx.maintenance_context().reset_arena_pool();

    {
        let guard = ctx.try_execution_context(0).unwrap();
        assert_eq!(
            resolve_native_indices(&guard),
            expected,
            "native indices must be stable across an arena reset"
        );
    }
}

/// Interns the two test natives' names into the current arena and resolves each
/// against the guard's rebuilt name table.
fn resolve_native_indices(guard: &ExecutionGuard<'_>) -> (Option<NativeIdx>, Option<NativeIdx>) {
    let module = guard.module_id_of(&AccountAddress::ONE, ident_str!("test_mod"));
    let poly_fn = guard.identifier_of(ident_str!("poly_fn"));
    let mono_fn = guard.identifier_of(ident_str!("mono_fn"));
    let empty = guard.type_list_of(&[]);
    let table = guard.native_table();
    (
        table.resolve(module, poly_fn, empty),
        table.resolve(module, mono_fn, empty),
    )
}
