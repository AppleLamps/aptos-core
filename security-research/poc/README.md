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
