# Composed read-only MCP workflow (functional spike)

This is **trusted, fixed Python** calling two synthetic deck tools over newline-delimited MCP stdio. It is neither an arbitrary-code executor nor an LLM trial. Two routes run identical code so that a mismatch isolates a gateway/fixture correctness issue; the direct route is not a measured model-turn baseline. No credentials, Canva integration, cache policy or subscription required.

From the repository root:

    python3 -B -m unittest discover -s demo/code_mode -p 'test_*.py' -v
    python3 -B demo/code_mode/workflow.py --fixture-only
    python3 -B demo/code_mode/workflow.py --gateway /absolute/path/to/iouring-mcp-redis

The third command must receive a locally built SQRing executable. It runs fresh direct and gateway sessions against the same synthetic fixture and validates the complete gateway audit before printing JSON. A missing executable or failed audit is an error, not a fallback pass. To preserve a run, redirect stdout to a new results file and record the binary's SHA-256, source commit, and hashes of these scripts alongside it. Raw fixture stderr lives only in a temporary directory.

The unique exact-title lookup returns just title and slide count. A substring candidate must not be selected as an exact match. Missing and duplicate exact-title cases stop without fetching details. Expected uncached call sequence across the three cases: search, detail, search, search. Tool discovery/initialization are separate protocol messages, not tool calls.

`catalog.py` remains the earlier offline single-tool declaration experiment. `workflow.py` tests the runtime route, not generated declarations: it accepts exactly the reviewed fixture definitions for the two bound methods, ignores unrelated advertised tools, rejects incomplete catalogs and verifies bounded call order. No timings, token counts, security certification, or model speedups are inferred.
# Optional fixture-only JavaScript execution

From the repository root with a built gateway, run the following (a C compiler
is needed for the hash-pinned QuickJS source distribution):

```sh
v=$(mktemp -d)
python3 -m venv "$v"
"$v/bin/python" -m pip install --require-hashes -r demo/code_mode/requirements-fixture.txt
"$v/bin/python" -B demo/code_mode/isolated_checks.py -v
"$v/bin/python" -B demo/code_mode/isolated.py --gateway target/debug/iouring-mcp-redis
```

Local macOS arm64 result (2026-11-20): six executor checks and seven existing
fixture checks passed. The direct oracle and the JS-assisted real gateway
returned Release / 12, missing, ambiguous. Four successful upstream calls
appeared in order, with no cache hit. The engine evaluated reviewed JS; there
was no model or Cloudflare deployment. The host independently verifies both
selection and projection for this narrow task. This is not a general capability
broker, an OS sandbox certification or a benchmark. See the
[execution boundary](../../docs/design/code-mode-isolated-fixture.md).

## Fault qualification

Run with the same fixture Python environment and a freshly built gateway:

```sh
"$v/bin/python" -B demo/code_mode/fault_gate.py --gateway target/debug/iouring-mcp-redis \
  --trials 100 --seed 20261120 --require-gateway-audit
```

The harness uses an explicit cooperative shutdown option on an ephemeral,
uncached stdio gateway. It checks the interruption marker in the gateway's
audit, not just a broker timeout or an arbitrary transport error. To inspect
the distinct hard-stop lifecycle, run with `--hard-stop` and omit
`--require-gateway-audit`; successful lifecycle cleanup is not audit
qualification. Neither path establishes the final upstream outcome.

Pass `--receipts /absolute/private/output/receipts.sqlite3` to
`isolated.py` to retain broker receipts across restarts. Omit it for a
temporary ledger. Reopening reconciles pending intents as
`restart_unknown`; this never replays a call. Run only in a private fixture
directory on a local filesystem. The lock excludes concurrent processes,
and the bound is deliberately fail-closed rather than pruning evidence.

## Frozen workload correctness rehearsal

```sh
"$v/bin/python" -B demo/code_mode/paged_replay.py --gateway target/debug/iouring-mcp-redis --split tuning
```

This exercises frozen V1 tuning cases on direct stdio, fixed composition
through SQRing, and reviewed JS projection through SQRing. The synthetic
upstream records actual page attempts independently of the controller. The
replay checks exact answers and exact page traces, plus gateway receipts on
both SQRing routes. A late application-level unavailability response
must discard previous partial results and must not trigger a retry.
The rehearsal emits no timings or provider metrics; it is not a run of the
registered four-arm agent study. Do not run the holdout before registration.

Record the broader **local runtime pilot** and verify its terminal records:

```sh
"$v/bin/python" -B demo/code_mode/local_pilot.py --gateway target/debug/iouring-mcp-redis > tuning.jsonl
"$v/bin/python" -B demo/code_mode/local_pilot.py --verify tuning.jsonl
```

The randomized pilot adds a declarative SQRing route (D). Timer scope
includes session startup and shutdown. These fixed routes do not invoke a
provider, so the manifest and verifier explicitly exclude agent claims.

## Registration and offline scoring

Use `registration.py freeze config.json` to emit a proposed registration
to stdout and its canonical SHA-256 to stderr. Supply a seed, repetitions,
resamples, exact setup identities, and reviewed positive limits as defined
in the script. Obtain an independently dated record of the digest **before**
executing the holdout. The tool does not stamp or approve it for you.

Before any trial, compare the actual input files with the registration:

```sh
python3 -B demo/code_mode/registration.py check-setup registration.json \
  --expected-digest "$REGISTERED_DIGEST" --gateway "$GATEWAY_BIN" \
  --runner "$RUNNER_ARTIFACT" --host-manifest "$HOST_MANIFEST"
```

The receipt verifies file identity only; it cannot qualify a host or
authenticate the registration date. Keep the run artifacts read-only.

After the study, `registration.py score registration.json --expected-digest SHA attempts.jsonl`
requires a complete registered receipt with a start/terminal pair per attempt.
It checks count and order and recomputes correctness from answers and page
receipts and ordered gateway audit metadata. Every row needs block, arm,
case_id, route, status, answer, page_attempts, gateway_audit (null for
direct or missing audit; otherwise ordered tool/source/status/interrupted tuples),
input_tokens, output_tokens and cost_microusd (each nullable), and elapsed_ns.
Retain independent raw observations,
and use the full evaluation protocol for timing, cost, and adoption judgments.
