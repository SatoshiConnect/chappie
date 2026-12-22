# Rattle prototype

This folder contains Chappie's first Rattle-language experiment: a pure model-selection policy in Rattle's Rust dialect.

The module accepts provider offers and a user policy. It filters unavailable models, checks a minimum capability, respects a per-1,000-token cost ceiling for provider-backed models, and honors a local-only preference. Among eligible offers it chooses the lowest listed price, then the higher capability when prices tie. If nothing qualifies, it returns no choice. It never silently relaxes the policy.

## Scope

This is an isolated policy core. It does not make HTTP requests, run LibreChat, call Nanobot, read configuration, estimate token counts, calculate total request costs, or store companion memory. Those application features are not available from this prototype.

The current Rattle project documents that its language and standard library are incomplete, there is no package manager, and the standard library cannot start a process. Its compiler supports x86-64 Linux only and is a research preview. The compiler is not installed in this environment and cannot be built here with the available 17 GiB memory and 4.4 GiB free disk. The upstream build guide calls for 32 GiB memory, about 10 GiB disk, and a multi-hour bootstrap.

## Next Rattle experiment

After installing a compatible Rattle toolchain on a machine meeting upstream requirements:

1. Put this module in a Rattle crate with the upstream Bazel build setup.
2. Add Rattle tests for budget boundaries, unavailable offers, capability thresholds, local-only rules, ties, and no eligible result.
3. Compile and run those tests with the Rattle toolchain.
4. Keep network/provider calls and the LibreChat/Nanobot integration outside this Rattle core until Rattle supports the required OS and networking facilities.

No claim is made that this source compiles today. It has not been checked by the Rattle compiler.
