# Freefall desktop adapter (experimental)

Upstream: https://github.com/walidboulanouar/freefall (MIT). This is a separate optional application; CHAPPIE does not vendor Freefall or install it automatically.

## Purpose

Use CHAPPIE's Rust core for durable task state, approval and experience memory, and Freefall for optional macOS screen/keyboard/mouse interaction. **The bridge here is an initial dry-run-only CLI adapter, not a completed end-to-end agent integration.** It does not connect CHAPPIE's task journal to Freefall execution or verify desktop results.

## Mac setup (user action required)

1. Inspect upstream source/release and install Freefall independently, following its official instructions. macOS Screen Recording and Accessibility grants must be approved manually in System Settings for the Freefall app.
2. Ensure the `freefall` executable is on PATH (or set `CHAPPIE_FREEFALL_BIN` to an absolute executable path). Verify the upstream CLI version and `freefall run --help` before using.
3. From `rattle-first/rust`, run `cargo run --bin freefall_bridge -- "describe what to do"`.
4. The bridge intentionally invokes `freefall run TASK` without `--live`, which upstream documents as dry-run by default. Do not assume this is safe after upgrading upstream without checking the CLI contract.

## Limitations and acceptance gates

- No live desktop actions from CHAPPIE. Do not silently change the bridge to pass `--live`.
- No integrated CHAPPIE permission broker, task journal, audit correlation, MCP session, model routing or post-action verification.
- Validate CLI syntax against a pinned upstream release and run an actual dry-run on Apple Silicon.
- Before enabling live actions, require scoped target app, per-task human approval, independent emergency stop, execution audit, and result verification.
- Never give an unattended agent credentials, unrestricted filesystem access or spending authority.
- Freefall may send screen frames to the selected model provider; use a local model or limit capture where confidentiality requires it.
