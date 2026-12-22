#!/usr/bin/env python3
"""Fail-closed Rattle toolchain discovery; does not download or execute binaries."""
import json
import os
import platform
import shutil
from pathlib import Path

def report():
    executable = os.environ.get("RATTLE_BIN") or shutil.which("rattle")
    if executable and not Path(executable).is_file():
        executable = None
    system = platform.system()
    machine = platform.machine()
    return {
        "platform": system,
        "architecture": machine,
        "official_target_supported": system == "Linux" and machine in ("x86_64", "AMD64"),
        "rattle_binary": executable,
        "ready_for_official_compiler_test": bool(executable) and system == "Linux" and machine in ("x86_64", "AMD64"),
        "formal_proofs_verified": False,
        "note": "Tool discovery only. No compiler execution or proof is implied."
    }

if __name__ == "__main__":
    print(json.dumps(report(), indent=2))
