# Chappie

Chappie is intended to be a ChatGPT-like AI companion that can converse, maintain user-controlled memory, choose models that fit the user's needs and budget, and use an agent runtime to carry out tasks.

## Product direction

Users should be able to start with hosted models without downloading large model files. They can choose available free-tier, lower-cost, or older models when suitable, and optionally connect local models when their hardware supports them. Model choice and any automatic routing should remain visible and under user control.

LibreChat is the proposed starting point for the chat UI and provider access. Nanobot is the proposed agent runtime for tool-using tasks. Chappie must add the user-controlled memory, budget-aware model selection, routing policy, and safe tool permissions that make the combined experience a coherent companion. Nanobot does not itself provide automatic model training from every conversation.

See [the full product vision and roadmap](docs/product-vision.md) for the user experience, architecture, boundaries, phases, and acceptance criteria.

## Current prototype direction

The branch contains a LibreChat deployment, a Nanobot SDK adapter, and starter configuration. The adapter is an early integration experiment. It currently handles non-streaming text requests and serializes SDK calls. It does not yet implement the complete product direction above, model price/catalog routing, multi-user memory isolation, or user-facing memory controls.

Nanobot's gateway is not an OpenAI Chat Completions endpoint, so the adapter uses the Python SDK directly. The proposed architecture treats ordinary chat generation and Nanobot tool execution as related but distinct paths. Integration details must be verified against the selected releases before the stack is considered production-ready.

## Local setup

1. Copy `.env.example` to `.env` and set unique values for `CREDS_KEY` and `NANOBOT_API_KEY`.
2. Create `nanobot-data/config.json` in the Nanobot configuration format. Configure a provider, model, and permitted tools.
3. Create `nanobot-data/workspace/`.
4. Run `docker compose up --build`.
5. Open http://localhost:3080 and select **Chappie Nanobot**.

LibreChat is bound to localhost. MongoDB and the adapter use the private Compose network. Keep `.env` private and review enabled Nanobot tools before exposing the stack beyond localhost.
