"""Content-addressed copies of synthetic authored programs. Never imports them."""
import hashlib
import os
from pathlib import Path
import re
import stat
import tempfile

MAX_SOURCE_BYTES = 8192


def new_store(parent):
    # mkdtemp creates a fresh private directory; never reuse a prior run's store.
    return Path(tempfile.mkdtemp(prefix="sqring-programs-", dir=parent))


def load_source(store, digest, length):
    if not isinstance(digest, str) or not re.fullmatch(r"[0-9a-f]{64}", digest):
        raise ValueError("invalid source digest")
    if type(length) is not int or not 1 <= length <= MAX_SOURCE_BYTES:
        raise ValueError("invalid source length")
    fd = os.open(store / (digest + ".js"), os.O_RDONLY | os.O_NOFOLLOW | os.O_NONBLOCK)
    with os.fdopen(fd, "rb") as handle:
        info = os.fstat(handle.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_size != length:
            raise ValueError("invalid program evidence file")
        raw = handle.read(MAX_SOURCE_BYTES + 1)
    if len(raw) != length or hashlib.sha256(raw).hexdigest() != digest:
        raise ValueError("program evidence hash or length mismatch")
    return raw.decode("utf-8")


def save_source(store, source):
    raw = source.encode("utf-8")
    if not 1 <= len(raw) <= MAX_SOURCE_BYTES:
        raise ValueError("program source exceeds evidence bound")
    digest = hashlib.sha256(raw).hexdigest()
    path = store / (digest + ".js")
    try:
        fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    except FileExistsError:
        load_source(store, digest, len(raw))
    else:
        with os.fdopen(fd, "wb") as handle:
            handle.write(raw)
            handle.flush()
            os.fsync(handle.fileno())
    return digest, len(raw)
