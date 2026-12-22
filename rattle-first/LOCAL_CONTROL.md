# CHAPPIE Local Control v0.2 (experimental)

This increment adds a narrow, permission-gated macOS adapter. It is **not**
a remote desktop agent, a computer-use implementation, or a deployed Mac app.

Supported actions: open Safari, TextEdit or Finder; open HTTPS URLs.
All actions require an explicit approval argument. No arbitrary shell,
AppleScript, keystrokes, screen capture, filesystem mutation, network services,
wallet operations or remote access are exposed.

The JSON-lines CLI is **dry-run only**: it never invokes the local desktop.
A trusted on-device approval UI must be built before connecting to nanobot,
LibreChat, OpenSkydive or any LLM. The current `approved` Rust parameter is
only a test seam, not an authentication mechanism; do not expose it via API.

Run tests:
```sh
cd rattle-first/rust
cargo test
```

Example dry run:
```sh
cd rattle-first
printf '%s\n' '{"action":"open_app","app":"Safari"}' | cargo run --quiet --manifest-path rust/Cargo.toml --bin local_control
```

Expected: `{"executed":false,"reason_code":"APPROVAL_REQUIRED"}`.

Next: native macOS approval dialog bound to an authenticated local session,
capability-scoped token, structured audit log, cancellation and end-to-end tests.
