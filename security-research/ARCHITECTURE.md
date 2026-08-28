# Security Boundaries and Invariants

Analysis of Aptos core at mainnet commit `e9051e97994eb73b18c185268953efa68586f9fa` (v1.48.6). DAG consensus, experimental, keyless/pepper, AIP-103, and AIP-104 are excluded.

## Attacker capabilities

- Unprivileged: submit locally constructed transactions, publish modules (subject to compatibility), interact with framework objects/FAs/tokens they create, send consensus/network messages only in local validator simulations.
- Validator-level (Byzantine ≤ f): malformed votes, commit votes, QCs, timeout votes, quorum-store proofs, encrypted payloads, DKG/JWK messages.
- Not assumed: control of 2f+1 voting power, live-network access, social engineering.

## Trusted state

- Genesis waypoint + epoch-change proofs bind validator sets.
- LedgerInfo = BlockInfo (commit_info) + consensus_data_hash. A BLS aggregate is valid only for the exact BCS-hashed LedgerInfo it signed.
- Execution is deterministic: honest validators must produce identical write sets, events, gas, and state roots for the same block.

## Transaction admission

- Authenticator variants (Ed25519, MultiEd25519, secp256k1, secp256r1/WebAuthn, keyless, SLH-DSA, abstract/AA) bind to chain ID, sequence/nonce, and payload.
- AIP-104 abstract authenticators are out of scope.
- Mempool validation must not accept a transaction that execution will treat as a different authenticated action.
- Framework proofs that embed `Account.sequence_number` (capability offers, key rotation, `create_with_existing_account`) assume the proof-bearing account's sequence number advances in the same execution. Orderless transactions increment nothing; multisig inner payloads increment only the outer submitter; `create_with_existing_account` is submitted by a third party. `main` #20070 adds `assert_seq_num_proof_replay_protected`; this commit has no such guard.

## Consensus (in-scope Jolteon/pipeline path)

- Votes / order votes are bucketed by full LedgerInfo digest (`pending_votes.rs`, `pending_order_votes.rs`).
- Commit votes are matched in `buffer_item.rs::add_signature_if_matched`. Ordered-stage filtering uses full LedgerInfo equality in `create_signature_aggregator`; Executed/Signed stages on this commit compare only `commit_info` (BlockInfo).
- `SignatureAggregator::aggregate_and_verify` may return a second aggregate without re-verifying it. `filter_invalid_signatures` honors cached `SignatureWithStatus.is_verified()`, which records that a signature verified, not which message.
- Local `commit_ledger` persists `LedgerInfoWithSignatures` without a second signature check.
- Invariant: a commit certificate must be a BLS aggregate over one LedgerInfo, with ≥ quorum voting power and no cross-message signatures.

## Execution

- Block-STM parallel vs sequential must agree.
- Module publish/upgrade must invalidate loader, layout, and closure caches for the new module hash (`RevalidateResolvedClosures` timed feature, mainnet activation 2026-07-24).
- Delayed-field squash fail-closed window is `[RELEASE_V1_46, RELEASE_V1_48)`; v1.48 uses legacy squash plus `ExecutorViewWithChangeSet` layering.
- Side-effects serialization is ordered by `StructTag` after #20338.

## VM / verifier

- Verified bytecode is type-, resource-, reference-, and ability-safe.
- Function values: only persistent functions are storable; captured delayed fields are forbidden; module hash recorded for re-resolution.
- Enum unknown variant tags must not stall the block (return none / abort the txn, not the validator).

## Framework / assets

- Supply changes only via authorized mint/burn.
- Object ownership and ungated transfer checks.
- Token royalty fallback must use the canonical collection object stored on the token, not a name-derived address (broken on this commit; fixed on `main` #20385).
- Dispatchable FA hooks are registered by the metadata owner; AIP-103 permissioned-signer paths are out of scope.

## Timed features (mainnet activation already past as of 2026-08-28)

Includes ClosureDepthCheck (2026-02-09), RevalidateResolvedClosures (2026-07-24), RejectV5ModulePublishing (2026-07-29), MeterBcsByValueSize (2026-08-06). `MeterValueNodesOnDeserialize` exists only on `main` / `aptos-release-v1.48`, not on the in-scope `mainnet` branch.

## On-chain feature flags

`FeatureFlag::default_features()` is genesis/test default, not a live mainnet bitset. Flags in that list that are out of scope even if enabled: `PERMISSIONED_SIGNER`, `ACCOUNT_ABSTRACTION`, `DERIVABLE_ACCOUNT_ABSTRACTION`. `SESSION_CONTINUATION` is **not** in default_features. `ENCRYPTED_TRANSACTIONS` is in default_features; live enablement is governance-gated (smoke tests enable it via governance).
