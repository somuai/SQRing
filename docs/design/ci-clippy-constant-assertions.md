# Goal 11 fixture invariant lint repair

The latest exact-commit standard CI run (`44e0812`) passed coverage, the
benchmark, conformance, container smoke, kqueue parity, and soak jobs but
failed `Rust checks` because two Goal 11 test assertions evaluate only
constants. Their intent is to make fixture-capacity assumptions fail when
maintainers change the constants.

Move these two checks into const-evaluated assertions, preserving both
inequalities and the `-D warnings` gate. Do not suppress Clippy or change
benchmark parameters. The existing runtime test still exercises rollover
behavior. Verify with the exact local test and workspace Clippy; final
closeout still requires a new green exact-commit Linux CI run.

Alternative: assert on values read from a constructed store. Rejected here
because the guarded facts are fixture constants, not runtime state; adding
runtime indirection would obscure that intent. This repair does not change
the benchmark methodology or any measured result.

Local full-workspace Clippy then exposed a separate W3 evaluator type-complexity
lint that was not present in the earlier pushed commit. Introduce a type alias
for its vector-cache return value. The data and evaluation algorithm remain
unchanged. The existing W3 observation remains tied to evaluator commit
`4de77fd`; if it is presented as a result from the eventual submitted source
instead, rederive it on that committed source before making that claim.
