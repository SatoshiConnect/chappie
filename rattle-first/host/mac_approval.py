"""Interactive, on-device macOS approval demo. Not an authenticated agent API.

Reads one JSON request from stdin; a native modal dialog asks the logged-in
user for permission. Never exposes a listening socket or a remote endpoint.
"""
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

def approval_prompt(request, *, dialog_runner=None, system=None):
    if classify(request) != "APPROVAL_REQUIRED":
        return {"executed": False, "reason_code": classify(request)}
    if (system or platform.system()) != "Darwin":
        return {"executed": False, "reason_code": "MACOS_REQUIRED"}
    target = request.get("app") if request["action"] == "open_app" else request.get("url")
    message = "Allow CHAPPIE to " + request["action"] + "?\n" + target
    if dialog_runner is None:
        dialog_runner = subprocess.run
    try:
        response = dialog_runner(["osascript", "-", message], input=SCRIPT,
                                 text=True, capture_output=True, check=False, timeout=40)
    except (OSError, subprocess.TimeoutExpired):
        return {"executed": False, "reason_code": "APPROVAL_UNAVAILABLE"}
    if response.returncode != 0 or response.stdout.strip() != "APPROVED":
        return {"executed": False, "reason_code": "USER_DENIED"}
    return execute(request, approved=True)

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
