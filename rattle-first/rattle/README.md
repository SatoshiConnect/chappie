# CHAPPIE Rattle policy crate (experimental)

Status: **not compiled and not proved.** This is the Rattle source draft of the
policy in `core/CONTRACT.md`. The Python reference in `host/chappie_core.py` is
the only executable implementation.

## Files

- `src/main.rt` — state enum, `transition_allowed`, test functions, and a small
  `main` self-check. Uses the Rust dialect for a first compile smoke-test.
- `BUILD.bazel` — `rattle_binary` target named `chappie_policy`.
- `MODULE.bazel` — expects a pinned Rattle checkout at `rattle-first/rattle-upstream`.
- `.bazelversion` — upstream Bazel version (9.3.1).

## Build on a suitable x86-64 Linux host

Requirements (from `toolchain/UPSTREAM.md`): x86-64 Linux with AVX2, 16 GiB
memory to use an existing compiler, 32 GiB and 4 to 6 hours to bootstrap one,
Bazelisk as `bazel`, and the pinned source checkout.

```sh
git clone https://github.com/anthropics/rattle rattle-first/rattle-upstream
git -C rattle-first/rattle-upstream checkout 3237c1496bb7566637d2bacf51c67d8c984d4e56
cd rattle-first/rattle-upstream/rattle
./bootstrap.sh                 # long build; creates build/rattle

cd ../../rattle
bazel build //:chappie_policy  # proves memory safety and checks #[test] functions
bazel-bin/chappie_policy       # or the output path reported by Bazel
```

Record the exact commands, compiler version, exit codes, and output. Do not
report a build or proof until it actually runs.

## Next steps

1. Compile this crate with the pinned compiler and fix syntax or proof errors.
2. Move the test functions into a `rattle_test` target if the binary rule cannot run them.
3. Add AnTT contracts and proofs that `transition_allowed` matches
   `core/CONTRACT.md`, including "COMPLETED requires verified_result true".
4. Differential-test the Rattle kernel against the Python reference vectors.
5. Only then connect the Rattle kernel to the host. The host stays the
   authority for approval, permissions, idempotency and audit.
