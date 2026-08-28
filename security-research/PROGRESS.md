# Progress Checkpoint

Last updated: 2026-08-28 (session 3)

## Ground truth

- In-scope: `mainnet` @ `e9051e97994eb73b18c185268953efa68586f9fa` (v1.48.6)
- Worktree: `/tmp/aptos-mainnet`
- Artifact branch: `cursor/aptos-network-audit-1e56` from workspace `main` (clean at start)
- HackenProof rules recorded in `SCOPE.md`
- `aptos-node-v1.48.7-hotfix` tag points at the **same** commit as `mainnet`
- `origin/aptos-release-v1.48` is one commit ahead: BCS deserialize metering backport only. Consensus #20335, royalty #20385, and orderless proof guards #20070 are **not** on 1.48.

## Confirmed / documented candidates

| ID | Result | Submit? |
|----|--------|---------|
| CAND-001 | Cross-message BLS poison. PoC passes. Duplicate of #20335. | No |
| CAND-002 | Token royalty name-derivation. Duplicate of #20385. | No |
| CAND-003 | BCS deserialize metering. Duplicate of #20433/#20440. | No |
| CAND-004 | `thread_rng` layout check. Rejected. | No |
| CAND-005 | Delayed-field squash window. Rejected pending evidence. | No |
| CAND-006 | Stale closures. Already patched on this commit. | No |
| CAND-007 | Seq-number proof replay (orderless + multisig inner). PoC **passed** (3/3). Duplicate of #20070. | No as-is |
| CAND-008 | Dispatchable FA type-check only at register. Interpreter re-checks at call. | No |
| CAND-009 | SipHash nonce buckets nondeterministic. Fixed zero keys. | No |
| CAND-010 | `from_bytes` signer forgery. Deserialize rejected. | No |
| CAND-011 | Fee-payer omitted from duplicate-signer check. Not an entry signer. | No |
| CAND-012 | Chunky DKG encryption_key unbound from quorum sig; DIGEST_KEY fail-open. Unresolved. | Not yet |

## CAND-007 notes

- Guards from #20070 (`assert_seq_num_proof_replay_protected`, `is_orderless_txn`, `is_multisig_payload_txn`) are **absent** on this commit.
- Stronger mainnet-reachability argument is the **multisig inner payload** path (feature enabled for years), not orderless (live bitset unconfirmed; no public RPC).
- `create_with_existing_account` is callable by a third party; target seq is the nonce and is not incremented by the submitter.
- No missed function vs #20070 found (`upsert_ed25519_backup_key_and_encrypt_dk` inherits the inner call). No other in-scope `signature_verify_strict_t` proof challenges besides `account.move`.
- e2e result: 3 passed, 0 failed, 9.09s. Filter `replayable_after_revoke` matches all three tests.

## CAND-012 notes

- Signed object is `AggregatedSubtranscript`. Claimed `encryption_key` is a parallel field.
- Binding check runs only when `DIGEST_KEY.as_ref()` is `Some`. Default config path is `None`. File read errors return `None`.
- Genesis default enables chunky DKG (`default_for_genesis` = V1). Live mainnet bitset unknown.
- `ValidatorTransaction::verify` for `ChunkyDKGResult` is an explicit TODO no-op (JWK update verify is also a no-op; real checks are at execution).

## Highest-value remaining unknown hunt

1. Bytecode verifier vs interpreter on function values / enums (generate bytecode).
2. Encrypted-txn epoch hint vs ciphertext binding (only if feature is/will be enabled).
3. State proofs / accumulator / waypoint ratchet.
4. Finish CAND-012 PoC (mismatched encryption_key with DIGEST_KEY unset vs set).
5. Incomplete-fix variants of #20335 beyond commit-vote (QC/order-vote already keyed by full LedgerInfo).
6. Unmetered natives adjacent to #20433.

## Do not resubmit

- CAND-001 as-is (public #20335)
- CAND-002 as-is (public #20385)
- CAND-003 as-is (public #20433)
- CAND-007 as-is (public #20070)
- DAG / pepper / AA / permissioned signer
- CAND-012 as-is until enablement + PoC (do not pay the fee yet)
