"""Deterministic parser for simple Mission 1 natural-language commands.

Only maps to allowlisted local actions. It uses no model, no shell and no
arbitrary text execution. Unsupported extra words make the command invalid.
"""
import re

from local_control import ALLOWED_APPS

_APPS_BY_LOWER = {app.lower(): app for app in ALLOWED_APPS}

_EN_PATTERN = re.compile(
    r"(?:please\s+)?(?:open|launch|start|show)\s+"
    r"(?:(?:the|app)\s+)*([a-z]+)(?:\s+app)?(?:\s+please)?",
    re.IGNORECASE,
)
_TH_PATTERN = re.compile(
    r"(?:ช่วย)?\s*เปิด\s*(?:แอป|แอพ|โปรแกรม)?\s*([A-Za-z]+)\s*"
    r"(?:หน่อย|ครับ|ค่ะ|นะ)*"
)


def parse_command(text):
    """Return an allowlisted action for a simple command, or a reason code."""
    if not isinstance(text, str):
        return {"ok": False, "reason_code": "INVALID_COMMAND"}
    cleaned = " ".join(text.strip().split())
    if not cleaned or len(cleaned) > 200:
        return {"ok": False, "reason_code": "INVALID_COMMAND"}
    cleaned = cleaned.rstrip(".!")
    match = _EN_PATTERN.fullmatch(cleaned) or _TH_PATTERN.fullmatch(cleaned)
    if match is None:
        return {"ok": False, "reason_code": "COMMAND_NOT_UNDERSTOOD"}
    app = _APPS_BY_LOWER.get(match.group(1).lower())
    if app is None:
        return {"ok": False, "reason_code": "APP_NOT_ALLOWED"}
    return {"ok": True, "action": "open_app", "app": app}
