"""Independent, read-only verification of local app launches.

The launch command exit code is NOT trusted as evidence. On macOS this
module queries the OS process table with pgrep. It never launches, approves
or authorizes anything.

Probe results:
- True: the process is running now.
- False: the process is not running now.
- None: verification is unavailable (non-macOS, unsupported action or error).

A task is only verified complete when the probe was False before the launch
and True after it. If the app was already running, the result is
inconclusive; the task must not be marked complete.
"""
import platform
import subprocess

APP_PROCESS_NAMES = {"Safari": "Safari", "TextEdit": "TextEdit", "Finder": "Finder"}
MAX_VERIFY_SECONDS = 5


def is_running(request, *, runner=None, system=None):
    if not isinstance(request, dict):
        return None
    if request.get("action") != "open_app":
        return None
    process_name = APP_PROCESS_NAMES.get(request.get("app"))
    if process_name is None:
        return None
    if (system or platform.system()) != "Darwin":
        return None
    if runner is None:
        runner = subprocess.run
    try:
        result = runner(["pgrep", "-x", process_name], check=False,
                        capture_output=True, text=True, timeout=MAX_VERIFY_SECONDS)
    except (OSError, subprocess.TimeoutExpired):
        return None
    if result.returncode == 0 and result.stdout.strip():
        return True
    if result.returncode == 1:
        return False
    return None
