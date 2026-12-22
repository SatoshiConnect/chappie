"""Interactive, on-device macOS approval demo. Not an authenticated agent API.

Reads one JSON request from stdin; a native modal dialog asks the logged-in
user for permission. Never exposes a listening socket or a remote endpoint.

The dialog shows the exact action, target, task ID (when present) and a short
SHA-256 fingerprint of the request. If the request changes between display
and approval, or the action is not allowlisted, the request is rejected and
nothing executes. The dialog denies on timeout (30 seconds).

`request_consent` only obtains the user decision. `approval_prompt` keeps the
old one-step behaviour (consent then execute) for callers that still use it.
The broker-backed agent calls `request_consent`, records the decision in the
broker ledger, and executes only if the broker records approval.
"""
import hashlib
import json
import platform
import subprocess
import sys
from local_control import classify, execute

SCRIPT = '''
on run argv
    set promptText to item 1 of argv
    try
        set response to display dialog promptText buttons {"Deny", "Allow Once"} default button "Deny" with title "CHAPPIE Local Control" with icon caution giving up after 30
        if gave up of response then
            return "DENIED"
        end if
        if button returned of response is "Allow Once" then
            return "APPROVED"
        end if
    on error
        return "DENIED"
    end try
    return "DENIED"
end run
'''


TARGET_FIELDS = {
    "open_app": "app",
    "open_url": "url",
    "read_file": "path",
    "list_directory": "path",
    "write_file": "path",
    "run_command": "argv",
}


def request_fingerprint(request):
    keys = ("action", "app", "url", "path", "content", "argv")
    core = {key: request[key] for key in keys if key in request}
    encoded = json.dumps(core, sort_keys=True, separators=(",", ":"), ensure_ascii=False, allow_nan=False)
    return hashlib.sha256(encoded.encode("utf-8")).hexdigest()[:12]


def _safe_text(value, limit=200):
    if not isinstance(value, str):
        return "<invalid>"
    cleaned = "".join(ch if ch.isprintable() else "?" for ch in value)
    return cleaned[:limit]


def _target_text(request):
    action = request.get("action")
    key = TARGET_FIELDS.get(action)
    if key is None:
        return None
    value = request.get(key)
    if action == "run_command" and isinstance(value, list):
        if all(isinstance(part, str) for part in value):
            return " ".join(value)
        return None
    return value if isinstance(value, str) else None


def approval_message(request, fingerprint):
    target = _target_text(request)
    lines = [
        "CHAPPIE requests permission",
        "Action: " + _safe_text(request.get("action")),
        "Target: " + _safe_text(target),
    ]
    if request.get("action") == "write_file" and isinstance(request.get("content"), str):
        lines.append("Content bytes: " + str(len(request["content"].encode("utf-8"))))
    task_id = request.get("task_id")
    if task_id is not None:
        lines.append("Task: " + _safe_text(task_id, 128))
    lines.append("Request code: " + fingerprint)
    lines.append("This request is single-use and expires in 30 seconds.")
    return "\n".join(lines)


def request_consent(request, *, dialog_runner=None, system=None):
    """Ask the logged-in user. Never executes an action."""
    if not isinstance(request, dict):
        return {"approved": False, "reason_code": "INVALID_REQUEST"}
    classification = classify(request)
    if classification != "APPROVAL_REQUIRED":
        return {"approved": False, "reason_code": classification}
    if (system or platform.system()) != "Darwin":
        return {"approved": False, "reason_code": "MACOS_REQUIRED"}
    try:
        fingerprint = request_fingerprint(request)
    except (TypeError, ValueError):
        return {"approved": False, "reason_code": "INVALID_REQUEST"}
    message = approval_message(request, fingerprint)
    if dialog_runner is None:
        dialog_runner = subprocess.run
    try:
        response = dialog_runner(["osascript", "-", message], input=SCRIPT,
                                 text=True, capture_output=True, check=False, timeout=40)
    except (OSError, subprocess.TimeoutExpired):
        return {"approved": False, "reason_code": "APPROVAL_UNAVAILABLE"}
    if response.returncode != 0 or response.stdout.strip() != "APPROVED":
        return {"approved": False, "reason_code": "USER_DENIED"}
    # Bind the approval to the request the user actually saw.
    try:
        after = request_fingerprint(request)
        still_allowed = classify(request) == "APPROVAL_REQUIRED"
    except (TypeError, ValueError):
        after = None
        still_allowed = False
    if not still_allowed or after != fingerprint:
        return {"approved": False, "reason_code": "REQUEST_CHANGED"}
    return {"approved": True, "reason_code": "USER_APPROVED"}


def approval_prompt(request, *, dialog_runner=None, system=None):
    consent = request_consent(request, dialog_runner=dialog_runner, system=system)
    if consent.get("approved") is not True:
        return {"executed": False, "reason_code": consent["reason_code"]}
    return execute(request, approved=True, system=system)


def main():
    if platform.system() != "Darwin":
        print(json.dumps({"executed": False, "reason_code": "MACOS_REQUIRED"}))
        return 2
    try:
        request = json.loads(sys.stdin.readline())
    except (ValueError, TypeError):
        print(json.dumps({"executed": False, "reason_code": "INVALID_JSON"}))
        return 2
    result = approval_prompt(request)
    print(json.dumps(result))
    return 0 if result.get("executed") else 1


if __name__ == "__main__":
    sys.exit(main())
