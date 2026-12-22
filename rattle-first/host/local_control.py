"""CHAPPIE local macOS control: allowlisted, approval-gated, no shell."""
import json
import os
import platform
import subprocess
import sys
from pathlib import Path

ALLOWED_APPS = {"Safari", "TextEdit", "Finder"}
ALLOWED_URL_SCHEMES = {"https"}
MAX_URL_LENGTH = 2048

def classify(request):
    if not isinstance(request, dict):
        return "INVALID_REQUEST"
    action = request.get("action")
    if action == "open_app":
        return "APPROVAL_REQUIRED" if request.get("app") in ALLOWED_APPS else "APP_NOT_ALLOWED"
    if action == "open_url":
        from urllib.parse import urlsplit
        url = request.get("url")
        if not isinstance(url, str) or len(url) > MAX_URL_LENGTH:
            return "INVALID_URL"
        try:
            parsed = urlsplit(url)
            if parsed.scheme not in ALLOWED_URL_SCHEMES or not parsed.hostname or parsed.username or parsed.password:
                return "INVALID_URL"
        except ValueError:
            return "INVALID_URL"
        return "APPROVAL_REQUIRED"
    return "ACTION_NOT_ALLOWED"

def execute(request, *, approved=False, runner=None, system=None):
    reason = classify(request)
    if reason != "APPROVAL_REQUIRED":
        return {"executed": False, "reason_code": reason}
    if not approved:
        return {"executed": False, "reason_code": "APPROVAL_REQUIRED"}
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
