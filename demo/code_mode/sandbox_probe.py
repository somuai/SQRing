"""Trusted acceptance probe: check synthetic host resources from the worker namespace."""
import json
from pathlib import Path
import socket
import subprocess
import sys
import tempfile

from linux_sandbox import prefix

PROBE = """
import errno, json, os, socket, sys
marker, port = sys.argv[1:]
try:
    with open(marker, 'rb') as handle:
        visible = bool(handle.read(1))
except FileNotFoundError:
    visible = False
try:
    with socket.create_connection(('127.0.0.1', int(port)), timeout=0.5):
        reached = True
except OSError as error:
    if error.errno not in (errno.ECONNREFUSED, errno.ENETUNREACH, errno.EHOSTUNREACH):
        raise
    reached = False
print(json.dumps({
  "host_marker_visible": visible,
  "host_listener_reachable": reached,
  "host_proc_visible": os.path.exists('/proc/1'),
  "credential_env_visible": 'SQRING_SYNTHETIC_CREDENTIAL' in os.environ,
}))
"""
DENIED = {"host_marker_visible": False, "host_listener_reachable": False,
          "host_proc_visible": False, "credential_env_visible": False}
NAMESPACE_POLICY_ERRORS = {
    "bwrap: setting up uid map: Permission denied": "uid-map",
    "bwrap: loopback: Failed RTM_NEWADDR: Operation not permitted": "loopback-setup",
}


def check():
    command, executable = prefix()
    with tempfile.TemporaryDirectory(prefix="sqring-linux-probe-") as directory:
        marker = Path(directory) / "host-only"
        marker.write_text("synthetic fixture marker")
        assert marker.read_text() == "synthetic fixture marker"
        with socket.socket() as listener:
            listener.bind(("127.0.0.1", 0))
            listener.listen(2)
            port = listener.getsockname()[1]
            with socket.create_connection(("127.0.0.1", port), timeout=2):
                accepted, _ = listener.accept()
                accepted.close()
            result = subprocess.run(
                [*command, "--", executable, "-I", "-S", "-B", "-c", PROBE, str(marker), str(port)],
                env={"SQRING_SYNTHETIC_CREDENTIAL": "fixture-only"}, check=True,
                capture_output=True, timeout=5, text=True)
    summary = json.loads(result.stdout)
    if summary != DENIED:
        raise RuntimeError("Linux sandbox boundary was not established")
    return summary


if __name__ == "__main__":
    try:
        print(json.dumps(check(), sort_keys=True))
    except subprocess.CalledProcessError as exc:
        reason = NAMESPACE_POLICY_ERRORS.get(exc.stderr.strip()) if exc.stderr else None
        if exc.returncode == 1 and reason:
            print(f"Bubblewrap namespace setup denied: {reason}", file=sys.stderr)
            sys.exit(78)
        # The probe input is synthetic and the child receives no host environment.
        detail = " ".join((exc.stderr or "")[:1024].split())
        detail = "".join(ch if ch.isprintable() else "?" for ch in detail)
        print(f"Bubblewrap probe exit {exc.returncode}: {detail or 'no child stderr'}",
              file=sys.stderr)
        sys.exit(1)
