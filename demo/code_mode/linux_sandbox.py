"""Fail-closed Linux launcher for the reviewed Code Mode fixture worker."""
import importlib.util
from pathlib import Path
import os
import shutil
import sys


def prefix():
    if not sys.platform.startswith("linux"):
        raise ValueError("OS-isolated fixture requires Linux")
    if os.geteuid() == 0:
        raise ValueError("fixture isolation requires an unprivileged user")
    launcher = shutil.which("bwrap")
    if launcher is None:
        raise ValueError("bubblewrap is required; no unsandboxed fallback")
    runtime = Path(sys.base_prefix).resolve()
    if runtime in map(Path, ("/", "/usr", "/usr/local", "/opt", "/home", "/tmp")):
        raise ValueError("use a dedicated, trusted Python installation")
    executable = Path(sys.executable).resolve().relative_to(runtime)
    command = [str(Path(launcher).resolve()), "--unshare-user", "--unshare-pid",
               "--unshare-ipc", "--unshare-net", "--unshare-uts", "--die-with-parent",
               "--new-session", "--clearenv", "--setenv", "LD_LIBRARY_PATH", "/runtime/lib",
               "--cap-drop", "ALL", "--chdir", "/",
               "--ro-bind", str(runtime), "/runtime"]
    for library in ("/lib", "/lib64"):
        if Path(library).exists():
            command.extend(("--ro-bind", library, library))
    return command, str(Path("/runtime") / executable)


def worker_command(source):
    command, executable = prefix()
    # Only importable package paths needed for the pinned fixture are mounted.
    package_spec = importlib.util.find_spec("quickjs")
    extension_spec = importlib.util.find_spec("_quickjs")
    if not package_spec or not package_spec.origin or not extension_spec or not extension_spec.origin:
        raise ValueError("pinned QuickJS fixture runtime is unavailable")
    package = Path(package_spec.origin).resolve().parent
    extension = Path(extension_spec.origin).resolve()
    return [*command, "--ro-bind", str(package), "/deps/quickjs",
            "--ro-bind", str(extension), f"/deps/{extension.name}",
            "--ro-bind", str(source), "/worker.py", "--",
            executable, "-I", "-S", "-B", "/worker.py", "/deps"]
