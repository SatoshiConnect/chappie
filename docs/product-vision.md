# Chappie product vision

## Goal

Chappie is a ChatGPT-like AI companion that can converse naturally, keep useful user-approved context over time, and carry out tasks by directing AI models and tools. It should let people choose a capable model that fits each task and their budget. Users must not need to download a large model just to get started.

## User experience

- Start with hosted models through provider APIs, including available free tiers, lower-cost options, and older models that providers still offer.
- Add local models when desired and supported by the user's hardware. Local downloads are optional.
- Pick a model manually or select a preference such as lower cost, faster response, local-only, or higher capability.
- Chat with continuity, reason through work, and request actions that use enabled tools.
- Review, edit, export, or delete saved memories. Ask before retaining sensitive or uncertain personal details.
- See the selected provider/model and, when available, token usage and cost estimates.

Older models remain valid choices when they meet the task. Chappie must not silently route every request to the newest or most expensive model. Automatic routing should be opt-in, transparent, overridable, and bounded by user preferences.

## System responsibilities

### LibreChat

Use LibreChat as the starting chat application for conversations, accounts, and multi-provider model access. Confirm supported configuration against the chosen LibreChat release.

### Nanobot

Use Nanobot as an agent runtime for interpreting requests, managing agent sessions, and invoking configured tools. Nanobot is the action-taking component. Its configured model and enabled tools determine what it can do.

### Jiwa

Use [Jiwa](https://github.com/AryaBandhu/jiwa) as the reference for an optional desktop companion client. Jiwa demonstrates voice-driven Windows/macOS interaction, screen-aware desktop tasks, provider connections, and local permission controls. It is a desktop Electron application, not a server-side agent API, so Chappie must not assume it can be embedded as a drop-in Nanobot tool.

The first integration decision is whether Chappie will connect to Jiwa as a separate local desktop client or implement a small, authenticated local desktop bridge using the same interaction patterns. Desktop control must run on the user's machine, require OS permissions, support immediate stop/takeover, and request approval for consequential actions. Screen or audio data must not leave the device unless the user has chosen a provider and the task needs it.

Jiwa's upstream repository declares the MIT license. Review the current license and preserve its notices before copying or adapting code. Prefer the upstream Jiwa repository over repositories named Skydive GPT that identify themselves as Jiwa v0.6.0 copies.

### Chappie services

Chappie adds product behavior that must not be assumed to come from either dependency:

- A model catalog and router for hosted and local providers, capabilities, availability, and known pricing.
- Companion memory stored separately from model weights and credentials. Store user-approved preferences and durable facts with source and timestamp, with edit/delete controls.
- Task and tool policy that shows available actions, restricts access, and requests confirmation for consequential actions.
- Usage visibility using provider-reported token and cost data where available. Label estimates clearly.
- An integration adapter between chat, routing/memory services, and Nanobot. Nanobot's gateway health/runtime API is not an OpenAI chat endpoint.
- A local desktop connector for optional Jiwa-style voice, screen understanding, and desktop actions. It must be isolated from hosted chat services and only communicate through an authenticated local bridge.

## High-level architecture

```text
                 +--> LibreChat UI ----+
User ------------+                     +--> Chappie API
                 +--> Jiwa desktop ----+        |- model routing -> hosted or local model APIs
                     (optional)                  |- memory service -> user-controlled memory store
                                                 |- agent tasks -> Nanobot -> enabled tools
                                                 `- desktop tasks -> authenticated local Jiwa bridge
```

The initial connector can expose an OpenAI-compatible API to LibreChat if that matches the selected release. It must call a real model provider or compatible inference endpoint for text generation. Nanobot is called for agent execution and tool use. Jiwa or a local desktop bridge handles local screen/voice interaction and desktop input. Model generation, remote agent tools, and local desktop control are distinct paths with separate permissions.

## Learning and memory

Learning means Chappie can use durable, user-controlled memory and adapt to preferences. It does not mean model weights are automatically retrained after each conversation. Start with explicit memory review and user edits. Later, add suggested memories that need approval and optional retrieval from user-provided documents. Keep memory portable across providers.

## Cost and model policy

- Cloud model use may need a provider account or API key. Free tiers can be limited and can change.
- Older models can be selected only while their providers expose them.
- Local inference avoids sending prompts to that hosted provider, but may need a large download and suitable hardware.
- Show provider and model names. Claim exact costs only when current pricing and usage data exist.
- Respect the selected model, budget, and local-only setting. Clearly disclose any fallback.

## Delivery roadmap

### Phase 1: useful chat foundation

- LibreChat chat UI with a configured hosted provider and one local-compatible endpoint option.
- Reliable provider/model selection and clear display of the selected model.
- Deliberate Nanobot agent mode/tool with session mapping and clear errors.
- No required local model download.
- Setup documentation and example configuration.

### Phase 2: companion continuity

- Persistent conversation-to-agent session mapping.
- User-controlled memory with view, edit, delete, and export.
- Memory retrieval across supported models.
- Separate conversation history, Nanobot session state, and durable companion memory.

### Phase 3: budget-aware assistance

- Model catalog with capability and provider metadata.
- Cost and token reporting where source data exists.
- Optional routing preferences for simple/low-cost versus demanding tasks.
- User-visible routing decisions and manual override.

### Phase 4: safer task automation

- Per-tool permissions and action previews.
- Confirmation for external or consequential actions.
- Job status, cancellation, and audit history.
- Add integrations after access and failure behavior are defined.

### Phase 5: optional voice and desktop companion

- Validate Jiwa integration options and current upstream APIs before choosing a dependency or adapting code.
- Connect an optional Windows/macOS desktop client to Chappie's provider and conversation services without moving desktop-control permissions to the server.
- Add push-to-talk or wake-word voice, screen-aware help, and local desktop tasks only after a local authenticated bridge exists.
- Add OS permission onboarding, action preview/confirmation, visible task progress, user takeover, and a reliable stop control.
- Keep voice and screen capture local by default. Disclose and obtain user intent before sending captured content to a hosted model.
- Preserve upstream license notices if any Jiwa code is adapted.

## Acceptance criteria

- A new user can chat without downloading local model weights.
- A user can select an older or lower-cost available model and keep that choice.
- A user can choose a local endpoint without making local inference mandatory.
- Chappie can use Nanobot for a task requiring an enabled tool and return a clear result.
- Durable memory can be inspected, corrected, and deleted by the user.
- Provider, cost limitations, and tool permissions are clear enough for users to understand what will happen.
- Optional desktop control runs locally, is permission-gated, can be stopped immediately, and does not silently transmit screen or audio data.

## Decisions for prototyping

- Should Nanobot handle every turn or only turns that need tools?
- How should multi-user identity map to Nanobot sessions and isolated memory?
- Which hosted providers and local inference servers should be supported first?
- How should pricing refresh and routing work when price or usage data is unknown?
