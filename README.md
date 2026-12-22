# Chappie

Chappie aims to be a ChatGPT-like AI companion that can converse, maintain user-controlled memory, choose models that fit a task and budget, and use an agent runtime to carry out tasks.

## Product direction

Users should be able to start with hosted models without downloading large model files. They can choose available free-tier, lower-cost, or older models when suitable, and optionally connect local models when their hardware supports them. Model choice and any automatic routing should remain visible and under user control.

LibreChat provides the proposed chat interface and provider access. Nanobot provides an agent runtime for tool-using tasks. Chappie adds companion memory, budget-aware model selection, routing policy, and safer tool permissions. The complete vision and staged roadmap are in [docs/product-vision.md](docs/product-vision.md).

## Rattle experiment

You asked to prototype Chappie in Rattle. The first isolated Rattle component is [prototype/rattle/model_policy.rs](prototype/rattle/model_policy.rs), a pure model-selection policy for price, minimum capability, availability, and local-only preferences. Its scope and limitations are in [prototype/rattle/README.md](prototype/rattle/README.md).

This is not a complete Chappie implementation in Rattle. Rattle is an upstream research preview with an incomplete standard library. This environment has 17 GiB memory and about 1.6 GiB free disk, below Rattle's documented toolchain requirements. The Rattle compiler is not installed, so the source has not been compiled or run. The current LibreChat/Nanobot adapter remains a separate Python integration experiment.

## Run the starter locally

Requirements: Docker Desktop or Docker Engine with the Compose plugin, an internet connection, and a model provider key. This starter does not download local model weights.

1. Clone this repository and enter its directory.
2. Copy `.env.example` to `.env`.
3. Replace `CREDS_KEY`, `CREDS_IV`, `NANOBOT_API_KEY`, and `MODEL_API_KEY` with values for your setup. Keep `.env` private.
4. Copy `nanobot-data/config.example.json` to `nanobot-data/config.json`.
5. In that config, replace `REPLACE_WITH_MODEL_ID_FROM_YOUR_PROVIDER` with a model ID offered by the configured OpenRouter-compatible endpoint. `MODEL_API_KEY` supplies the provider key. Free model availability varies by provider.
6. Run `docker compose up --build`.
7. Open http://localhost:3080, create a LibreChat account, and choose **Chappie Nanobot**.

The config example is only a starting point. To use another hosted provider or a compatible local inference server, edit its provider URL and model settings. Local inference may require downloading model files separately.

## What works in this starter

LibreChat provides the chat UI. The private adapter presents a non-streaming OpenAI-compatible chat endpoint and calls the Nanobot Python SDK. It passes the conversation turns supplied by LibreChat into Nanobot on each request, so replies can use the conversation context without relying on a guessed conversation ID. Nanobot can invoke tools that are enabled in its configuration.

The adapter serializes requests through one Nanobot SDK instance. It accepts text message content. Streaming and image/audio inputs are not supported yet. Nanobot's gateway is not used as a chat-completions endpoint.

## Not implemented yet

This starter is not the complete Chappie vision. It does not include a model catalog or price-based router, user-facing long-term memory controls, multi-user isolation testing, or confirmation and audit flows for consequential tools. Nanobot session persistence is not currently used by the adapter. Review the roadmap before treating it as production-ready.

LibreChat is bound to localhost. MongoDB and the adapter are private to the Compose network. Review enabled Nanobot tools before exposing this stack beyond localhost.
