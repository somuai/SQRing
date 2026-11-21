"""Fail-closed Linux driver evidence for disposable gateway fixture processes."""
import os
from pathlib import Path
import sys


DRIVERS = ("restricted-uring", "forced-legacy")


def require_driver_environment(expected):
    if expected is None:
        return
    if expected not in DRIVERS:
        raise ValueError("unrecognized Linux driver")
    if not sys.platform.startswith("linux"):
        raise ValueError("Linux driver qualification cannot run on this host")
    forced = os.environ.get("MONOIO_FORCE_LEGACY_DRIVER", "").lower() in {"1", "true", "yes"}
    if forced != (expected == "forced-legacy"):
        raise ValueError("legacy override does not match the selected driver")


def attest_linux_driver(pid, expected):
    if expected is None:
        return
    require_driver_environment(expected)
    links = [os.readlink(entry) for entry in Path(f"/proc/{pid}/fd").iterdir()]
    assert_driver_descriptors(links, expected)


def assert_driver_descriptors(links, expected):
    has_ring = "anon_inode:[io_uring]" in links
    has_epoll = "anon_inode:[eventpoll]" in links
    if not ((expected == "restricted-uring" and has_ring)
            or (expected == "forced-legacy" and has_epoll and not has_ring)):
        raise ValueError(f"gateway driver attestation failed: expected {expected}, ring={has_ring}")
