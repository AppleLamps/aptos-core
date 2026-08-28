# Progress Checkpoint

Last updated: 2026-08-28 (session 2)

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
| CAND-007 | Seq-number proof replay (orderless + multisig inner). PoC written, e2e compile running. Duplicate of #20070. | No as-is |

## CAND-007 notes

- Guards from #20070 (`assert_seq_num_proof_replay_protected`, `is_orderless_txn`, `is_multisig_payload_txn`) are **absent** on this commit.
- Stronger mainnet-reachability argument is the **multisig inner payload** path (feature enabled for years), not orderless (live bitset unconfirmed; no public RPC).
- `create_with_existing_account` is callable by a third party; target seq is the nonce and is not incremented by the submitter.
- No missed function vs #20070 found (`upsert_ed25519_backup_key_and_encrypt_dk` inherits the inner call).

## What is running

```
cd /tmp/aptos-mainnet
cargo test -p e2e-move-tests --lib orderless_signer_capability_proof_is_replayable_after_revoke -- --nocapture
```

First-time compile of `e2e-move-tests` (large). After it finishes, also run the sequenced negative control and `multisig_payload_rotation_capability_proof_is_replayable_after_revoke`.

## Highest-value remaining unknown hunt

1. Bytecode verifier vs interpreter on function values / enums (generate bytecode).
2. Dispatchable FA hook type-check gaps / upgrade after registration.
3. Encrypted-txn epoch hint vs ciphertext binding (only if feature is/will be enabled).
4. State proofs / accumulator.
5. Fee-payer omitted from `contains_duplicate_signers`.
6. Incomplete-fix variants of #20335 beyond commit-vote (QC/order-vote already keyed by full LedgerInfo).

## Do not resubmit

- CAND-001 as-is (public #20335)
- CAND-002 as-is (public #20385)
- CAND-003 as-is (public #20433)
- CAND-007 as-is (public #20070)
- DAG / pepper / AA / permissioned signer
