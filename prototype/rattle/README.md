# Rattle prototype

This folder contains Chappie's first Rattle-language policy prototype. The sources use Rattle's Rust dialect and cover three small decision areas:

- `model_policy.rs` filters model offers by availability, minimum capability, price ceiling, and local-only preference. It selects the lowest-priced eligible offer, then higher capability on a price tie. If no offer qualifies, it returns no selection.
- `companion_policy.rs` asks before saving a pending memory proposal and respects approved or rejected decisions.
- `companion_policy.rs` also denies disabled tools and asks for confirmation before enabled consequential tools.

Thirteen unit tests are included across the two source files for these rules. They have not run because the Rattle compiler is unavailable here.

## Scope

This is an isolated policy core. It does not make HTTP requests, run LibreChat, call Nanobot, read configuration, estimate token counts, calculate full request costs, or persist companion memory. Those application features are not in this prototype.

The upstream Rattle project describes the language and standard library as incomplete, says there is no package manager, and warns that it is a research preview not intended for production. Its compiler supports x86-64 Linux only. The upstream build guide lists 32 GiB memory, about 10 GiB disk, and a multi-hour bootstrap. This environment has less than those documented requirements, and the compiler is not installed.

## Next steps

On a machine meeting upstream Rattle requirements:

1. Place these modules in a Rattle crate using the upstream Bazel setup.
2. Connect the source tests to the Rattle test target and fix any dialect/compiler issues they reveal.
3. Compile and run the tests with the Rattle compiler.
4. Keep network/provider calls and LibreChat/Nanobot integration outside this core until the Rattle toolchain and libraries support the required deployment path.

No claim is made that the sources compile today. They have not been checked by the Rattle compiler.
