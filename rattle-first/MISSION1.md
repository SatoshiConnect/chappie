# Mission 1 — first working agent path

Goal: take one natural-language command, open Safari on a real MacBook, verify
the launch, and save the experience.

## Run on a MacBook

```sh
cd rattle-first/rust
cargo build --release
./target/release/mission1 "open Safari"
```

Thai commands also work:

```sh
./target/release/mission1 "เปิด Safari"
```

What happens:
1. `command_parser.rs` accepts only a simple open command for an allowlisted app (`Safari`, `TextEdit`, `Finder`). Extra words, shell text and other apps are rejected.
2. `mission1.rs` takes the single-instance lock on `<db>.lock` for the whole task.
3. The native Allow Once / Deny dialog asks the user. The dialog shows the action, target, task ID and request code. The request expires in 60 seconds.
4. The broker records approval before any launch. Denied, expired or changed requests never execute.
5. `open -a Safari` runs only after recorded approval.
6. A read-only `pgrep -x Safari` probe checks before and after launch. The task is `COMPLETED` only if Safari was not running before and is running after.
7. The result is saved in the `experiences` table in the same SQLite file. The lesson comes from the real result, including failures.
8. Recovery on the next start still fails stale tasks and cancels pending proposals. Experience is a record, not a permission.

Exit code is 0 only for `COMPLETED`. Other results return 1. Output is one JSON line.

## Short MacBook test steps

1. Open Terminal on the MacBook, run `cd rattle-first/rust`, then `cargo build --release` and `cargo --version`.
2. Quit Safari, so the before-probe sees it is not running.
3. Run `./target/release/mission1 "open Safari"`. Click **Allow Once** in the dialog within 60 seconds.
4. Pass only if exit code is 0, JSON shows `"state": "COMPLETED"` and `"reason_code": "VERIFIED_APP_RUNNING"`, and Safari is running.
5. Repeat with `./target/release/mission1 "เปิด Safari"`.
6. Quit Safari, run again and click **Deny**. Pass if exit code is 1, JSON shows `"state": "FAILED"` and `"reason_code": "USER_DENIED"`, and Safari does not open.
7. Check the saved records: `sqlite3 ~/.chappie/local.sqlite "select task_id, command, state, reason_code, lesson from experiences order by seq desc limit 3;"`.

## What is verified here

Rust tests cover command parsing (English and Thai), rejection of unsafe or unknown commands, the locked broker flow, denial, failed verification, experience storage and duplicate rejection. The Python reference tests are still kept for parity. On this Linux host the default path returns `FAILED` with `MACOS_REQUIRED` and saves that lesson.

## Limits

- A real Safari launch on a MacBook has not been run in this workspace.
- The probe proves Safari is running. It does not prove a window opened or what the user saw.
- This path does not use an LLM yet. It uses a fixed parser for simple open commands.
- The approval dialog is an AppleScript prototype, not a signed OS security boundary.
- A second agent process on the same database is rejected. The lock is cooperative.
- The Python reference uses `python3 host/mission1.py`; both hosts share the same on-disk table formats.
