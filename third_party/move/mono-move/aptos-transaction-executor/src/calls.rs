// Copyright (c) Aptos Foundation
// Licensed pursuant to the Innovation-Enabling Source Code License, available at https://github.com/aptos-labs/aptos-core/blob/main/LICENSE

//! Helpers for running Move functions inside the transaction's single
//! interpreter context: loading the target and placing its arguments through
//! the runtime's call builder.

use anyhow::{anyhow, bail, Result};
use mono_move_core::{
    types::{view_type, InternedType, InternedTypeList, Type},
    Function, Interner, VMInternalError,
};
use mono_move_global_context::ExecutionGuard;
use mono_move_runtime::{
    error::{RuntimeError, RuntimeInvariantViolation},
    CallBuilder, InterpreterContext, RuntimeStatus,
};
use move_core_types::{account_address::AccountAddress, identifier::IdentStr};

/// Loads `module::function<ty_args>` in the context, metered against its gas
/// budget.
fn load_function<'a>(
    guard: &ExecutionGuard<'a>,
    interp: &mut InterpreterContext<'_>,
    address: &AccountAddress,
    module_name: &IdentStr,
    function_name: &IdentStr,
    ty_args: InternedTypeList,
) -> Result<&'a Function, VMInternalError> {
    let module_id = guard.module_id_of(address, module_name);
    let function = guard.identifier_of(function_name);
    let func_ptr = interp.load_function(module_id, function, ty_args)?;
    // SAFETY: the pointer lives in a LoadedModule arena kept alive by the guard.
    Ok(unsafe { func_ptr.as_ref_unchecked() })
}

/// Whether a parameter type is `signer` or `&signer`.
fn is_signer_param(ty: InternedType) -> bool {
    match view_type(ty) {
        Type::Signer => true,
        Type::ImmutRef { inner } | Type::MutRef { inner } => {
            matches!(view_type(*inner), Type::Signer)
        },
        _ => false,
    }
}

/// Fills the call from the signer and BCS-argument lists, in parameter order:
/// signer parameters from the signer list, everything else deserialized from
/// BCS.
//
// TODO(correctness): rework this part as a whole together with proper argument
// validation. Rejecting an argument is a user error, not an invariant
// violation; it needs a real status once argument validation moves into the
// pre-execution checks.
fn place_wire_args(
    call: &mut CallBuilder<'_, '_>,
    num_signers: usize,
    args: &[Vec<u8>],
) -> Result<()> {
    let mut args = args.iter();
    // Signers must lead the parameter list, as the legacy VM requires.
    let mut seen_argument = false;
    let mut signer_params = 0;
    for ty in call.param_tys().to_vec() {
        if is_signer_param(ty) {
            if seen_argument {
                bail!("a signer parameter follows an argument");
            }
            signer_params += 1;
            if signer_params > num_signers {
                bail!("not enough signers for the function");
            }
            call.signer().map_err(|e| anyhow!("{e}"))?;
        } else {
            seen_argument = true;
            let arg = args
                .next()
                .ok_or_else(|| anyhow!("not enough arguments for the function"))?;
            call.arg_bcs(arg)
                .map_err(|e| anyhow!("failed to place argument: {e}"))?;
        }
    }
    if args.next().is_some() {
        bail!("too many arguments for the function");
    }
    // Like the legacy VM: a function with signer parameters requires exactly
    // that many signers; one without ignores them.
    if signer_params > 0 && num_signers > signer_params {
        bail!("more signers than the function's signer parameters");
    }
    Ok(())
}

/// Loads `module::function<ty_args>`, places wire-format (signers plus BCS)
/// arguments, and runs it in the transaction's interpreter context, metered
/// against the context's gas budget.
pub(crate) fn call_function(
    guard: &ExecutionGuard<'_>,
    interp: &mut InterpreterContext<'_>,
    address: &AccountAddress,
    module_name: &IdentStr,
    function_name: &IdentStr,
    ty_args: InternedTypeList,
    signer_bufs: &[[u8; AccountAddress::LENGTH]],
    args: &[Vec<u8>],
) -> Result<RuntimeStatus, VMInternalError> {
    let func = load_function(guard, interp, address, module_name, function_name, ty_args)?;
    let mut call = interp.build_call(func, signer_bufs);
    place_wire_args(&mut call, signer_bufs.len(), args).map_err(invariant_violation)?;
    call.run()
}

/// An error that should not be reachable, as a VM error.
pub(crate) fn invariant_violation(err: anyhow::Error) -> VMInternalError {
    VMInternalError::new(RuntimeError::InvariantViolation(
        RuntimeInvariantViolation::Unreachable(err.to_string()),
    ))
}

/// Like [`call_function`], but for system code: nothing consumes the
/// transaction's gas budget (including module loads), and the caller places
/// the arguments itself — typically as Rust values via
/// [`CallBuilder::arg`], skipping the BCS round trip.
pub(crate) fn call_system_function_unmetered(
    guard: &ExecutionGuard<'_>,
    interp: &mut InterpreterContext<'_>,
    address: &AccountAddress,
    module_name: &IdentStr,
    function_name: &IdentStr,
    ty_args: InternedTypeList,
    signers: &[[u8; AccountAddress::LENGTH]],
    place: impl FnOnce(&mut CallBuilder<'_, '_>) -> Result<(), VMInternalError>,
) -> Result<RuntimeStatus, VMInternalError> {
    interp.unmetered(|interp| {
        let func = load_function(guard, interp, address, module_name, function_name, ty_args)?;
        let mut call = interp.build_call(func, signers);
        place(&mut call)?;
        call.run()
    })
}

/// Reduces a completed call to success or the abort it ended in.
pub(crate) fn into_result(
    status: RuntimeStatus,
) -> Result<(), crate::errors::MoveExecutionFailure> {
    use crate::errors::MoveExecutionFailure;
    match status {
        RuntimeStatus::Success => Ok(()),
        RuntimeStatus::Aborted {
            code,
            message,
            location,
        } => Err(MoveExecutionFailure::Abort {
            code,
            message,
            location,
        }),
    }
}
