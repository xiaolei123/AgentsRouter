# AgentsRouter

**One local endpoint to orchestrate all your AI providers.**

Connect Zhipu, DeepSeek, OpenAI, Anthropic, Gemini and more behind a single local address. When a provider runs out of credit, rejects a key, rate-limits you, or hits a network error, AgentsRouter switches to the next one automatically — ZCode, Codex, Claude Code and any OpenAI-compatible client never notice.

[English](README.en.md) | [简体中文](README.md)

<p align="center">
  <img src="docs/assets/architecture-flow.en.svg" alt="Any agent tool connects to the AgentsRouter local outlet with any protocol; protocols are converted and requests are routed by provider priority with automatic failover" width="100%">
</p>

> Current version: **v0.4.0** · Windows 10 / 11 x64 · macOS arm64

## Download

Get the latest build from [Releases](https://github.com/xiaolei123/AgentsRouter/releases/latest), or download v0.4.0 directly:

| Package | File | Notes |
| --- | --- | --- |
| Installer (recommended, Windows) | [AgentsRouter_0.4.0_x64-setup.exe](https://github.com/xiaolei123/AgentsRouter/releases/download/v0.4.0/AgentsRouter_0.4.0_x64-setup.exe) | Double-click to install per user without admin rights; creates Start Menu and Desktop shortcuts |
| Portable (Windows) | [AgentsRouter_0.4.0_x64-portable.zip](https://github.com/xiaolei123/AgentsRouter/releases/download/v0.4.0/AgentsRouter_0.4.0_x64-portable.zip) | Unzip and run `AgentsRouter.exe`; no installation required |
| macOS (arm64) | [AgentsRouter_0.4.0_aarch64.dmg](https://github.com/xiaolei123/AgentsRouter/releases/download/v0.4.0/AgentsRouter_0.4.0_aarch64.dmg) | Drag into Applications; not notarized — on first launch allow it under System Settings → Privacy & Security or choose "Open Anyway" |

**Requirements:** Windows 10 (1809+) or Windows 11, x64 (WebView2 Runtime required; included in Windows 11); macOS 13+, Apple Silicon (arm64).

- Installer and portable builds share the same data directory: `%APPDATA%\com.agentsrouter.desktop`.
- First launch generates an outlet access key and starts the local outlet at `http://127.0.0.1:7788`.
- The builds are not code-signed: Windows may show "Unknown publisher" (choose "Run anyway"), and the macOS DMG is not notarized so Gatekeeper may block the first launch (right-click → Open, or allow it under System Settings → Privacy & Security).
- AgentsRouter runs as a single instance: launching it again simply brings the existing window to the front.

## Why AgentsRouter

- **Automatic failover clients never notice:** Models with the same public name are aggregated across providers by priority. Quota exhaustion, invalid keys, rate limits, region restrictions and transient network failures are classified and handled with cooldowns, circuit breaking, half-open probes, parameter-fix retries and session affinity; recovered providers come back automatically. Clients only need one model name — retries, switching and recovery all happen inside AgentsRouter.
- **One outlet, three interoperable protocols:** A single local port serves `POST /v1/chat/completions`, `POST /v1/responses` and `POST /v1/messages`. Use any protocol you like; AgentsRouter converts requests and streams internally and records any dropped or downgraded parameters.
- **Fine-grained routing control:** Reorder providers to change failover order for same-name models; exclude or restore a provider for one specific model without affecting others; build ordered cross-provider aliases (e.g. `coding` → provider B's `b-model` → provider A's `a-model`); or pin a single provider with `vendor/model`.
- **Usage, speed and caching at a glance (new in v0.2):** The Stats page shows cache hit rate, average generation speed (tokens/s), request and token trends, provider/model rankings, failure categories and protocol distribution, with filtering by provider and upstream model. The Logs page paginates requests (200 per page) and can group by session; expanding a row shows the local request id, session key and attempt trail including each attempt's upstream request id. It records each request's attempt trail, failure reasons, conversion losses, first-token latency, cache reads and per-request speed. Each model row has a "Probe upstream request id" action that sends one minimal request, shows the outgoing request and incoming response, and lets you edit and save the extraction rule (`header:` / `body:` / `sse:` paths). The Models page shows each model's live speed (estimated from output while generating, then linearly decaying to zero over 3 seconds after completion — never stuck on a stale value when idle).
- **One place for providers and models:** 15 built-in presets (Zhipu, Z.ai, DeepSeek, Moonshot, Alibaba Cloud Bailian, Volcengine Ark, MiniMax, StepFun, Baidu Qianfan, SiliconFlow, OpenAI, Anthropic, Google Gemini, xAI and OpenRouter) plus arbitrary custom providers. Each provider supports multiple protocol endpoints, its own proxy and timeouts, and connectivity tests that do not consume model quota. Model lists are fetched automatically after saving; select which models to enable in the provider edit dialog and refresh the list anytime. The Models page only shows enabled models and lets you add models manually or override context window, max output and tool / vision / reasoning capabilities.
- **Zero-friction onboarding:** Built-in guides for ZCode, Codex, Claude Code and generic OpenAI-compatible clients, with one-click copy for the base URL, outlet access key and model names. You can also send a test request through the outlet and see the actual provider, latency and each attempt's result.
- **Your data stays local:** The outlet listens only on loopback (`127.0.0.1` / `localhost` / `::1`), rejects non-local Host headers and requires an outlet access key by default. Configuration and logs stay in the local app data directory. AgentsRouter never modifies the configuration of ZCode, Codex, Claude Code or any other app, and request/runtime logs never contain keys or conversation content.
- **Runs quietly in the background:** Closing the window hides it to the system tray while the outlet keeps serving requests. Quit from the tray when you want to stop it, or enable launch at login.

## How it works

```text
Any agent tool (Claude Code / Codex / ZCode / any compatible client)
   Anthropic Messages · OpenAI Responses · OpenAI Chat Completions
                         │  http://127.0.0.1:7788
                         ▼
                AgentsRouter local outlet
    protocol conversion ─ model routing ─ auto failover ─ logs & stats
          │
   ┌──────┼──────────┐
Provider A  Provider B  Provider C   (tried in priority order, falling back automatically)
   Protocols are converted automatically: a Messages client reaches a Chat Completions-only provider
```

## Quick start

1. **Install and launch**  
   Run the installer or unzip the portable build. The outlet starts automatically at `http://127.0.0.1:7788` with an AgentsRouter icon in the tray. Closing the window only hides it to the tray; to quit completely, right-click the tray icon and choose "Quit".

2. **Add a provider**  
   Open **Providers** and click **Add provider**: pick one of the 15 presets and paste your API key, or define a custom provider with a name, key and at least one protocol endpoint (Chat Completions / Responses / Messages; a missing `/v1` is appended automatically, and a trailing `#` uses the URL as-is). Model discovery runs automatically after saving, and you can run a connectivity test before saving.

3. **Choose models to enable**  
   Edit a provider on the **Providers** page to see all fetched models, tick the ones you want and save. Use **Refresh models** to fetch the list again at any time. Unchecked models stay hidden from the **Models** page and public model list. The Models page also lets you add models manually and override context window, max output and tool / vision / reasoning capabilities.

4. **(Optional) Tune routing**  
   Reorder providers on the **Routes** page or the provider list to change failover order for same-name models. Exclude or restore a provider for a specific model without touching other models, or create aliases that define an ordered cross-provider fallback chain.

5. **Connect your client**  
   Open **Connect**, copy the base URL and outlet access key, and follow the guide for your client. Use **Send test through outlet** to verify the whole path first. Detailed guides are also in [docs/connect-guides.md](docs/connect-guides.md).

6. **Inspect logs and stats**  
   The **Logs** page appends requests in real time; expand a row to see its attempt trail, conversion losses, token usage, first-token latency, cache hit rate and generation speed. The **Stats** page shows request and token trends, failure categories and protocol distribution for Today / Last 7 days / a custom date range (single day or start–end interval, up to 366 days), filterable by provider and upstream model, along with cache hit rate, average generation speed and average latency.

### Client setup at a glance

| Client | Protocol | Base URL | Key |
| --- | --- | --- | --- |
| ZCode | Anthropic Messages | `http://127.0.0.1:7788` | Outlet access key |
| Codex | Responses | `http://127.0.0.1:7788/v1` | Outlet access key (`AGENTS_ROUTER_API_KEY` env var) |
| Claude Code | Messages | `http://127.0.0.1:7788` (`ANTHROPIC_BASE_URL`, without `/v1`) | Outlet access key (`ANTHROPIC_AUTH_TOKEN`; avoid setting `ANTHROPIC_API_KEY` at the same time) |
| Generic OpenAI-compatible client | Chat Completions | `http://127.0.0.1:7788/v1` | Outlet access key |

- The port shown on the **Connect** page is authoritative; changing the port updates all in-app guides automatically.
- If **Require access key** is turned off, any non-empty value works as the client key (not recommended).

### How model names work

- **Public model name** (e.g. `deepseek-chat`): aggregates all enabled providers offering that model and tries them in provider priority order.
- **Alias** (e.g. `coding`): tries your ordered targets in sequence and takes precedence over same-name models.
- **`vendor/model`**: when the first segment matches a configured provider id, the request goes only to that provider (provider ids appear in logs and the `x-agents-router-upstream` response header). Use this form directly: the model-list endpoint `GET /v1/models` returns only public model names and aliases and does not list vendor entries (looking one up by id via `GET /v1/models/{vendor/model}` still works).
- If no usable target exists, the outlet returns 404 with the requested model name in the error message.

## Data and privacy

- **Local only:** The outlet binds only to `127.0.0.1` / `localhost` / `::1` and checks the Host header, so other machines cannot connect.
- **Data directory:** `%APPDATA%\com.agentsrouter.desktop` holds configuration and request logs in `agents-router.db`, runtime logs in `logs/agents-router.log.YYYY-MM-DD`, and the offline model catalog in `models-dev.json`.
- **Provider keys:** Stored in plaintext in the local database and never uploaded anywhere. The UI shows only the last 4 characters by default and lets you reveal the full key; the provider form clearly states where keys are stored.
- **Log redaction:** Request and runtime logs never contain keys or conversation content; keys echoed in upstream errors are redacted and error text is truncated to 500 characters. Request logs keep at most 7 days or 5,000 rows.
- **Request IDs:** Every response carries `x-agents-router-request-id` (a locally generated `req_` id matching the request log). Upstream request ids are auto-detected by rule precedence: per-vendor per-protocol rule > built-in candidate headers > response body id > first stream event id, with the source recorded. When nothing matches, redacted candidate fields are kept. On the Models page, each model has a "Probe upstream request id" action that sends one minimal request, shows the outgoing request and incoming response, and lets you edit and save the extraction rule (`header:` / `body:` / `sse:` paths) for that vendor × protocol; rules can also be cleared (restore auto) in the vendor editor's advanced options.
- **Session grouping:** Each request log row records a session key (client session header / body fields / hash of system prompt and first two user messages). The Logs page can group by session; legacy rows fall under "unassigned session".
- **No side effects on other apps:** AgentsRouter never modifies configuration files of ZCode, Codex, Claude Code or any other app.

## FAQ

**Q: My client gets 401 or "model not found".**  
- 401: Make sure the client uses the same outlet access key shown on the **Connect** page. Regenerating the key in **Settings** invalidates the old one immediately. For Claude Code, set the key in `ANTHROPIC_AUTH_TOKEN` and avoid setting `ANTHROPIC_API_KEY` at the same time.
- 404: Make sure the provider is enabled and the model is ticked in its edit dialog; use the public model name, an alias, or `vendor-id/model`. You can also debug with **Send test through outlet** on the **Connect** page.

**Q: A provider keeps failing. How do I recover it?**  
Failures are classified automatically and put the provider into cooldown or circuit-open state; it is probed again automatically when the cooldown expires. After fixing the key or topping up, click **Recover health** on the provider card to clear its cooldown / circuit state immediately.

**Q: Does the app keep running after I close the window?**  
Yes. Closing the main window only hides it to the tray; the outlet keeps serving requests. To quit completely, right-click the tray icon and choose "Quit", which stops the outlet and releases the port.

**Q: How do I enable launch at login or open the data directory?**  
Both are in **Settings**: toggle **Launch at login** (off by default) or click **Open data directory** to browse configuration and logs in Explorer.

## Development and build

The core is Rust (`crates/ar-core`: local HTTP outlet, protocol conversion, routing and failover, SQLite storage — fully testable without the UI). The desktop shell uses Tauri 2, and the UI uses React 18 + TypeScript + Vite.

```bash
# Install dependencies
npm install

# Run in development
npm run tauri dev

# Full quality gate: Rust fmt / clippy / tests + frontend lint / typecheck / tests / build
npm run check

# Build release artifacts (NSIS installer and executable)
npm run tauri build

# Build the portable zip (run npm run tauri build first)
node scripts/make-portable.mjs
```

Prerequisites: Rust 1.92+, Visual Studio 2022 (Desktop development with C++), Node.js 20+, and the WebView2 Runtime.

More docs: [Local API](docs/local-api.md) · [Built-in presets](docs/presets.md) · [Client guides](docs/connect-guides.md) · [Product overview](PRODUCT.md)

## Versions

- **v0.4.0:** Logs page pagination (200 per page, prev/next) and session grouping; each request records a local request id (`x-agents-router-request-id` response header) and session key, with upstream request id and source per attempt; Stats page supports a custom date range (single day or start–end interval, up to 366 days); each model on the Models page can probe the upstream request id, showing the actual outgoing request and incoming response and letting you save an extraction rule; the daily usage panel was removed from the Logs page.
- **v0.3.0:** New per-model generation-speed and cache-hit-rate timelines on the Stats page (10-minute buckets for today, hourly for the last 7 days) with hover readouts for every model; the "today" boundary and time axis now follow the local timezone, and the Stats page auto-refreshes every 60 seconds; the outlet `GET /v1/models` now lists public model names only (`vendor/model` remains routable and still resolvable by id); on macOS Cmd+W now matches the close button (hides to tray and removes the Dock icon).
- **v0.2.0:** Adds cache hit rate and average generation speed metrics, provider/model filtering on the Stats page, live speed in the model list, true first-token latency, and model selection plus refresh in the provider edit dialog. Also removes browser-style refresh / inspect / zoom and native context menus, with an in-app editing menu for text fields.
- **v0.1.0:** First public release with multi-provider management, automatic failover, the three-protocol outlet and local usage statistics.
