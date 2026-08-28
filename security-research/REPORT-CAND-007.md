# Sequence-number proofs remain replayable in orderless transactions and multisig inner payloads

## 1. Title

Signed sequence-number proofs (`offer_signer_capability`, `offer_rotation_capability`, key rotation, `create_with_existing_account`) can be replayed after revoke when execution does not increment the proof-bearing account's sequence number.

## 2. Suggested severity and reward tier

- Technical class: Transaction authentication / replay (capability-offer restoration without a new signature)
- Program mapping: unauthorized state transition on accounts that have been migrated to multisig, and on orderless senders if that feature is live
- Severity if novel: **High** (unauthorized restoration of rotation/signer capability offers)
- **Do not pay the $100 submission fee for this finding as currently framed.** It is publicly fixed on `main` as PR #20070 (2026-08-04). Treat as a likely duplicate / already-known issue.

## 3. Vulnerability class

Transaction authentication and replay.

## 4. In-scope target

https://github.com/aptos-labs/aptos-core/tree/mainnet (`aptos-move/framework/aptos-framework`)

## 5. Exact `mainnet` commit

`e9051e97994eb73b18c185268953efa68586f9fa` (node v1.48.6)

## 6. Mainnet reachability

- Multisig accounts: enabled on mainnet for years. Inner payload execution does not increment the proof-bearing account's sequence number. This path does **not** require orderless.
- Orderless: `ORDERLESS_TRANSACTIONS` and `TRANSACTION_PAYLOAD_V2` are in `FeatureFlag::default_features()` (genesis/test default). Live mainnet bitset was not queried (no public-network testing).
- `create_with_existing_account` is callable by any sender holding a signed creation message.

## 7. Affected files, functions, and line references

On this commit, these entry points have no `assert_seq_num_proof_replay_protected`:

- `aptos-move/framework/aptos-framework/sources/account/account.move`: `offer_signer_capability`, `offer_rotation_capability`, `rotate_authentication_key`, `rotate_authentication_key_with_rotation_capability`, `upsert_ed25519_backup_key_on_keyless_account`
- `aptos-move/framework/aptos-framework/sources/multisig_account.move`: `create_with_existing_account`, `create_with_existing_account_and_revoke_auth_key`

`transaction_context::is_orderless_txn` / `is_multisig_payload_txn` do not exist here.

## 8. Executive summary

A signed proof that embeds `Account.sequence_number` is supposed to be single-use because a successful submitting transaction advances that sequence number. Orderless transactions and multisig inner payloads do not advance the proof-bearing account's sequence number, so the same signature remains valid after a revoke.

## 9. Violated security invariant

A signed proof embedding `sequence_number` is single-use.

## 10. Technical root cause

The nonce in `RotationCapabilityOfferProofChallengeV2` / `SignerCapabilityOfferProofChallengeV2` / `RotationProofChallenge` / `MultisigAccountCreationMessage` is the account sequence number. Nothing in these functions checks that the current execution context actually consumes that sequence number.

## 11. Attacker prerequisites

- Multisig path: the target account has been migrated to a multisig the attacker owns (or the attacker is an owner), and the attacker captured the original signed proof bytes.
- Orderless path: orderless feature enabled; the attacker can cause the proof-bearing account to submit another orderless transaction containing the captured proof.
- `create_with_existing_account`: anyone holding Alice's signed migration message.

## 12. Complete exploit sequence

See CANDIDATES.md CAND-007 (multisig inner payload, no orderless required).

## 13. Concrete impact

Unauthorized restoration of a revoked signer/rotation capability offer without a new signature from the original key. Not demonstrated as theft of funds in this PoC; it is restoration of a capability offer that can then be claimed.

## 14. PoC source

`security-research/poc/orderless_signer_capability_replay.patch`

## 15. Reproduction commands

```
cd /tmp/aptos-mainnet
git apply /path/to/security-research/poc/orderless_signer_capability_replay.patch
cargo test -p e2e-move-tests --lib replayable_after_revoke -- --nocapture
```

## 16. Expected output

Three tests `ok` on this commit (vulnerable polarity). On `main` after #20070, the orderless and multisig tests abort with `ESEQ_NUM_PROOF_REPLAYABLE_CONTEXT`.

## 17. Negative control

Sequenced offer consumes sequence number 0; replay aborts; offer is not restored.

## 18. Supporting evidence

`security-research/EVIDENCE.md` (CAND-007 section). Test log: 3 passed, 9.09s.

## 19. Recommended remediation

Port #20070: reject these proofs when `is_orderless_txn()` or `is_multisig_payload_txn()`.

## 20. Regression tests

The three tests in the patch, inverted to expect the abort on a patched tree.

## 21. Scope analysis

In-scope framework modules. Not DAG, experimental, pepper, AIP-103, or AIP-104.

## 22. Duplicate and prior-fix analysis

**Public duplicate:** https://github.com/aptos-labs/aptos-core/pull/20070 merged to `main` 2026-08-04. Not present on `mainnet` or `aptos-release-v1.48`. No missed function vs that PR found on this pass.

## 23. Remaining assumptions

- Live mainnet orderless bitset was not queried.
- PoC restores a capability *offer*, not a claimed `SignerCapability` resource already extracted by a third party.

## 24. Confidence assessment

| Gate | Score | Note |
|---|---|---|
| In-scope | High | framework account/multisig |
| Mainnet reachability | High (multisig); Medium (orderless) | multisig live for years |
| Technical correctness | High | e2e PoC |
| Reproducibility | High | deterministic e2e |
| Security impact | High if novel | offer restore / replay |
| Severity | High | |
| Novelty | **Low** | public #20070 |
| Triage resistance | Low | "already fixed on main" |

**Submission recommendation: no** unless a remaining unfixed variant is proven.
