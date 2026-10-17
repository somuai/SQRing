# Local quality verification — 2026-10-17 IST

Source checkout: `4de77fd9b1c381fa273f82e9e831cc0b70cde7ca` plus uncommitted
Goal 11 compile-time-assertion and W3 type-alias lint repairs. This is a
local verification note transcribed from the observed terminal run, not a
green exact-commit CI artifact.

Platform: macOS Darwin 27.0.0, arm64, Apple M4 Pro. The persistence tests
used the legacy runtime; this says nothing about Linux `io_uring`.

| Order | Command | Observed outcome |
|---:|---|---|
| 1 | `cargo fmt --all --check` | Exit 0, no diff. |
| 2 | `cargo build --locked --workspace --all-targets` | Exit 0; `Finished dev profile`. |
| 3 | `cargo test --locked --workspace --all-targets` | Exit 0; the Goal 11 fixture test, gateway tests and workspace suites passed. Ignored diagnostics remained ignored. |
| 4 | `cargo clippy --locked --workspace --all-targets -- -D warnings` | Exit 0; `Finished dev profile`. |
| 5 | `cargo llvm-cov clean --workspace`, then `cargo llvm-cov --package sqring-memory --lib --summary-only --fail-under-lines 90` | Both exit 0; 35 passed, 0 failed, 1 ignored; 2,695 lines, 117 missed, **95.66%**. |

The earlier pushed standard CI at `44e0812f` remains **failed**, because the
unrepaired Goal 11 assertions were present there. This local result does not
close Goal 12 or Goal 13. A reviewed commit and standard plus dedicated Linux
CI on the same final SHA are still required.
