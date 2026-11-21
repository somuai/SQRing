# Code Mode candidate build and SDK checks on macOS — 2026-11-21 IST

The source was a scoped SSD snapshot of `5b531dd86c90bc280078ba2bcee411eeb7b9622f`
plus the working-tree Code Mode source, workflows, pinned fixtures and shareable
test receipts. This was not a build of that commit alone or of a pushed candidate.
The host was arm64 macOS, Rust 1.99.0, and Node 23.11.0. Cargo used its locked
offline dependencies. Both SDK fixture installs used their lockfiles with install
scripts disabled. QuickJS 1.19.4 was built from the hash-pinned distribution in a
fresh Python 3.11 environment on the SSD.

| Check | Result |
|---|---|
| Workspace formatting | Pass |
| Default gateway binary, fresh locked build | Pass |
| Code Mode Python suite against the fresh default binary | 58 passed |
| Legacy SDK compatibility check | Native stdio, proxied stdio, and native Streamable HTTP passed; proxied and HTTP checks performed reads |
| SDK v2 against the default binary | Auto negotiation completed a legacy read; an explicit modern version pin was refused |
| Opt-in HTTP gateway binary, locked build and Clippy with warnings denied | Pass |
| SDK v2 against the opt-in binary | Auto negotiation and explicit modern pin both completed the fixture read |

The first Python invocation failed in the scope check because Python 3.14
could not import the compiled extension from a Python 3.9 cache. The test
passed, without changing the test or skipping it, in the pinned Python 3.11
environment. The offline npm attempt also reported an uncached package; the
clean locked install then succeeded using an SSD-backed cache and the registry.

| Artifact | SHA-256 |
|---|---|
| `Cargo.lock` | `bf0f9c5217e0edc40f368633367b92325df44dce243f109c8a42161560c2a4cd` |
| Default gateway binary | `0093f498f61850d656c640ad7cc018e000559c309fead388c1adebf8add7a3eb` |
| Opt-in gateway binary | `c8778319abd850dd8313d50998e3f91d944e97752fecaeb0d918648390293bcb` |

## Default Rust workspace follow-up

The candidate's changed Rust inputs and both workflow files matched the
SSD snapshot byte for byte. `cargo test --locked --offline --workspace
--all-targets` completed with **241 passed, zero failed, 11 ignored** across
32 test binaries. `cargo clippy --locked --offline --workspace --all-targets
-- -D warnings` also passed. Ignored tests are not credited as passes.

| SSD log | SHA-256 |
|---|---|
| `macos-workspace-test.log` | `3049b16c51567a9695b940d4abd5a137b1b5349c53e7baebd8639f0f97addbe1` |
| `macos-workspace-clippy.log` | `dd7358d6294bc76f0098a50e7b2fa6dd641bc987d10920b46ce46aedd2a068b4` |

These checks establish a fresh local build, the exercised wire subset and the
default macOS workspace regression result. They do not replace Linux namespace
or driver qualification, all platform/feature branches of the CI matrix, or
both hosted workflow results on the same exact candidate SHA. No holdout or
performance measurement was run.
