# Evidence — CAND-001

## Command

```
cd /tmp/aptos-mainnet   # e9051e97994eb73b18c185268953efa68586f9fa
cargo test -p aptos-types --lib cross_message_signature_does_not_poison_aggregation -- --nocapture
```

## First polarity (asserted *fixed* behavior)

The original `main` #20335 regression assertions failed on this commit:

```
assertion `left == right` failed
  left:  (..., AggregateSignature { validator_bitmask: BitVec { inner: [252] }, sig: Some(a45c5a03...) })
  right: (..., AggregateSignature { validator_bitmask: BitVec { inner: [248] }, sig: Some(b70bb238...) })
test ledger_info::tests::cross_message_signature_does_not_poison_aggregation ... FAILED
```

Bitmask `[252]` vs `[248]` shows the extra attacker bit was kept. `aggregate_and_verify` returned `Ok`.

## Impact polarity (asserted *vulnerable* behavior)

Test rewritten to assert:

1. Honest-only aggregate verifies (negative control).
2. With poison, `aggregate_and_verify` returns `Ok`.
3. Returned aggregate ≠ honest aggregate.
4. `verify_multi_signatures` on the returned aggregate is `Err`.
5. Attacker remains in `all_voters()` (count 6).

```
   Compiling aptos-types v0.0.3 (/tmp/aptos-mainnet/types)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 7.74s
     Running unittests src/lib.rs (target/debug/deps/aptos_types-484839354a4219e7)

running 1 test
test ledger_info::tests::cross_message_signature_does_not_poison_aggregation ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 236 filtered out; finished in 0.01s
```

## Negative control

Same test, before adding poison: `verify_multi_signatures(&ledger_info, &honest_sig)` succeeds (`expect("honest quorum must verify")`).

## What was not run

- Full `aptos-consensus` `buffer_item` injection test (heavier compile). Injection is from source: Executed/Signed arms compare `commit_info` only; Ordered-stage `create_signature_aggregator` already requires full LedgerInfo equality.
- End-to-end multi-validator commit of the invalid certificate through `commit_ledger`.

---

# Evidence — CAND-007

## Command

```
cd /tmp/aptos-mainnet   # e9051e97994eb73b18c185268953efa68586f9fa
# git apply /workspace/security-research/poc/orderless_signer_capability_replay.patch
cargo test -p e2e-move-tests --lib replayable_after_revoke -- --nocapture
```

## Result (vulnerable polarity, 2026-08-28)

```
    Finished `test` profile [unoptimized + debuginfo] target(s) in 3m 16s
     Running unittests src/lib.rs (target/debug/deps/e2e_move_tests-fa377203ea47e56a)

running 3 tests
test tests::offer_signer_capability::sequenced_signer_capability_proof_is_not_replayable_after_revoke ... ok
test tests::offer_signer_capability::orderless_signer_capability_proof_is_replayable_after_revoke ... ok
test tests::offer_signer_capability::multisig_payload_rotation_capability_proof_is_replayable_after_revoke ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 352 filtered out; finished in 9.09s
```

## Negative control

`sequenced_signer_capability_proof_is_not_replayable_after_revoke`: a sequenced offer consumes sequence number 0; the same signed proof then Move-aborts and the offer is not restored.

## What the tests show

1. Orderless offer → revoke → same proof accepted again. Alice's sequence number stays 0. Requires `ORDERLESS_TRANSACTIONS` + `TRANSACTION_PAYLOAD_V2`.
2. Sequenced path consumes the nonce (negative control).
3. Multisig inner payload (does not require orderless): after `create_with_existing_account_call` with Bob as 1-of-1 owner, Bob executes `offer_rotation_capability` as inner payload; Alice's seq does not change; after revoke, the same signed proof reinstalls the offer.

## Duplicate

Public `main` PR #20070 (`cc09f4c5f6`, 2026-08-04). Abort codes on `main`: `ESEQ_NUM_PROOF_REPLAYABLE_CONTEXT` = `0x3_0000 + 31` (account), `+ 26` (multisig_account).

## Environment note

`sudo apt-get install -y libstdc++-14-dev` was required so clang++ (GCC 14 selected) could find C++ headers for RocksDB.
