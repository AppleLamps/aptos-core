# Aptos Network Bug Bounty — Scope Record

## Program

- Platform: HackenProof
- URL: https://hackenproof.com/programs/aptos-network
- KYC required, PoC required, $100 submission fee
- Rewards: Critical up to $100,000; High up to $50,000; Medium up to $5,000; Low $0
- Last program-page fetch: 2026-08-28

## In-scope target

- Repository: https://github.com/aptos-labs/aptos-core/tree/mainnet
- Exact branch: `mainnet` (not `main`, not a release branch)
- Recorded commit: `e9051e97994eb73b18c185268953efa68586f9fa`
- Commit date: 2026-08-11 17:23:37 -0400
- Subject: `[aptos-release-v1.48] Bump version to 1.48.6`
- Node version: `1.48.6` (`aptos-node/Cargo.toml`)
- Gas feature version latest in this tree: `RELEASE_V1_48` = 52

Workspace clone used for artifacts is a fork (`AppleLamps/aptos-core`) currently branched from `main`. The analyzed code is an isolated git worktree of `origin/mainnet` at `/tmp/aptos-mainnet` at the commit above. `git ls-remote` of `https://github.com/aptos-labs/aptos-core.git` `refs/heads/mainnet` matched this hash.

## Out of scope (program page)

- `consensus/src/dag`
- `experimental`
- `keyless/pepper`
- AIP-103 Permissioned Signer
- AIP-104 Account Abstraction
- Test / build infrastructure attacks
- Social engineering
- Network-layer DoS
- DoS affecting a downstream Consensus Observer node that requires a Validator Node
- DoS on API or Indexer

## Eligibility constraints

- Reproducible using currently in-scope code
- Based on current mainnet configuration
- Must affect features that are enabled or set to be enabled via governance
- All testing local only (no mainnet/testnet/devnet interaction)
- Report within 24 hours of discovery via HackenProof only
- Duplicates are not rewarded
- External dependency issues are in scope when they concretely impact Aptos Network through in-scope code

Older `SECURITY.md` language (not on the current HackenProof page, but historically used by Aptos): bugs already fixed on `main` may be treated as out of scope / known. Treat publicly merged `main` security patches as likely duplicates unless a remaining unfixed variant is proven.

## DoS mapping

- Implementation flaw that can be fixed without a hard fork: may qualify as Medium
- Network DoS, API/indexer DoS, Consensus Observer DoS requiring a validator: out of scope
- Total loss of liveness / non-recoverable partition: explicitly interesting (higher severity if hard-fork required)

## Local environment

- OS: Linux 6.12.94+
- rustc 1.94.1, cargo 1.94.1 (matches `rust-toolchain.toml` channel 1.94.1)
- Analysis worktree: `/tmp/aptos-mainnet` @ `e9051e97994eb73b18c185268953efa68586f9fa`
- Artifact branch: `cursor/aptos-network-audit-1e56` (from workspace `main`)
- Working tree at analysis start: clean
