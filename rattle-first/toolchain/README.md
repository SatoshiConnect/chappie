# Official Rattle compiler integration gate

Upstream: https://github.com/anthropics/rattle

The official compiler currently targets **x86-64 Linux only**. It is a research preview, not security audited, and the upstream README states it is not maintained. Do not use for production or to verify untrusted code.

## Mac M3 workflow

Do not attempt native official compilation on macOS ARM64. Use a separate Linux x86-64 host/runner with sufficient RAM/disk, or an isolated x86-64 virtual machine if resources permit. Upstream documentation reports approximately 32 GiB RAM for bootstrap and test operations; an M3 16GB machine is not a practical primary bootstrap host.

## Build prerequisites and procedure

1. Inspect and pin the exact upstream commit. Record its SHA and source provenance.
2. Read the official upstream `rattle/README.md` and `rattle/docs/GUIDE.md`.
3. On x86-64 Linux, install upstream documented rustup, GNU tools, Bash and dependencies.
4. Run upstream `rattle/bootstrap.sh` in its source checkout. Expect multi-hour builds.
5. Set `RATTLE_BIN=/absolute/path/to/official/rattle/build/rattle`.
6. Run `bash toolchain/run-smoke.sh` for target and binary checks.
7. Port `rattle/src/main.rt` into a Bazel target matching the pinned compiler's documented syntax; compile and run it. Record command, exit code, stdout, stderr, SHA and version.
8. Add real proof contracts in AnTT and run upstream proof checker. Capture proof artifacts.
9. Only after that implement IPC adapter and differential tests against Python reference.

**Important:** `run-smoke.sh` checks prerequisites only; it does not compile Rattle source. The experimental `.rt` file has not yet been compiled or proved. CI tests below are Python-only until an appropriately resourced x86-64 runner is provisioned.
