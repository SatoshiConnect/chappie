# Rattle prototype

This folder contains Chappie's first Rattle-language experiment: a pure model-selection policy in Rattle's Rust dialect.

The module accepts provider offers and a user policy. It filters unavailable models, checks a minimum capability, respects a per-1,000-token cost ceiling for provider-backed models, and honors a local-only preference. Among eligible offers it chooses the lowest listed price, then higher capability when prices tie. If nothing qualifies, it returns no choice. It never silently relaxes the policy.

Six unit tests are included in the source for budget boundaries, capability and availability filtering, local-only behavior, tie-breaking, and no eligible result. They have not run because the Rattle compiler is unavailable here.

## Scope

This is an isolated policy core. It does not make HTTP requests, run LibreChat, call Nanobot, read configuration, estimate token counts, calculate total request costs, or store companion memory. Those application features are not in this prototype.

The upstream Rattle project describes the language and standard library as incomplete, says there is no package manager, and warns that it is a research preview not intended for production. Its compiler supports x86-64 Linux only. The upstream build guide lists 32 GiB memory, about 10 GiB disk, and a multi-hour bootstrap. This environment has less than those documented requirements, and the compiler is not installed.

## Next steps

On a machine meeting upstream Rattle requirements:

1. Place this module in a Rattle crate using the upstream Bazel setup.
2. Connect the source's unit tests to the Rattle test target and fix any dialect/compiler issues they reveal.
3. Compile and run the tests with the Rattle compiler.
4. Keep network/provider calls and LibreChat/Nanobot integration outside this core until the Rattle toolchain and libraries support the required deployment path.

No claim is made that the source compiles today. It has not been checked by the Rattle compiler.
