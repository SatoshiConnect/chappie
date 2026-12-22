"""CHAPPIE local macOS control: allowlisted, approval-gated, no shell.

Mission 1 actions: open_app, open_url.
Mission 2 actions: read_file, list_directory, write_file, run_command.
Mission 2 actions have strict fields and validation only. Their execution
is not implemented yet and fails closed with EXECUTION_NOT_IMPLEMENTED.
"""
import json
import os
import platform
import subprocess
import sys
from pathlib import Path
from urllib.parse import urlsplit

ALLOWED_APPS = {"Safari", "TextEdit", "Finder"}
ALLOWED_URL_SCHEMES = {"https"}
MAX_URL_LENGTH = 2048

# Exact proposal fields for each action. task_id is optional here and is
# required by the agent and the gateway.
ACTION_FIELDS = {
    "open_app": frozenset({"task_id", "action", "app"}),
    "open_url": frozenset({"task_id", "action", "url"}),
    "read_file": frozenset({"task_id", "action", "path"}),
    "list_directory": frozenset({"task_id", "action", "path"}),
    "write_file": frozenset({"task_id", "action", "path", "content"}),
    "run_command": frozenset({"task_id", "action", "argv"}),
}
REQUIRED_FIELDS = {
    action: fields - {"task_id"} for action, fields in ACTION_FIELDS.items()
}
ALLOWED_FIELDS = frozenset().union(*ACTION_FIELDS.values())
EXECUTABLE_ACTIONS = frozenset({"open_app", "open_url"})

# File actions are limited to these roots. Paths are resolved (symlinks
# followed) before the root check, so symlink escapes are rejected.
ALLOWED_FILE_ROOTS = tuple(
    Path.home() / name for name in ("Documents", "Desktop", "Downloads")
)
MAX_PATH_LENGTH = 1024
MAX_CONTENT_BYTES = 1024
MAX_ARGV_LENGTH = 8
MAX_ARG_LENGTH = 512

# Terminal actions run one listed program with an argv list. No shell.
ALLOWED_COMMANDS = {
    "pwd": {"flags": frozenset(), "paths": (0, 0)},
    "date": {"flags": frozenset(), "paths": (0, 0)},
    "whoami": {"flags": frozenset(), "paths": (0, 0)},
    "ls": {"flags": frozenset({"-l", "-a", "-la", "-al"}), "paths": (1, 1)},
    "cat": {"flags": frozenset(), "paths": (1, 1)},
    "wc": {"flags": frozenset({"-l", "-w", "-c"}), "paths": (1, 1)},
}
SHELL_METACHARS = frozenset(";|&$`<>(){}[]*?~\\'\"")


def _has_control(value):
    return any(ord(ch) < 32 or ord(ch) == 127 for ch in value)


def _allowed_roots(roots):
    if roots is None:
        roots = ALLOWED_FILE_ROOTS
    resolved = []
    for root in roots:
        try:
            resolved.append(Path(root).expanduser().resolve(strict=False))
        except (OSError, RuntimeError, ValueError):
            continue
    return resolved


def _classify_path(value, roots):
    if not isinstance(value, str) or not value or len(value) > MAX_PATH_LENGTH:
        return "INVALID_PATH"
    if _has_control(value) or not value.startswith("/"):
        return "INVALID_PATH"
    parts = value.split("/")
    if ".." in parts or "." in parts:
        return "PATH_NOT_ALLOWED"
    try:
        candidate = Path(value).resolve(strict=False)
    except (OSError, RuntimeError, ValueError):
        return "INVALID_PATH"
    for root in _allowed_roots(roots):
        if candidate == root or root in candidate.parents:
            return "APPROVAL_REQUIRED"
    return "PATH_NOT_ALLOWED"


def _classify_content(value):
    if not isinstance(value, str):
        return "INVALID_CONTENT"
    if len(value.encode("utf-8")) > MAX_CONTENT_BYTES:
        return "INVALID_CONTENT"
    if any((ord(ch) < 32 and ch not in "\n\t") or ord(ch) == 127 for ch in value):
        return "INVALID_CONTENT"
    return "APPROVAL_REQUIRED"


