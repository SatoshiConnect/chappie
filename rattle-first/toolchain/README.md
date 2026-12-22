# Official Rattle compiler integration gate

Upstream: https://github.com/anthropics/rattle
Pinned commit: `3237c1496bb7566637d2bacf51c67d8c984d4e56` (Apache-2.0, verified 2026-12-22).
Full verified record: `UPSTREAM.md`. Machine-readable pin: `upstream.json`.

The official compiler targets **x86-64 Linux with AVX2 only**. It is a research preview, not security audited, and not maintained. Do not use it for production or to verify untrusted code.

## Mac M3 workflow

Do not attempt native official compilation on macOS ARM64. Building from source needs 32 GiB memory, 4 to 6 hours, and about 10 GB disk. An M3 with 16 GB is not a bootstrap host. Use a separate x86-64 Linux host with enough memory, or stay on the Rust host.

## Build prerequisites and procedure

1. Use the pinned upstream commit in `upstream.json` and verify its SHA.
2. Read upstream `rattle/README.md`, `rattle/docs/GUIDE.md`, and `rattle/docs/THREAT_MODEL.md` at that commit.
3. On x86-64 Linux, install the documented tools: `gcc`, `rustup`, Bazelisk as `bazel`, Bash 4.4+, GNU coreutils 8.31+.
4. Run upstream `rattle/bootstrap.sh` in its source checkout. Expect multi-hour builds and 32 GiB memory.
5. Set `RATTLE_BIN=/absolute/path/to/official/rattle/build/rattle`.
6. Run `bash toolchain/run-smoke.sh` for target, memory, pin, and binary checks.
7. Port `rattle/src/main.rt` into a Bazel target matching the pinned compiler's documented syntax; compile and run it. Record command, exit code, stdout, stderr, SHA and version.
8. Add real proof contracts in AnTT and run the upstream proof checker. Capture proof artifacts.
9. Only after that implement IPC adapter and differential tests against the Rust host.

**Important:** `run-smoke.sh` checks prerequisites only; it does not compile Rattle source. The experimental `.rt` file has not been compiled or proved. `toolchain_check` (Rust, `rust/src/bin/toolchain_check.rs`) performs the read-only discovery; CI runs it on Linux until an appropriately resourced x86-64 runner is provisioned.

## Repeatable gate script

On a suitable x86-64 Linux host, run:

```sh
cd rattle-first
bash toolchain/run-rattle-gate.sh --check-only   # host checks only
bash toolchain/run-rattle-gate.sh                # full gate
```

The script checks platform, AVX2, memory (32 GiB), disk (10 GB), Bash and tools. It reads the pin from `upstream.json`, clones or reuses the checkout, verifies the pinned commit is clean, runs `rustup target add` and `./bootstrap.sh`, then runs `bazel build //:chappie_policy` on `rattle/src/main.rt` in a temporary workspace. Full stdout, stderr, exit codes, versions, a `main.rt` snapshot and `summary.md` are saved to `rattle/results/<UTC run id>/`, with the newest run path in `rattle/results/LATEST`.

Environment options: `RATTLE_BIN` (use an existing verified compiler; pinned source is still checked out for Bazel rules), `RATTLE_UPSTREAM_DIR`, `RATTLE_RESULTS_DIR`, `GATE_KEEP_WORKSPACE=1`. The script does not commit or push. Review the results folder, then commit it.
