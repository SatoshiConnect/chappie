#!/usr/bin/env python3
"""Fail-closed Rattle toolchain discovery; does not download or execute binaries."""
import json
import os
import platform
import shutil
from pathlib import Path

PIN_PATH = Path(__file__).resolve().with_name("upstream.json")


def _load_pin():
    try:
        pin = json.loads(PIN_PATH.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return None
    if not isinstance(pin, dict):
        return None
    required = ("repository", "pinned_commit", "license", "requirements")
    if any(key not in pin for key in required):
        return None
    return pin


def _memory_gib():
    try:
        pages = os.sysconf("SC_PHYS_PAGES")
        page_size = os.sysconf("SC_PAGE_SIZE")
        return round(pages * page_size / (1024 ** 3), 1)
    except (ValueError, OSError, AttributeError):
        return None


def _disk_free_gib(path="."):
    try:
        return round(shutil.disk_usage(path).free / (1024 ** 3), 1)
    except OSError:
        return None


def report():
    executable = os.environ.get("RATTLE_BIN") or shutil.which("rattle")
    if executable and not Path(executable).is_file():
        executable = None
    pin = _load_pin()
    requirements = pin["requirements"] if pin else {}
    memory = _memory_gib()
    disk = _disk_free_gib()
    system = platform.system()
    machine = platform.machine()
    target_supported = system == "Linux" and machine in ("x86_64", "AMD64")
    work_memory = requirements.get("work_memory_gib", 16)
    bootstrap_memory = requirements.get("bootstrap_memory_gib", 32)
    work_disk = requirements.get("disk_gib", 10)
    return {
        "platform": system,
        "architecture": machine,
        "upstream_repository": pin["repository"] if pin else None,
        "upstream_commit": pin["pinned_commit"] if pin else None,
        "upstream_license": pin["license"] if pin else None,
        "upstream_pin_loaded": pin is not None,
        "official_target_supported": target_supported,
        "host_memory_gib": memory,
        "host_disk_free_gib": disk,
        "work_memory_supported": memory is not None and memory >= work_memory,
        "bootstrap_memory_supported": memory is not None and memory >= bootstrap_memory,
        "bootstrap_disk_supported": disk is not None and disk >= work_disk,
        "rattle_binary": executable,
        "ready_for_official_compiler_test": (
            bool(executable) and target_supported and pin is not None
            and memory is not None and memory >= work_memory
        ),
        "ready_for_bootstrap": (
            target_supported and pin is not None
            and memory is not None and memory >= bootstrap_memory
            and disk is not None and disk >= work_disk
        ),
        "formal_proofs_verified": False,
        "note": "Tool discovery only. No compiler execution or proof is implied.",
    }


if __name__ == "__main__":
    print(json.dumps(report(), indent=2))
