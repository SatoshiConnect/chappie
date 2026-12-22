# Chappie

Chappie combines LibreChat's multi-model chat interface with Nanobot's agent runtime and tools.

## Architecture

```text
Browser → LibreChat → Chappie Adapter → Nanobot Python SDK → model providers and configured tools
                 └── accounts and chat UI         └── Nanobot workspace and memory
```

LibreChat owns the chat UI and account experience. It calls a private OpenAI-compatible endpoint provided by the Chappie Adapter. The adapter maps each LibreChat conversation to a Nanobot SDK session and returns the agent reply as a chat completion. Nanobot's gateway is not a Chat Completions endpoint, so the adapter uses the supported Python SDK directly.

## Run locally

1. Copy `.env.example` to `.env` and set unique values for `CREDS_KEY` and `NANOBOT_API_KEY`.
2. Create `nanobot-data/config.json` using the Nanobot configuration format. Configure at least one model provider and the model/tools Nanobot may use.
3. Create `nanobot-data/workspace/`.
4. Run `docker compose up --build`.
5. Open http://localhost:3080 and select **Chappie Nanobot**.

LibreChat is bound to localhost. MongoDB and the adapter remain on the private Compose network. Nanobot's config and workspace are mounted into the adapter container.

## Request flow

1. LibreChat sends messages and its conversation identifier to `/v1/chat/completions`.
2. The adapter validates the shared bearer token and derives a Nanobot session key.
3. Nanobot runs the turn with the configured model, tools, and workspace.
4. The adapter returns a chat completion to LibreChat.

## Current boundaries

- Text chat is supported without streaming. Streaming requests receive HTTP 501.
- Nanobot session history provides continuity. Existing LibreChat history is not imported into Nanobot.
- The starter serializes SDK calls through one Nanobot instance. For larger deployments, introduce a bounded queue and concurrency-safe agent lifecycle.
- Tool access follows `nanobot-data/config.json`. Review enabled tools and protect this stack before exposing it beyond localhost.

The Nanobot provider/model belongs in Nanobot's `config.json`. `NANOBOT_MODEL` is the display label used by LibreChat. Keep `.env` private.
