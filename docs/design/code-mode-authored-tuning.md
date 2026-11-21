# Model-authored projection tuning

Add a separate tuning profile using variant 3, never the holdout. Preserve
the staged A/B/D routes. C asks the cached local model once per attempt to
write a pure JavaScript projection from the public schema and task. Charge
that call to C even if the result is rejected. The broker owns all MCP
operations; it runs the program on each page in a new Linux namespace with
no tools or I/O bindings and compares the output against its exact approved
projection. A wrong or malformed program fails the attempt without repair or
replay. The model never sees oracle outputs, transport credentials or a host
path. Other arms are not charged for code generation they do not perform.

Before touching a model endpoint or opening a fixture, run the live trusted
sandbox probe and an isolated engine smoke test. Refuse macOS, missing
launcher, or any probe failure; no process-only fallback. The mode is solely
synthetic and read-only, not permission to treat arbitrary live tools as
safe. This advances the C/D comparison without claiming coverage of joins,
full Code Mode bindings or production isolation.

Run on a qualified Linux host with the pinned fixture dependencies, a
fresh gateway binary and a loopback-only, cloud-disabled Ollama server
using the already-cached local model:

```sh
evidence_dir=$(mktemp -d)
python3 -B demo/code_mode/model_action_pilot.py --profile authored \
  --model qwen2.5:3b-instruct --port 11483 --gateway /path/to/iouring-mcp-redis \
  --program-evidence-parent "$evidence_dir" > "$evidence_dir/authored.jsonl" &&
python3 -B demo/code_mode/verify_action_pilot.py "$evidence_dir/authored.jsonl" \
  --program-store "$evidence_dir"/sqring-programs-*
```

On macOS the command exited 2 at Linux isolation preflight, before any
model request. A unit test checks the C path always requests the sandbox.
The [Linux run](../benchmarks/code-mode-authored-tuning-2026-11-21.md)
records the completed falsification of this specific authoring prompt and
model setup. The pilot retains
the exact UTF-8 program in a newly created private evidence directory,
separate from the JSONL. Store by digest before execution and verify
length and hash without importing or executing it. Never publish the
directory without manual review. A program with no digest (provider
failure or rejected output) leaves no source file.

For the SSD-backed Lima tuning run, keep inference on the Mac using the
cached, digest-checked model and bind Ollama to a separate cloud-disabled
loopback endpoint. An SSH reverse forward binds that endpoint to guest
loopback only. Run the gateway, controller and namespace worker in Linux.
The worker still has no network namespace access to the controller or the
tunnel. This avoids duplicating model weights or using a cloud endpoint.
Record the split topology; the resulting latency cannot be compared with
prior on-host or dedicated-hardware measurements. Keep program evidence
and the raw receipt private until they have been reviewed.
