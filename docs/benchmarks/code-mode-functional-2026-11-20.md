# Read-only composition: local correctness receipt

Darwin 27.0.0 arm64; Python 3.9.6; rustc 1.99.0. Working tree based on `5b531dd86c90bc280078ba2bcee411eeb7b9622f`, with uncommitted experiment files. Local build: `cargo build --locked --offline --bin iouring-mcp-redis` with development debug info and incremental builds disabled. This is not CI or a release build.

Run from the repo root:

    python3 -B -m unittest discover -s demo/code_mode -p 'test_*.py' -v
    python3 -B demo/code_mode/workflow.py --gateway /path/to/iouring-mcp-redis

Observed: seven unit/fixture tests passed. Direct stdio and the real gateway both returned the exact same ordered answers: Release (12 slides), missing, ambiguous. The gateway audit had exactly four successful upstream dispositions in order: search_decks, read_deck, search_decks, search_decks. No cache hits expected or observed.

SHA-256 at observation: binary `10b29b30e17a40d681c83cb4a51bf07e72470fc57f0fc6205669747e81046e94`; workflow.py `5a4d906ca4f934cb27eb7f96ada689114422e4bc82e8c6e96cbb33973ad383a4`; deck_fixture.py `ed40a038634bfc3590560127fc7c58910dd18f45519429292eeb7439a6726cd2`.

The controller ran trusted Python over synthetic data. No language model, generated code, Worker, deployment, provider account, timing or token measurement participated. This proves bounded fixture parity and the expected audit trace only. For the proposed comparison see [evaluation protocol](code-mode-evaluation.md).
