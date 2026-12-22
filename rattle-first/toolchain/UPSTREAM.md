# Verified Rattle upstream record

Verified on 2026-12-22 from primary sources only.

## Pin

- Repository: https://github.com/anthropics/rattle
- Default branch: `main`
- Pinned commit: `3237c1496bb7566637d2bacf51c67d8c984d4e56` (2026-12-17)
- License: Apache-2.0
- Status: research preview. The upstream README says it is not maintained, does not accept contributions, and is not security audited. It must not be used for deployment or to verify untrusted code.

The machine-readable pin is `toolchain/upstream.json`. The Rust binary `toolchain_check` (`rust/src/bin/toolchain_check.rs`) reads it.

## Supported platform and build cost

- Target: x86-64 Linux with AVX2 only. No macOS, no ARM64 target.
- Working with the compiler: 16 GiB memory and about 10 GB disk.
- Building the compiler from source (`rattle/bootstrap.sh`): 32 GiB memory, 4 to 6 hours on 12 cores, and about 10 GB disk. The full test suite needs 32 GiB memory and about 100 GB disk.
- Tools: `gcc`, `rustup`, Bazelisk installed as `bazel`, Bash 4.4 or later, GNU coreutils 8.31 or later. Network access is needed during the build.
- There is no installer, package, Docker image, or prebuilt binary.

## Target machine impact

The Apple MacBook Pro M3 (16 GB, macOS ARM64) cannot run or build the official Rattle compiler. Do not attempt native compilation there. Use an x86-64 Linux host with enough memory, or stay on the Rust host.

## What upstream proves and does not prove

- Contracts are proved about MIR, the compiler's intermediate representation.
- The verified backend theorem carries MIR contracts down to the executable for programs without foreign code.
- The front end is memory safe but trusted to be correct; the source language has no formal semantics yet.
- The final `rattle` executable is not verified, because it statically links AnTT and is built without checking proofs. Upstream provides an AnTT-only proof recheck.
- Verified programs can still abort on stack or heap exhaustion. Foreign calls and some language features are outside the theorem.
- Rattle lacks a package manager, build scripts, procedural macros, and a full standard library. It cannot start a process, and only some Linux system calls exist.

## Sources

- https://github.com/anthropics/rattle
- https://github.com/anthropics/rattle/blob/main/rattle/README.md
- https://github.com/anthropics/rattle/blob/main/rattle/docs/GUIDE.md
- https://github.com/anthropics/rattle/blob/main/rattle/docs/REFERENCE.md
- https://github.com/anthropics/rattle/blob/main/rattle/docs/THREAT_MODEL.md

## Gate status

- [x] Official repository, commit, license, platform, and tools verified.
- [x] Draft policy crate and transition tests written in `rattle/`.
- [ ] Compiler built from the pinned commit on an x86-64 Linux host with 32 GiB memory.
- [ ] `rattle/src/main.rt` compiled and proved.
- [ ] AnTT contracts and proofs added.
- [ ] Differential tests against the Rust host.
