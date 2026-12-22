"""Read-only CHAPPIE macOS environment diagnostics. No install or permission prompts."""
import json
import os
import platform
import shutil
import sqlite3
import sys
from pathlib import Path

def diagnose(system=None, version=None, home=None, which=None):
    system = system if system is not None else platform.system()
    version = version if version is not None else platform.mac_ver()[0]
    home = Path(home) if home is not None else Path.home()
    which = which or shutil.which
    checks = {
        "macos": system == "Darwin",
        "python_supported": sys.version_info >= (3, 9),
        "osascript_available": bool(which("osascript")),
        "open_available": bool(which("open")),
        "home_exists": home.is_dir(),
        "sqlite_available": sqlite3.sqlite_version_info >= (3, 8, 0),
    }
    return {
        "component": "chappie-local-control",
        "platform": system,
        "macos_version": version,
        "python_version": platform.python_version(),
        "checks": checks,
        "ready_for_interactive_demo": all(checks.values()),
        "limitations": ["Does not test GUI permissions", "Does not test application launch",
                        "Does not install dependencies", "No agent/LLM integration"],
    }

def main():
    print(json.dumps(diagnose(), indent=2))
    return 0

if __name__ == "__main__":
    sys.exit(main())
