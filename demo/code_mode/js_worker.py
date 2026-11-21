"""Trusted, one-shot worker. stdout is reserved for a single bounded JSON value."""
import json
import sys


def main():
    # Parent supplies the installed dependency location, never a guest parameter.
    sys.path.insert(0, sys.argv[1])
    import quickjs
    raw = sys.stdin.buffer.read(65537)
    if len(raw) > 65536:
        raise ValueError()
    source, data = json.loads(raw)
    ctx = quickjs.Context()
    ctx.set_memory_limit(8 * 1024 * 1024)
    ctx.set_max_stack_size(128 * 1024)
    ctx.set_time_limit(0.10)
    ctx.set("inputJSON", json.dumps(data, allow_nan=False))
    result = ctx.eval("JSON.stringify((" + source + ")(JSON.parse(inputJSON)))")
    if not isinstance(result, str) or len(result.encode()) > 2048:
        raise ValueError()
    sys.stdout.write(result)


if __name__ == "__main__":
    try:
        main()
    except Exception:
        sys.exit("fixture guest rejected")
