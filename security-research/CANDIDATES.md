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

## Active next targets (not yet ticketed)

- Bytecode verifier vs interpreter disagreement on function values / enums (generate bytecode, not source).
- Dispatchable FA hook registration / type-compatibility native.
- Orderless replay-protection nonce reuse if the feature is governance-enabled.
- Encrypted-txn decryption remaining Retry / epoch-end paths (feature-gated).
- State-proof / accumulator boundary cases.
- Multi-agent / fee-payer authenticator duplication.
- Remaining `create_collection_address` confusion after rename (mint-by-name).
