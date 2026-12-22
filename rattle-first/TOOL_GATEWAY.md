# CHAPPIE Tool Gateway v0.6 — proposal-only interface

This adapter prepares a narrow future integration point for nanobot,
LibreChat, or other planners. **No model or external agent is connected.**
It validates requests but never executes them.

```sh
cd rattle-first
printf '%s\n' '{"task_id":"proposal-001","action":"open_app","app":"Safari"}' | python3 host/tool_gateway.py
```

A successful result means **REQUIRES_LOCAL_USER_APPROVAL**, not execution.
Only an interactive logged-in user can approve through the separate
`host/local_agent.py` flow. Never automatically pipe planner output
into an executor without independent authenticated user consent.

Allowed: open Safari/Finder/TextEdit; open HTTPS URLs.
Denied: arbitrary shell, file writes/deletes, privileged actions, wallet,
network listeners, remote access, auto-approval, and unknown fields.

Future integration must include a trusted local identity boundary,
task binding, per-action approval, cancellation, and auditable results.
