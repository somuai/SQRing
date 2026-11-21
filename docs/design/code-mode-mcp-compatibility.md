# Independent MCP client compatibility gate

Use the upstream TypeScript SDK version already locked in the third-party
fixture, not the benchmark controller or SQRing's own protocol types.
Exercise native stdio, the actual stdio proxy, and native Streamable HTTP
on a fresh loopback port. Check initialize, negotiated version, catalog
and one read where independent fixture data exists. For HTTP also verify
required-version header, unsupported-version rejection and session
termination. Record the observed version per route. These are limited
compatibility checks, not SDK certification or support for the current MCP
revision. In particular, a negative probe for 2026-07-28 must not be
reported as support for it. Keep the roadmap and prior-art discussion in
[the protocol outlook](mcp-code-mode-outlook.md).

## Local evidence, 2026-11-20

Ran with Node 22.18.0 and lockfile SDK 1.30.0 on macOS arm64:

```sh
node tests/fixtures/mcp-everything/check-sqring-compat.mjs \
  /absolute/path/to/iouring-mcp-redis "$(command -v python3)"
```

| Route | Negotiated version | Observed contract |
|---|---|---|
| Native stdio | 2024-11-05 | Listed 6 tools; no live Redis call |
| Proxied stdio | 2025-06-18 | Listed 8 tools; synthetic read returned the two expected rows |
| Native Streamable HTTP | 2025-11-25 | Listed 12 tools; empty memory read succeeded |

The live HTTP server returned 400 for missing and mismatched version headers
on an existing session, 400 with no session for a 2026-07-28 initialize
request, and 404 for a read after explicit session termination. The probe is
now wired into standard CI; no remote execution has occurred. This does not
exercise HTTP upstream proxying or implement the 2026-07-28 stateless
protocol. Retain existing working modes during any future negotiation update.

## Modern wire contract and migration boundary

The [versioning specification](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning)
requires per-request metadata and discovery, not a new value passed to
legacy `initialize`. The [HTTP binding](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http)
requires version/method/target routing metadata to agree with the body and
does not use legacy protocol sessions. An earlier rejection of modern
`initialize` is therefore not a meaningful modern-client probe by itself.

The compatibility harness now sends the actual stateless `server/discover`
wire request on the same fresh loopback endpoint. It records whether a
dual-era client would fall back, then verifies that fallback with the
pinned SDK. `--require-modern` independently gates discovery, stateless
list/read, version/method/target mismatch handling, and confirmation that
none of the modern calls allocated a legacy session. Keep this gate
separate from the expected-legacy baseline until implementation lands.

Observed on the same local binary: stateless discovery returned HTTP 400
without a modern JSON-RPC error code or a session ID. The legacy SDK
fallback passed on the same endpoint. The strict modern command exited 1.
Reproduce by appending `--require-modern` to the command above.

Implementation order: add a stateless routing/validation path with
canonical header comparison and server discovery, then bind reviewed tool
dispatch to request-local context. Preserve legacy dispatch unchanged.
Qualify independent SDK interoperability, required core schema/lifecycle
behavior, origin checks and cancellation before advertising support.

### Experimental implementation boundary

Gate the first positive wire slice behind the disabled-by-default
`code-mode-modern-http` Cargo feature. Enable it only for standalone
loopback HTTP with ephemeral memory, leaving configured deployments and
stdio untouched. Offer discovery, ping, list, and a single read through the
existing native memory engine, narrowed to the synthetic compatibility
namespace. Reject header/body mismatches before dispatch. Do not expose
other native tools or use self-reported client metadata for authorization.
This is a wire subset, not a modern MCP server certification.

### Experimental evidence

On macOS arm64, the strict wire probe passed with the experimental feature
and the pinned SDK's three legacy paths still passed. Discovery, list and
the no-session read returned 200. Unsupported versions, mismatched or
malformed routing headers, a legacy session on a modern call, writes, and
another agent's namespace were rejected. The base64-encoded reviewed tool
name worked; an invalid Origin got 403. The default build still returned
400 to stateless discovery and passed legacy fallback. Server unit
tests (32/32), targeted feature Clippy and workflow structure checks passed.

```sh
cargo build --locked --features code-mode-modern-http --bin iouring-mcp-redis
node tests/fixtures/mcp-everything/check-sqring-compat.mjs \
  target/debug/iouring-mcp-redis "$(command -v python3)" --require-modern
```

The raw wire probe is not itself an SDK check. Broader schemas,
authenticated identity, other tools and transport cancellation are
not qualified. Configured HTTP deployments do not enable this fixture path.

### Independent modern SDK check

Keep a separate pinned v2 SDK package fixture so upgrading the modern client
does not change the legacy passing baseline. Test the same public operations
through the v2 automatic negotiation on both binaries, with fresh
loopback-only processes. With the feature enabled, also require an explicit
version pin to pass; with the default binary, require that pin to fail rather
than silently falling back. No production endpoint or SDK dependencies are
changed by this test.

The v2.4.0 client exposed a real issue that the original wire probe missed:
it rejected `tools/list` without cache metadata. Discovery and list now
return `ttlMs: 0` and `cacheScope: "private"`, matching the conservative
defaults in the [SDK migration guide](https://ts.sdk.modelcontextprotocol.io/v2/migration/support-2026-07-28).

On macOS arm64 the v2 client auto-negotiated and completed the empty
memory read on both builds. A strict `2026-07-28` pin passed on the
feature build and returned `ERA_NEGOTIATION_FAILED` on the default
build. The v1 compatibility and strict raw-wire tests also passed. Both
SDK versions are pinned in separate lockfiles and CI exercises this matrix;
remote CI has not run.

The optional Rust module is absent from default Clippy coverage. Run the
same warnings-as-errors rule on the feature-enabled server binary before
its wire and SDK probes. Do not replace the default workspace gate with
an all-features run: default behavior needs its own evidence, and enabling
unrelated runtime features would change the compatibility matrix.

```sh
npm ci --ignore-scripts --prefix tests/fixtures/mcp-modern-client
node tests/fixtures/mcp-modern-client/check-sqring.mjs /path/to/default-binary legacy
node tests/fixtures/mcp-modern-client/check-sqring.mjs /path/to/feature-binary modern
```

### Workspace regression rerun

On the macOS arm64 worktree on 2026-11-20, the locked Rust workspace
build, default all-target tests, formatting check, and default all-target
Clippy with warnings denied all exited zero. The feature-specific Clippy
and build and the v1/v2 live client matrix also exited zero. The default
build refused the modern pin; the feature-enabled build completed the
pinned read. These runs used the current worktree, not a tagged candidate.
Linux-only and explicitly ignored tests were not exercised by the default
workspace command. The dedicated workflow passed `actionlint`; the seven
standard-workflow ShellCheck `SC2034` warnings also occur at `HEAD`.
No hosted checks, coverage or benchmark results are inferred from this rerun.
