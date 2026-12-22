# Mission 1 — first working agent path

Goal: take one natural-language command, open an allowlisted app on a real
desktop, verify the launch, and save the experience. The runtime is the Rust
host and it supports macOS, Linux and Windows.

## Run

macOS:

```sh
cd rust
cargo run --release --bin mission1 -- "open Safari"
cargo run --release --bin mission1 -- "เปิด Safari"
```

Linux:

```sh
cd rust
cargo run --release --bin mission1 -- "open Firefox"
```

Windows:

```sh
cd rust
cargo run --release --bin mission1 -- "open Notepad"
```

Use `--db <path>` to choose another SQLite file (default `~/.chappie/local.sqlite`).

What happens:
1. `command_parser.rs` accepts only a simple open command for an allowlisted app. Extra words, shell text and other apps are rejected.
2. `mission1.rs` takes the single-instance lock on `<db>.lock` for the whole task. Unix uses `flock`; Windows uses an exclusive-share open.
3. The native Allow Once / Deny dialog asks the user. The dialog shows the action, target, task ID and request code. The request expires in 60 seconds.
   - macOS: `osascript` dialog
   - Linux: `zenity --question` (cancel by default, 30 second timeout)
   - Windows: PowerShell `MessageBox` OKCancel (cancel by default)
4. The broker records approval before any launch. Denied, expired or changed requests never execute.
5. The launch runs only after recorded approval, with no shell:
   - macOS: `open -a <app>` or `open <https url>`
   - Linux: the app program (for example `firefox`) or `xdg-open <https url>`
   - Windows: the app program (for example `notepad.exe`) or `rundll32 url.dll,FileProtocolHandler <https url>`
6. A read-only probe checks before and after launch: `pgrep -x` on macOS and Linux, `tasklist` on Windows. The task is `COMPLETED` only if the app was not running before and is running after.
7. The result is saved in the `experiences` table in the same SQLite file. The lesson comes from the real result, including failures.
8. Recovery on the next start still fails stale tasks and cancels pending proposals. Experience is a record, not a permission.

Exit code is 0 only for `COMPLETED`. Other results return 1. Output is one JSON line.

## What is verified here

Rust tests cover command parsing (English and Thai), rejection of unsafe or unknown commands, the locked broker flow, denial, failed verification, experience storage, duplicate rejection, approval dialog arguments for all three platforms, launch commands for all three platforms, verification probes, single-instance lock and cross-platform diagnostics.

The Rust test suite has been run on a Linux VM only. The macOS and Windows
dialog and launch paths are covered with injected test runners and are not yet
run on real macOS or Windows desktops.

## Limits

- Real Safari launch on a MacBook and real dialogs on macOS/Windows have not been run in this workspace.
- The probe proves the process is running. It does not prove a window opened or what the user saw.
- Linux requires `zenity` for the dialog and `pgrep` for verification.
- Windows requires PowerShell (`powershell.exe`) for the dialog and `tasklist` for verification.
- This path does not use an LLM yet. It uses a fixed parser for simple open commands.
- The approval dialog is a local helper (AppleScript / zenity / PowerShell), not a signed OS security boundary.
- A second agent process on the same database is rejected. The lock is cooperative.
