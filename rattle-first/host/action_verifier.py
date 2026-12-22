"""Read-only per-action verification probes.

Each probe checks one observable result. It never executes, approves or
authorizes an action.

Probe results:
- True: the checked result is observed now.
- False: the checked result is not observed now.
- None: no read-only probe exists for this action, or the request is invalid.

open_app uses the process probe in launch_verifier. open_url has no reliable
local probe. run_command allows only read-only commands with no file system
change, so it has no probe. read_file, list_directory and write_file check the
file system directly.
"""
import os

from launch_verifier import is_running

VERIFICATION_CODES = {
    "open_app": ("VERIFIED_APP_RUNNING", "VERIFICATION_FAILED_APP_NOT_RUNNING"),
    "open_url": ("VERIFIED_ACTION_EFFECT", "VERIFICATION_FAILED_ACTION_EFFECT"),
    "read_file": ("VERIFIED_FILE_READABLE", "VERIFICATION_FAILED_FILE_NOT_READABLE"),
    "list_directory": ("VERIFIED_DIRECTORY_LISTABLE",
                       "VERIFICATION_FAILED_DIRECTORY_NOT_LISTABLE"),
    "write_file": ("VERIFIED_FILE_WRITTEN", "VERIFICATION_FAILED_FILE_NOT_WRITTEN"),
    "run_command": ("VERIFIED_ACTION_EFFECT", "VERIFICATION_FAILED_ACTION_EFFECT"),
}


def verification_codes(action):
    return VERIFICATION_CODES.get(action)


def _target_path(request):
    path = request.get("path")
    if not isinstance(path, str) or not path:
        return None
    return path


def probe(request, *, system=None, runner=None):
    if not isinstance(request, dict):
        return None
    action = request.get("action")
    if action == "open_app":
        return is_running(request, system=system, runner=runner)
    if action in ("open_url", "run_command"):
        return None
    if action not in ("read_file", "list_directory", "write_file"):
        return None
    path = _target_path(request)
    if path is None:
        return None
    if action == "write_file":
        content = request.get("content")
        if not isinstance(content, str):
            return None
        if not os.path.isfile(path):
            return False
        try:
            with open(path, "rb") as handle:
                return handle.read() == content.encode("utf-8")
        except OSError:
            return False
    if action == "read_file":
        if not os.path.isfile(path):
            return False
        try:
            with open(path, "rb") as handle:
                handle.read().decode("utf-8")
        except (OSError, UnicodeDecodeError):
            return False
        return True
    if not os.path.isdir(path):
        return False
    try:
        with os.scandir(path) as entries:
            next(entries, None)
    except OSError:
        return False
    return True
