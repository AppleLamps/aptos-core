# Candidate Ledger

Status vocabulary: confirmed | rejected | duplicate | out of scope | unresolved.

## Ranking used

1. Consensus / financial impact
2. Mainnet reachability
3. Unprivileged exploitability
4. Deterministic reproducibility
5. Probability previously unknown
6. Cost of final confirmation

---

## CAND-001 — Cross-message commit-vote signature poisons BLS aggregation

- **Status:** confirmed (PoC passes on mainnet commit); **duplicate** of public `main` PR #20335 — do not submit as-is
- **Files:** `types/src/ledger_info.rs` (`SignatureAggregator::aggregate_and_verify`, `filter_invalid_signatures` via `types/src/validator_verifier.rs`); `consensus/src/pipeline/buffer_item.rs` (`add_signature_if_matched` Executed/Signed arms); `consensus/consensus-types/src/pipeline/commit_vote.rs` (`verify` → `optimistic_verify` on the vote's own LedgerInfo)
- **Reachability:** Jolteon commit pipeline is production consensus (DAG is out of scope; this is not DAG). Optimistic verification of commit votes has been enabled since #14643.
- **Attacker:** one Byzantine validator, preferably already in the pessimistic verify set (any prior failed verify) so `optimistic_verify` actually verifies and sets `is_verified`.
- **Invariant:** signatures in a commit aggregator must be over that aggregator's LedgerInfo; an aggregate must verify before it is treated as a certificate.
- **Sequence:**
  1. Honest nodes execute a block and aggregate commit votes for `LedgerInfo(commit_info, H_honest)`.
  2. Attacker signs `LedgerInfo(same commit_info, H_poison)` and sends a `CommitVote`.
  3. `CommitVote::verify` validates the signature against the attacker's LedgerInfo and sets `is_verified`.
  4. `add_signature_if_matched` on Executed/Signed matches **only** `commit_info`, so the poison enters the honest aggregator.
  5. First `verify_multi_signatures` fails. Recovery `filter_invalid_signatures` keeps the poison because `is_verified` is true. Second `try_aggregate` returns that invalid aggregate **without** re-checking.
  6. Local `commit_ledger` persists the unverified `LedgerInfoWithSignatures`. Broadcast `Decision` is rejected by peers that call `CommitDecision::verify`.
- **Impact:** protocol liveness (commit certificates fail / epoch-change proofs unverifiable). Possible split if some nodes persist the invalid cert and others do not. Fixable without hard fork → likely Medium under program DoS language; total liveness loss could be argued higher.
- **Test:** `cross_message_signature_does_not_poison_aggregation` added under `/tmp/aptos-mainnet/types/src/ledger_info.rs` (expected to fail on this commit; passes on `main` after #20335).
- **Duplicate analysis:** publicly fixed on `main` as `[consensus] Match commit votes on full LedgerInfo (#20335)` (2026-08-19). Not present on `mainnet` or `aptos-release-v1.48`. High chance of "already known / being patched".
- **Next:** finish PoC; hunt variants that #20335 did not close; do not recommend submission unless a remaining unfixed variant is found.

---

## CAND-002 — Token royalty re-derives collection address from mutable name

- **Status:** duplicate (known, fixed on main, still present on mainnet)
- **Files:** `aptos-move/framework/aptos-token-objects/sources/token.move` `royalty()`
- **Reachability:** token objects live on mainnet for years; `collection::set_name` is public.
- **Attacker:** collection creator who renames; external attacker cannot occupy `create_collection_address(creator, new_name)` (named object is signer-bound). Realistic impact is abort of `royalty()` after rename (marketplace DoS) or royalty confusion if the creator already has another named collection at the new name.
- **Invariant:** collection-level royalty fallback must use `Token.collection`, not a name-derived address.
- **Duplicate:** `[framework] Fix royalty (#20385)` on `main` (2026-08-14) with an explicit shadow-collection regression test.
- **Next:** scan remaining `create_collection_address` / `create_token_address` call sites for the same class. `aptos_token::collection_object` still name-derives for mint-by-name (documented limitation after rename).

---

## CAND-003 — BCS deserialize value-node metering missing on mainnet

- **Status:** duplicate / likely Medium DoS if treated as novel (it is not)
- **Files:** `aptos-move/framework/move-stdlib/src/natives/bcs.rs`, table natives, object natives, `data_cache.rs` resource deserialize
- **Notes:** serialize path is metered on this commit (`MeterBcsByValueSize`, mainnet 2026-08-06). Deserialize metering is `main` #20433 / release backport #20440, **not** on `mainnet` branch.
- **Impact:** gas-undermetered value deserialization; implementation DoS without hard fork.
- **Next:** only pursue if an unmetered native exists that #20433 also missed.

---

## CAND-004 — `randomly_check_layout_matches` uses `thread_rng`

- **Status:** rejected unless a layout mismatch can be forced
- **Files:** `aptos-move/aptos-vm-types/src/change_set.rs`
- **Reason:** 1% check only errors when layouts already differ. If layouts always match, no divergence. If they differ, that is a separate bug; the RNG only makes detection non-deterministic.
- **Next:** only reopen if a deterministic layout mismatch is found.

---

## CAND-005 — Delayed-field squash fail-closed window closed at 1.48

- **Status:** rejected pending evidence the view-layer fix is incomplete
- **Files:** `aptos-move/aptos-vm-types/src/storage/change_set_configs.rs`, `change_set.rs`, `aptos-vm/src/move_vm_ext/session/view_with_change_set.rs`
- **Notes:** strict squash is `[1.46, 1.48)`. Authors claim `ExecutorViewWithChangeSet` makes size-match sound at 1.48. `SESSION_CONTINUATION` is not a default feature; layering still happens in `respawned_session.rs`.
- **Next:** re-read squash arms for a path the view does not cover.

---

## CAND-006 — Stale closure after module upgrade

- **Status:** rejected as primary (patched on this commit)
- **Files:** `third_party/move/move-vm/runtime/src/loader/function.rs`
- **Notes:** `c22d737049` is already on mainnet 1.48.6. Remaining angle: non-persistent closures, scripts, or hash-none paths. Code comments claim those are intentionally not revalidated. `init_module_closure_store` e2e test exists.
- **Next:** look for closures resolved through natives that skip `as_resolved`.

---

## CAND-007 — Sequence-number proofs remain replayable in orderless txns and multisig inner payloads

- **Status:** confirmed (PoC passes on mainnet commit, 2026-08-28); **duplicate** of public `main` PR #20070 — do not submit as-is
- **Files:** `aptos-move/framework/aptos-framework/sources/account/account.move` (`offer_signer_capability`, `offer_rotation_capability`, `rotate_authentication_key`, `rotate_authentication_key_with_rotation_capability`, `upsert_ed25519_backup_key_on_keyless_account`); `aptos-move/framework/aptos-framework/sources/multisig_account.move` (`create_with_existing_account`, `create_with_existing_account_and_revoke_auth_key`). No `assert_seq_num_proof_replay_protected` on this commit. `transaction_context::is_orderless_txn` / `is_multisig_payload_txn` do not exist here.
- **Reachability:**
  - Multisig accounts: enabled on mainnet for years (`MULTISIG_ACCOUNTS`). Inner payload execution does not increment the proof-bearing account's sequence number. This path does **not** require orderless.
  - Orderless: `ORDERLESS_TRANSACTIONS` and `TRANSACTION_PAYLOAD_V2` are in `FeatureFlag::default_features()` (genesis/test default). Live mainnet bitset was not queried (no public-network testing). Treat orderless as in-scope only if governance-enabled or scheduled.
  - `create_with_existing_account` is callable by **any** sender holding a signed creation message; the target account's sequence number is used as the nonce and is not incremented by a third-party submitter even for sequenced txns.
- **Attacker:**
  - Orderless offer/rotate: the proof-bearing account (or anyone who can get it to submit another orderless txn containing the captured proof bytes) after a revoke. Intended invariant is single-use proofs (TOCTOU defense).
  - Multisig inner payload: a multisig owner who captured a proof can re-install a revoked capability offer without a new signature from the original key, because the inner payload does not consume the embedded sequence number.
  - `create_with_existing_account`: anyone holding Alice's signed migration message. Alice cannot invalidate it with orderless activity; only a sequenced txn from Alice (or a successful conversion) consumes or races the nonce.
- **Invariant:** a signed proof that embeds `sequence_number` is single-use because the submitting execution context must advance that account's sequence number.
- **Sequence (multisig, no orderless required):**
  1. Alice migrates her account to a 1-of-1 multisig with Bob as owner (`create_with_existing_account_call`).
  2. Alice signs `RotationCapabilityOfferProofChallengeV2` at her current sequence number.
  3. Bob executes `offer_rotation_capability` as a multisig inner payload. Offer is stored. Alice's sequence number is unchanged.
  4. Bob revokes the offer via another inner payload. Sequence number still unchanged.
  5. Bob replays the **same** signed proof as an inner payload. Offer is restored without a new signature from Alice.
- **Expected impact:** unauthorized restoration of rotation/signer capability offers (and related key-rotation proofs) after revoke; leaked `create_with_existing_account` messages stay live. High if orderless or the unprivileged create-with-existing path is live; otherwise still High for the multisig-inner path on accounts that have been migrated.
- **Test:** `security-research/poc/orderless_signer_capability_replay.patch` applied on the mainnet worktree.
  - `orderless_signer_capability_proof_is_replayable_after_revoke`
  - `sequenced_signer_capability_proof_is_not_replayable_after_revoke` (negative control)
  - `multisig_payload_rotation_capability_proof_is_replayable_after_revoke`
- **Duplicate analysis:** `[framework] Reject seq-number proofs in orderless and inner-multisig contexts` (#20070 / `cc09f4c5f6`) merged to `main`, **not** present on in-scope `mainnet` or `aptos-release-v1.48`. Functions guarded on `main` match the list above. No missed function found on this pass (`upsert_ed25519_backup_key_and_encrypt_dk` calls the guarded `upsert_ed25519_backup_key_on_keyless_account`).
- **Observed result:** all three e2e tests `ok` in 9.09s (`replayable_after_revoke` filter). Orderless replay restores the offer; sequenced negative control aborts and does not restore; multisig inner-payload replay restores the rotation-capability offer.
- **Next:** hunt a variant #20070 did not close (no missed `signature_verify_strict_t` proof in in-scope framework modules found). Do not recommend the $100 fee for this candidate as-is.

---

## CAND-008 — Dispatchable FA hook type-check only at registration

- **Status:** rejected (interpreter re-checks at dispatch)
- **Files:** `aptos-move/framework/natives/src/function_info.rs` (`native_check_dispatch_type_compatibility_impl`); `third_party/move/move-vm/runtime/src/interpreter.rs` (`NativeResult::CallFunction`); `runtime_type_checks.rs` (`CallType::NativeDynamicDispatch`)
- **Reachability:** AIP-73 dispatchable FA is enabled on mainnet.
- **Invariant:** a dispatched hook must match the native wrapper's parameter/return types, be public, non-native, and in a different module.
- **Why rejected:** registration checks types once, but `CallFunction` re-checks `ty_param_abilities`, `return_tys`, `param_tys[..len-1]`, public/non-native/non-same-module at call time. A post-registration signature change aborts the dispatch (`RUNTIME_DISPATCH_ERROR`), it does not type-confuse. Body changes of a registered hook are the metadata owner's privilege.
- **Next:** none on this path unless a CallFunction path skips the re-check.

---

## CAND-009 — SipHash nonce bucketing is nondeterministic

- **Status:** rejected
- **Files:** `aptos-move/framework/natives/src/hash.rs` (`SipHasher::new()`); `nonce_validation.move`
- **Why rejected:** `siphasher::sip::SipHasher::new()` uses fixed zero keys. Bucket assignment is deterministic across validators. SipHash is only a bucket index; uniqueness is the `(address, nonce)` maps.

---

## CAND-010 — `from_bytes` forges a signer

- **Status:** rejected
- **Files:** `aptos-move/framework/natives/src/util.rs`; `move-vm/types/src/values/values_impl.rs` `L::Signer` deserialize
- **Why rejected:** `with_legacy_signer()` **errors** on signer deserialize (`Cannot deserialize signer into value`). `from_bcs::from_bytes` is `native friend` (only `any` / `copyable_any`). Framework tests expect abort `0x10001`.

---

## CAND-011 — Fee-payer omitted from `contains_duplicate_signers`

- **Status:** rejected pending unauthorized-signer PoC
- **Files:** `types/src/transaction/mod.rs` (`contains_duplicate_signers`); `aptos-move/aptos-vm/src/transaction_metadata.rs` (`senders()`)
- **Why rejected on this pass:** `senders()` is sender + secondary signers only. Fee-payer is a prologue/gas signer, not an entry-function signer. Overlap with sender is the sponsored-self path; overlap with a secondary still requires that address to sign the secondary message. No extra Move signer is minted.

---

## Active next targets (not yet ticketed)

- Bytecode verifier vs interpreter disagreement on function values / enums (generate bytecode, not source). Existing e2e: `function_values.rs`, `closure_stale_generic_ability.rs`, `enum_variant_tag_serialization.rs`.
- Encrypted-txn `encryption_epoch` is a hint, not a cryptographic commitment — remaining Retry / epoch-end paths (feature often governance-gated).
- State-proof / accumulator / waypoint ratchet boundary cases.
- Named-object seed delimiter injection (`collection::name` vs `collection + b"::" + token::name`); `create_named_object` aborts on collision (`EOBJECT_EXISTS`) — griefing, likely Low / known design.
- Remaining `create_collection_address` confusion after rename (mint-by-name, by design).
- JWK / chunky-DKG validator-txn verification (Byzantine validator, in-scope).
- Unmetered natives adjacent to #20433 (deserialize value-nodes missing; serialize is metered).

---

## CAND-012 — Chunky DKG `encryption_key` is not bound into the quorum signature; check is fail-open without `DIGEST_KEY`

- **Status:** unresolved (real binding gap; mainnet enablement and operator-config assumptions not proven)
- **Files:**
  - `types/src/validator_txn.rs` (`ChunkyDKGResult` verify is `Ok(())` TODO)
  - `aptos-move/aptos-vm/src/validator_txns/chunky_dkg.rs` (`process_chunky_dkg_result_inner`)
  - `types/src/dkg/chunky_dkg.rs` (`CertifiedChunkyDKGOutput`, `DIGEST_KEY`)
  - `aptos-move/framework/aptos-framework/sources/reconfiguration_with_dkg.move` (`finish_with_chunky_dkg_result` → `decryption::set_for_next_epoch`)
- **Reachability:** `OnChainChunkyDKGConfig::default_for_genesis()` is **V1 enabled**. Live mainnet `ChunkyDKGConfig` was not queried. `enabled()` is false if the resource is missing or `ConfigOff`. Encrypted transactions are in `FeatureFlag::default_features()` but smoke tests still governance-enable them. Default `consensus.digest_key_blob_path` is `None`; comment says required for validators on non-test chains; missing file or failed read yields `DIGEST_KEY = None` (fail-open).
- **Attacker:** a proposer of `ValidatorTransaction::ChunkyDKGResult` who has a quorum-certified `AggregatedSubtranscript` (or is aggregating honest dealer signatures) and substitutes a different `encryption_key` vector.
- **Invariant:** the epoch decryption key installed on-chain must be the key derived from the quorum-certified transcript.
- **Sequence:**
  1. Quorum signs `AggregatedSubtranscript` (`dealer_epoch`, `subtranscript`, `dealer_bitmask`). `encryption_key` is a sibling field on `CertifiedChunkyDKGOutput`, not hashed into that signature.
  2. `verify_multi_signatures(&trx, &signature)` does not cover `encryption_key`.
  3. If `DIGEST_KEY` is `Some`, derived bytes are compared and a mismatch is discarded.
  4. If `DIGEST_KEY` is `None` (default path / fullnode / failed blob read), the check is skipped and Move still runs `decryption::set_for_next_epoch(next_epoch, encryption_key)`.
  5. Mixed validator configs (some with blob, some without) would Execute vs Discard the same vtxn.
- **Expected impact if reachable:** wrong next-epoch decryption key (encrypted-txn decryption failure / liveness on that path); or execution divergence if honest validators disagree on whether the blob is loaded.
- **Why not confirmed:** (1) live mainnet may still have chunky DKG Off; (2) triage may treat missing `digest_key_blob_path` as operator error; (3) no local PoC yet that drives `process_chunky_dkg_result` with a substituted key.
- **Next:** write a unit/e2e harness that quorum-signs a transcript, attaches a mismatched `encryption_key`, and asserts acceptance when `DIGEST_KEY` is unset vs rejection when set. Confirm whether mainnet genesis/upgrade left `ChunkyDKGConfig` Off.
