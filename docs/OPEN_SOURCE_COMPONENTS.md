# CHAPPIE — Open-source component inventory
Updated: 2026-12-22. **Research shortlist, not installed dependencies or a verified compatibility matrix.**

## Current repository evidence
- `main`: Rust local control host, SQLite journal and experience records, policy validation, approval broker, recovery, basic app/URL launching. See `rattle-first/ROADMAP.md` and `rattle-first/rust/` on `main`.
- `feat/rust-first-starter`: Rust-only branch with the experimental Freefall dry-run bridge (`freefall_bridge`), **not yet merged to `main` or end-to-end tested**.
- `feat/librechat-nanobot-integration`: separate experimental integration branch; **not merged**.
- No verified M3 macOS end-to-end test. The Rust host does not yet implement LLM planning, MCP client, Ollama, browser interaction, full file/terminal execution or robotics.

## Candidate components (evaluate before adopting)
| Capability | Candidate | Source | Proposed integration | Status |
| --- | --- | --- | --- | --- |
| Rust model/agent abstractions | Rig | https://github.com/0xPlaygrounds/rig | Rust crate adapter; evaluate tool-call API | Candidate |
| Local inference | Ollama | https://github.com/ollama/ollama | Local HTTP API, optional install | Candidate |
| Native Rust inference | Candle | https://github.com/huggingface/candle | Future alternative to Ollama | Deferred |
| Chat UI | LibreChat | https://github.com/danny-avila/LibreChat | External UI/API bridge | Separate branch |
| Lightweight agent | Nanobot | Verify exact upstream repository before selecting | External service adapter | Separate branch |
| Desktop control | Freefall | https://github.com/walidboulanouar/freefall | Explicit dry-run CLI bridge | Dry-run bridge on `feat/rust-first-starter` |
| Desktop execution alternative | Open Interpreter | https://github.com/openinterpreter/openinterpreter | Evaluate as alternative, not concurrent controller | Candidate |
| Browser agent | Browser Use | https://github.com/browser-use/browser-use | Sidecar/service API | Candidate |
| Browser workflow | Skyvern | https://github.com/Skyvern-AI/skyvern | Evaluate license and service footprint | Deferred |
| Computer-use workflow replay | FreeComputerUse | https://github.com/OthmaneBlial/FreeComputerUse | Research repeatable skills | Candidate |
| Memory vector search | sqlite-vec | https://github.com/asg017/sqlite-vec | SQLite extension, version pin | Candidate |
| Memory service | Mem0 | https://github.com/mem0ai/mem0 | Compare with lightweight local memory | Deferred |
| Temporal knowledge graph | Graphiti | https://github.com/getzep/graphiti | Optional external service | Deferred |
| RAG | LlamaIndex | https://github.com/run-llama/llama_index | Optional document indexing sidecar | Candidate |
| MCP | Rust MCP SDK | https://github.com/modelcontextprotocol/rust-sdk | Tool transport/client with permission gateway | Priority |
| Telemetry | OpenTelemetry Rust | https://github.com/open-telemetry/opentelemetry-rust | Task tracing and diagnostics | Priority |
| Agent evaluation | Promptfoo | https://github.com/promptfoo/promptfoo | Offline benchmark and regression suite | Candidate |
| Speech to text | whisper.cpp | https://github.com/ggml-org/whisper.cpp | Optional local audio adapter | Deferred |
| Text to speech | Piper | https://github.com/rhasspy/piper | Evaluate maintained forks, voices, license | Deferred |
| Robotics middleware | ROS 2 | https://github.com/ros2/ros2 | Isolated robotics service, not desktop core | Future |
| Robot simulator | Webots | https://github.com/cyberbotics/webots | Simulation-first evaluation | Future |
| Multi-agent Rust | Swarms-rs | https://github.com/kyegomez/swarms-rs | Compare only; avoid duplicate orchestrators | Deferred |
| Workflow engine | Temporal SDK Core | https://github.com/temporalio/sdk-core | Consider only when local journal is insufficient | Deferred |
| Secret management | SOPS | https://github.com/getsops/sops | Evaluate with macOS Keychain | Candidate |
| Self-improvement reference | SWE-agent | https://github.com/SWE-agent/SWE-agent | PR-based code proposals and tests | Future |
| Distributed messaging | NATS | https://github.com/nats-io/nats-server | Only when multi-host required | Future |
| OCI runtime | youki | https://github.com/containers/youki | Linux-focused; **not a native macOS sandbox** | Not selected |

## Missing CHAPPIE-owned integration features
1. Model provider interface and explicit model selection/fallback.
2. Agent loop: observe, plan, tool proposal, approval, execute, independent verify, record.
3. MCP client and typed tool registry with per-tool capabilities.
4. Real file/terminal tools with constrained filesystem scope and tests (currently validation only).
5. End-to-end Freefall desktop bridge with audit and emergency stop.
6. Browser session control with domain allowlist and result verification.
7. Selective memory retrieval, user review, deletion, and skill replay.
8. Background task scheduler, cancellation, idempotency, and recovery tests.
9. Secret handling, prompt-injection defenses, budget controls and permissions.
10. Tracing, metrics, benchmarks and Apple Silicon hardware acceptance tests.
11. Optional voice/vision modules and eventual robotics simulation.

## Integration order and acceptance gates
- **P0: Baseline** — Run Rust CI and an actual macOS M3 test; record failures and reproducible commands.
- **P0: Reasoning** — Add one cloud provider and one Ollama endpoint behind a typed Rust interface. Tests mock provider errors, malformed tool calls and timeouts.
- **P0: Agent execution** — Add typed tool gateway, MCP, per-action approval and verified results; preserve existing fail-closed semantics.
- **P1: Desktop/browser** — Validate upstream Freefall CLI contract; execute a scoped desktop task only after approval and reliable stop. Add browser adapter separately.
- **P1: Memory/skills** — Retrieve relevant experiences, record provenance, test replay, allow memory deletion.
- **P1: UX/observability** — Connect UI branch, expose task state, token usage, cost estimate and logs.
- **P2: Voice/robotics** — Opt-in modules, simulation before physical actuators.

## Adoption checklist for every upstream
Record repository, exact commit/tag, license/SPDX, license obligations, maintenance status, supported macOS ARM64 version, CPU/RAM use, API contract, secrets/data flow, test results, rollback plan and update owner. **Do not mark compatible, installed, secure or complete until verified.**

## Operating principle
Rust remains the single authority for task state, policy, approval and audit. External projects are replaceable adapters, not parallel uncontrolled agents. No model may bypass policy, access owner funds or execute unapproved high-impact actions.
