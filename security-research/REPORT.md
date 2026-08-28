# Cross-message commit-vote signatures poison BLS aggregation

## 1. Title

Cross-message BLS signature with cached `is_verified` poisons commit-certificate aggregation

## 2. Suggested severity and reward tier

- Technical class: Consensus liveness (invalid commit certificate emitted as `Ok`)
- Program mapping: implementation flaw fixable without hard fork → **Medium** ($0–$5,000) unless triage treats total commit stall as High
- **Do not pay the $100 submission fee for this finding as currently framed.** It is publicly fixed on `main` as PR #20335 (2026-08-19). Treat as a likely duplicate / already-known issue.

## 3. Vulnerability class

Consensus safety-adjacent / cryptographic verification: signature authenticates different bytes than the aggregator consumes.

## 4. In-scope target

https://github.com/aptos-labs/aptos-core/tree/mainnet — Jolteon commit pipeline (not `consensus/src/dag`).

## 5. Exact `mainnet` commit

`e9051e97994eb73b18c185268953efa68586f9fa` (v1.48.6)

## 6. Mainnet reachability

Commit votes are production path. Optimistic signature verification for commit votes has been enabled since #14643. The `is_verified` flag is set when `optimistic_verify` actually verifies (pessimistic set, or optimistic verification disabled). A Byzantine validator can enter the pessimistic set with any prior failed verify.

## 7. Affected files

- `types/src/ledger_info.rs` — `SignatureAggregator::aggregate_and_verify` (recovery arm does not re-verify)
- `types/src/validator_verifier.rs` — `filter_invalid_signatures` honors `signature.is_verified()`
- `consensus/src/pipeline/buffer_item.rs` — `add_signature_if_matched` Executed/Signed compare only `commit_info`
- `consensus/consensus-types/src/pipeline/commit_vote.rs` — `verify` calls `optimistic_verify` on the vote's own LedgerInfo
- `consensus/src/pipeline/pipeline_builder.rs` — `commit_ledger` persists the certificate without a second signature check

## 8. Executive summary

A validator can contribute a valid BLS signature over a LedgerInfo that shares `commit_info` but not `consensus_data_hash`. That signature is admitted into the honest commit aggregator. Aggregation recovery trusts a cached verification flag that is not bound to the aggregator's message, then returns an aggregate that **fails** `verify_multi_signatures`. Honest-only signatures still form a valid certificate (negative control).

## 9. Violated security invariant

Every signature in a `SignatureAggregator<LedgerInfo>` must be a valid signature over `self.data`. A returned aggregate must verify against `self.data`.

## 10. Technical root cause

Two independently insufficient checks:

1. Message binding: Executed/Signed matching uses `BlockInfo` equality, not `LedgerInfo` equality. Ordered-stage `create_signature_aggregator` already requires `vote.ledger_info() == commit_ledger_info`.
2. Cached verification: `SignatureWithStatus.is_verified` is an `Arc<AtomicBool>` meaning "this signature verified at some point", not "verified over this aggregator's message". `filter_invalid_signatures` short-circuits on that flag. After a failed first aggregate, `aggregate_and_verify` returns the second aggregate without `verify_multi_signatures`.

## 11. Attacker prerequisites

- One Byzantine validator (voting power 1 in the PoC; any positive power in production).
- Ability to send a `CommitVote` (validator network).
- For `is_verified` to be set: author in pessimistic verify set **or** optimistic verification off.

## 12. Complete exploit sequence

1. Honest nodes execute block B and collect commit votes on `LI_honest = LedgerInfo(commit_info(B), H_honest)`.
2. Attacker signs `LI_poison = LedgerInfo(commit_info(B), H_poison)` and broadcasts `CommitVote`.
3. Receivers run `CommitVote::verify` against `LI_poison` → `is_verified = true`.
4. `add_signature_if_matched` on an Executed/Signed item sees equal `commit_info` and inserts the poison.
5. Quorum voting power (honest + attacker) triggers `aggregate_and_verify`.
6. First multi-sig verify fails. Filter keeps the poison. Second aggregate is returned as `Ok`.
7. Local pipeline may persist that `LedgerInfoWithSignatures`. `CommitDecision::verify` on peers rejects it.

## 13. Concrete impact

Demonstrated: `aggregate_and_verify` returns a certificate that does not verify. Downstream, this stalls commit-certificate formation for any aggregator that accepted the poison. Not demonstrated in this session: conflicting committed histories (safety). Epoch-change proofs carrying the invalid aggregate would also fail peer verification.

## 14. PoC source

`security-research/poc/cross_message_signature_poison.patch` applied to `types/src/ledger_info.rs` test `cross_message_signature_does_not_poison_aggregation`.

## 15. Reproduction commands

See `security-research/poc/README.md`.

## 16. Expected output

`test ledger_info::tests::cross_message_signature_does_not_poison_aggregation ... ok`

## 17. Negative control

In the same test, five honest signatures (no poison) pass `verify_multi_signatures`.

## 18. Supporting evidence

`security-research/EVIDENCE.md`

## 19. Recommended remediation

Match the full LedgerInfo in Executed/Signed arms (as Ordered already does). Ignore cached `is_verified` in `filter_invalid_signatures`. Re-run `verify_multi_signatures` before returning from the recovery arm. This is exactly `main` PR #20335.

## 20. Regression tests

The patch itself; plus `buffer_item::test_reject_commit_vote_with_mismatched_consensus_data_hash` on `main`.

## 21. Scope analysis

In-scope Jolteon pipeline. Not DAG, not experimental, not AA/permissioned signer. Not network-layer DoS. Local, synthetic keys.

## 22. Duplicate and prior-fix analysis

**Public duplicate:** https://github.com/aptos-labs/aptos-core/pull/20335 merged to `main` 2026-08-19. Not present on `mainnet` or `aptos-release-v1.48` as of this audit. Tag `aptos-node-v1.48.7-hotfix` points at the same commit as `mainnet`.

## 23. Remaining assumptions

- Full pipeline persist of the invalid cert was not executed (consensus crate e2e).
- Live mainnet feature/config for optimistic verification was inferred from code history, not from a live RPC query (forbidden).

## 24. Confidence assessment

| Gate | Score | Note |
|---|---|---|
| In-scope | High | Jolteon commit path |
| Mainnet reachability | Medium-High | code-enabled; pessimistic-set precondition |
| Technical correctness | High | PoC + source |
| Reproducibility | High | deterministic unit test |
| Security impact | Medium | invalid cert / liveness; not shown as safety fork |
| Severity | Medium (arguable High if all validators poison and stall) | |
| Novelty | **Low** | public #20335 |
| Triage resistance | Low | "already fixed on main" |

**Submission recommendation: no** unless a remaining unfixed variant is proven.