def _classify_argv(argv, roots):
    if isinstance(argv, str):
        return "SHELL_NOT_ALLOWED"
    if not isinstance(argv, list) or not argv or len(argv) > MAX_ARGV_LENGTH:
        return "INVALID_ARGV"
    for arg in argv:
        if not isinstance(arg, str) or not arg or len(arg) > MAX_ARG_LENGTH:
            return "INVALID_ARGV"
        if _has_control(arg) or any(ch in SHELL_METACHARS for ch in arg):
            return "SHELL_NOT_ALLOWED"
    name = argv[0]
    spec = ALLOWED_COMMANDS.get(name)
    if spec is None:
        return "COMMAND_NOT_ALLOWED"
    paths = []
    for arg in argv[1:]:
        if arg.startswith("-"):
            if arg not in spec["flags"]:
                return "ARG_NOT_ALLOWED"
        else:
            paths.append(arg)
    low, high = spec["paths"]
    if not low <= len(paths) <= high:
        return "INVALID_ARGV"
    for path in paths:
        reason = _classify_path(path, roots)
        if reason != "APPROVAL_REQUIRED":
            return reason
    return "APPROVAL_REQUIRED"


def classify(request, *, roots=None):
    if not isinstance(request, dict):
        return "INVALID_REQUEST"
    action = request.get("action")
    if action not in ACTION_FIELDS:
        return "ACTION_NOT_ALLOWED"
    fields = ACTION_FIELDS[action]
    keys = set(request)
    if keys - fields:
        return "INVALID_FIELDS"
    if not REQUIRED_FIELDS[action] <= keys:
        return "INVALID_FIELDS"
    if action == "open_app":
        return "APPROVAL_REQUIRED" if request.get("app") in ALLOWED_APPS else "APP_NOT_ALLOWED"
    if action == "open_url":
        url = request.get("url")
        if not isinstance(url, str) or not url or len(url) > MAX_URL_LENGTH:
            return "INVALID_URL"
        if _has_control(url) or any(ch.isspace() for ch in url):
            return "INVALID_URL"
        try:
            parsed = urlsplit(url)
        except ValueError:
            return "INVALID_URL"
        if parsed.scheme not in ALLOWED_URL_SCHEMES or not parsed.hostname or parsed.username or parsed.password:
            return "INVALID_URL"
        return "APPROVAL_REQUIRED"
    if action in ("read_file", "list_directory"):
        return _classify_path(request.get("path"), roots)
    if action == "write_file":
        reason = _classify_path(request.get("path"), roots)
        if reason != "APPROVAL_REQUIRED":
            return reason
        return _classify_content(request.get("content"))
    if action == "run_command":
        return _classify_argv(request.get("argv"), roots)
    return "ACTION_NOT_ALLOWED"


def execute(request, *, approved=False, runner=None, system=None):
    reason = classify(request)
    if reason != "APPROVAL_REQUIRED":
        return {"executed": False, "reason_code": reason}
    if not approved:
        return {"executed": False, "reason_code": "APPROVAL_REQUIRED"}
    if request.get("action") not in EXECUTABLE_ACTIONS:
        return {"executed": False, "reason_code": "EXECUTION_NOT_IMPLEMENTED"}
    if (system or platform.system()) != "Darwin":
        return {"executed": False, "reason_code": "MACOS_REQUIRED"}
    action = request["action"]
    args = ["open", "-a", request["app"]] if action == "open_app" else ["open", request["url"]]
    if runner is None:
        runner = subprocess.run
    try:
        result = runner(args, check=False, capture_output=True, text=True, timeout=15)
        return {"executed": result.returncode == 0,
                "reason_code": "EXECUTED" if result.returncode == 0 else "EXECUTION_FAILED"}
    except (OSError, subprocess.TimeoutExpired):
        return {"executed": False, "reason_code": "EXECUTION_FAILED"}


def main():
    # CLI is deliberately dry-run only. A future local approval UI must invoke execute.
    for line in sys.stdin:
        try:
            req = json.loads(line)
            print(json.dumps({"executed": False, "reason_code": classify(req)}), flush=True)
        except ValueError:
            print(json.dumps({"executed": False, "reason_code": "INVALID_JSON"}), flush=True)


if __name__ == "__main__":
    main()
