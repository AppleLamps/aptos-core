# PoC: Cross-message commit-vote signature poisons BLS aggregation

## Target

- Branch: `mainnet`
- Commit: `e9051e97994eb73b18c185268953efa68586f9fa` (v1.48.6)

## What it shows

`SignatureAggregator::aggregate_and_verify` returns `Ok` with a BLS aggregate that **does not verify** against its LedgerInfo when one input signature is a real BLS signature over a *different* LedgerInfo (same `commit_info`, different `consensus_data_hash`) whose `SignatureWithStatus` flag is already `verified`.

Negative control: the same five honest signatures, without the poison, form a certificate that **does** verify.

## Apply and run (from a clean mainnet checkout)

```bash
git checkout e9051e97994eb73b18c185268953efa68586f9fa
git apply security-research/poc/cross_message_signature_poison.patch
# requires lld + libssl-dev (this environment: apt install lld libssl-dev pkg-config)
cargo test -p aptos-types --lib cross_message_signature_does_not_poison_aggregation -- --nocapture
```

Expected: `test ... ok` on this commit (the assertions describe the *vulnerable* behavior).

On `main` after https://github.com/aptos-labs/aptos-core/pull/20335 the same assertions fail: the poison is dropped and the returned aggregate equals the honest quorum.

## Injection into the commit pipeline

`consensus/src/pipeline/buffer_item.rs` `add_signature_if_matched` Executed/Signed arms compare only `commit_info`, not the full LedgerInfo. `CommitVote::verify` sets `is_verified` against the vote's *own* LedgerInfo. Together they feed the aggregator this PoC models.

`create_signature_aggregator` (Ordered → Executed) already filters by full LedgerInfo equality; the gap is the later stages.

---

# PoC: Sequence-number proofs replay via orderless txns and multisig inner payloads

## Target

- Branch: `mainnet`
- Commit: `e9051e97994eb73b18c185268953efa68586f9fa` (v1.48.6)

## What it shows

1. An orderless `offer_signer_capability` does not increment the sender's sequence number. After an orderless revoke, the **same** signed proof is accepted again.
2. Negative control: a sequenced offer consumes sequence number 0; the same proof then aborts.
3. After migrating an account to a 1-of-1 multisig, `offer_rotation_capability` as an inner payload likewise leaves the sequence number unchanged, so the proof can be replayed after revoke. This path does not require the orderless feature.

## Apply and run

```bash
git checkout e9051e97994eb73b18c185268953efa68586f9fa
git apply security-research/poc/orderless_signer_capability_replay.patch
cargo test -p e2e-move-tests --lib orderless_signer_capability_proof_is_replayable_after_revoke -- --nocapture
cargo test -p e2e-move-tests --lib sequenced_signer_capability_proof_is_not_replayable_after_revoke -- --nocapture
cargo test -p e2e-move-tests --lib multisig_payload_rotation_capability_proof_is_replayable_after_revoke -- --nocapture
```

Public duplicate of https://github.com/aptos-labs/aptos-core/pull/20070. **Do not submit as-is.**
