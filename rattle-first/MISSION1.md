# Mission 1 — first working agent path

Goal: take one natural-language command, open Safari on a real MacBook, verify
the launch, and save the experience.

## Run on a MacBook

```sh
cd rattle-first
python3 host/mission1.py "open Safari"
```

Thai commands also work:

```sh
python3 host/mission1.py "เปิด Safari"
```

What happens:
1. `command_parser.py` accepts only a simple open command for an allowlisted app (`Safari`, `TextEdit`, `Finder`). Extra words, shell text and other apps are rejected.
2. `mission1.py` takes the single-instance lock on `<db>.lock` for the whole task.
3. The native Allow Once / Deny dialog asks the user. The dialog shows the action, target, task ID and request code. The request expires in 60 seconds.
4. The broker records approval before any launch. Denied, expired or changed requests never execute.
5. `open -a Safari` runs only after recorded approval.
6. A read-only `pgrep -x Safari` probe checks before and after launch. The task is `COMPLETED` only if Safari was not running before and is running after.
7. The result is saved in the `experiences` table in the same SQLite file. The lesson comes from the real result, including failures.
8. Recovery on the next start still fails stale tasks and cancels pending proposals. Experience is a record, not a permission.

Exit code is 0 only for `COMPLETED`. Other results return 1. Output is one JSON line.

## What is verified here

Tests cover command parsing (English and Thai), rejection of unsafe or unknown commands, the locked broker flow, denial, failed verification, experience storage and duplicate rejection. On this Linux host the default path returns `FAILED` with `MACOS_REQUIRED` and saves that lesson.

## Limits

- A real Safari launch on a MacBook has not been run in this workspace.
- The probe proves Safari is running. It does not prove a window opened or what the user saw.
- This path does not use an LLM yet. It uses a fixed parser for simple open commands.
- The approval dialog is an AppleScript prototype, not a signed OS security boundary.
- A second agent process on the same database is rejected. The lock is cooperative.
