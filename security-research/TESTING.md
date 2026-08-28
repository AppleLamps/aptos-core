# Testing Log

## Environment

```
rustc 1.94.1 (e408947bf 2026-03-25)
cargo 1.94.1 (29ea6fb6a 2026-03-24)
lld installed via apt (lld-18) after initial link failure: clang: error: invalid linker name in argument '-fuse-ld=lld'
```

Worktree: `/tmp/aptos-mainnet` @ `e9051e97994eb73b18c185268953efa68586f9fa`

## Commands

### Identity

```
git status --short          # clean
git rev-parse HEAD          # workspace main 2654ba22b4...
git ls-remote --heads origin mainnet
# e9051e97994eb73b18c185268953efa68586f9fa
git ls-remote --heads https://github.com/aptos-labs/aptos-core.git mainnet
# same hash
```

### CAND-001 PoC (completed)

Patch: `security-research/poc/cross_message_signature_poison.patch`

```
cd /tmp/aptos-mainnet
cargo test -p aptos-types --lib cross_message_signature_does_not_poison_aggregation -- --nocapture
```

Result on `e9051e9799` (vulnerable polarity): **ok** (poisoned aggregate returned, does not verify; honest-only aggregate does).

First polarity (asserting the *fixed* equality): **FAILED** with bitmask `[252]` vs `[248]`.

Linker prerequisites in this environment: `apt install lld libssl-dev pkg-config`.

### CAND-007 PoC (passed on mainnet commit, 2026-08-28)

```
    Finished `test` profile [unoptimized + debuginfo] target(s) in 3m 16s
     Running unittests src/lib.rs (target/debug/deps/e2e_move_tests-fa377203ea47e56a)

running 3 tests
test tests::offer_signer_capability::sequenced_signer_capability_proof_is_not_replayable_after_revoke ... ok
test tests::offer_signer_capability::orderless_signer_capability_proof_is_replayable_after_revoke ... ok
test tests::offer_signer_capability::multisig_payload_rotation_capability_proof_is_replayable_after_revoke ... ok

test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 352 filtered out; finished in 9.09s
```

All three tests used the vulnerable polarity (assert the replay succeeds on this commit). Sequenced path is the negative control.

Prerequisite in this environment after CAND-001's `lld`/`libssl-dev`: `sudo apt-get install -y libstdc++-14-dev` (clang++ selected GCC 14, but only libstdc++-13-dev was present).

### CAND-007 PoC commands

Patch: `security-research/poc/orderless_signer_capability_replay.patch`

```
cd /tmp/aptos-mainnet
cargo test -p e2e-move-tests --lib orderless_signer_capability_proof_is_replayable_after_revoke -- --nocapture
cargo test -p e2e-move-tests --lib sequenced_signer_capability_proof_is_not_replayable_after_revoke -- --nocapture
cargo test -p e2e-move-tests --lib multisig_payload_rotation_capability_proof_is_replayable_after_revoke -- --nocapture
```

Expected on this commit (vulnerable polarity): all three `ok`.
Expected on `main` after #20070: orderless and multisig tests abort with `ESEQ_NUM_PROOF_REPLAYABLE_CONTEXT`; sequenced negative control still rejects replay.

### Not yet run

- `cargo test -p aptos-consensus buffer_item`
- Framework royalty test from #20385 against this tree (would fail before the one-line `royalty()` fix)
- e2e-move-tests for closures / enum tags / serialize_effects (already present as regressions for patched bugs)
- JWK / chunky-DKG validator-txn verification tests
- State-proof / waypoint ratchet adversarial cases
