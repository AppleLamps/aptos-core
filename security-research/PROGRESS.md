# Progress Checkpoint

Last updated: 2026-08-28

## Ground truth

- In-scope: `mainnet` @ `e9051e97994eb73b18c185268953efa68586f9fa` (v1.48.6)
- Worktree: `/tmp/aptos-mainnet`
- Artifact branch: `cursor/aptos-network-audit-1e56` from workspace `main` (clean at start)
- HackenProof rules recorded in `SCOPE.md`
- `aptos-node-v1.48.7-hotfix` tag points at the **same** commit as `mainnet`
- `origin/aptos-release-v1.48` is one commit ahead: BCS deserialize metering backport only. Consensus #20335 and royalty #20385 are **not** on 1.48.

## CAND-001 result

Confirmed with a deterministic `aptos-types` unit test: `aggregate_and_verify` returns a BLS aggregate that fails `verify_multi_signatures` when a cross-message signature carries `is_verified`. Public duplicate of #20335. **Do not submit.**

## What was done

1. Confirmed workspace was on `main`, not `mainnet`; created isolated worktree.
2. Mapped recent mainnet security patches (closures, enum tags, layout cache, side-effects order, instruction cache, BCS serialize metering, delayed-field squash window, encrypted-txn retry exclusion).
3. Compared `main` follow-ups not present on mainnet.
4. Deep-read commit-vote aggregation vs QC/order-vote paths.
5. Deep-read token royalty name-derivation.
6. Added failing-on-mainnet regression test `cross_message_signature_does_not_poison_aggregation` in the worktree types crate.
7. Installed `lld` (cargo was failing with `-fuse-ld=lld`).
8. Started `cargo test -p aptos-types --lib cross_message_signature_does_not_poison_aggregation`.

## Highest-value remaining work

1. Finish CAND-001 PoC output; treat as known unless a variant survives #20335.
2. Hunt unknown variants: other `optimistic_verify` + partial-match aggregators; royalty-class name derivation; unmetered natives missed by #20433.
3. Function-value / enum bytecode that the verifier accepts and the interpreter mishandles.
4. Dispatchable FA and object-ownership.
5. Do not query live mainnet RPCs.

## Do not resubmit

- CAND-001 as-is (public #20335)
- CAND-002 as-is (public #20385)
- CAND-003 as-is (public #20433)
- DAG / pepper / AA / permissioned signer
