"""Read-only recovery assessment for CHAPPIE audit records.

This module does not resume, approve, or execute any action. Pending approvals
are never restored from an audit database.
"""
from collections import defaultdict

TERMINAL = frozenset({"DENIED", "EXPIRED", "CANCELLED", "CONSUMED", "MISMATCH"})

def assess(events):
    """Return tasks needing manual reconciliation, without executing them.

    Input: iterable of dicts with task_id, seq and event.
    """
    grouped = defaultdict(list)
    for row in events:
        if not isinstance(row, dict):
            raise ValueError("invalid event")
        task = row.get("task_id")
        seq = row.get("seq")
        event = row.get("event")
        if not isinstance(task, str) or not task or type(seq) is not int or seq <= 0 or not isinstance(event, str):
            raise ValueError("invalid event")
        grouped[task].append((seq, event))
    result = []
    for task, rows in sorted(grouped.items()):
        rows.sort()
        if len({seq for seq, _ in rows}) != len(rows):
            status = "INCONSISTENT_AUDIT"
        elif rows[0][1] != "SUBMITTED":
            status = "INCONSISTENT_AUDIT"
        elif any(event not in TERMINAL | {"SUBMITTED"} for _, event in rows):
            status = "INCONSISTENT_AUDIT"
        elif len(rows) == 1:
            status = "UNRESOLVED_REQUIRES_MANUAL_REVIEW"
        elif len(rows) == 2 and rows[1][1] in TERMINAL:
            status = "TERMINAL_RECORDED"
        else:
            status = "INCONSISTENT_AUDIT"
        result.append({"task_id": task, "status": status, "last_event": rows[-1][1]})
    return result
