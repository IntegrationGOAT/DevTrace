# DevTrace - Project Summary

## Architecture

- **Daemon (Rust)**: collectors, normalization/fingerprinting engine, SQLite storage, IPC server, AI provider clients.
- **Desktop app (native GTK3 via Python)**: Overview, Incidents, Kernel Errors, Log Explorer, AI Investigation, API, Resolution History.
- **Native desktop only**: no browser interface or localhost server; communication uses the Unix domain socket IPC v1 protocol.

## Features

- Clickable Overview cards for Critical, Errors, Warnings, Kernel, and Monitoring panes
- Incidents and Kernel Errors cards expand on click to show complete error details/metadata; no Timeline button
- Kernel pane shows kernel journal errors/messages only; kernel entries are excluded from Recent Incidents, Incidents, Log Explorer, and AI incident search
- Kernel “Investigate with AI →” redirects to the AI Investigation tab (same as incidents) instead of rendering inline; investigations only start from the AI tab after the user can enter a prompt
- Search and Clear controls in Incidents, Kernel, Log Explorer, AI Investigation, and Resolution History; the AI Investigation picker is a compact search-only bar (no dropdown or recent list) and the prompt box matches the app input styling with larger text
- Overview has a monitoring on/off toggle, an autostart on/off toggle for login startup, and a central Clear all logs button that deletes all stored logs, kernel events, incidents, diagnoses, and history while preserving API settings
- API tab requires provider and API key; built-in providers have hardcoded official base URLs while custom providers supply their own
- Model is a typable, searchable field (no dropdown): Fetch models loads the usable model list, typing shows closest matches, and blank = auto-select uses a currently available model at request time
- Configuration is verified with a live provider request before saving; API keys never reach the frontend
- Clear all saved API settings button on the API tab removes the saved provider, API key, model, and base URL and resets the form
- Support for Anthropic `/v1/messages`, Gemini `generateContent`, any Inference API provider, and arbitrary custom provider IDs
- One-line Fix contains paste-ready bash commands only, with Copy button

## Provider Configuration

Open the API tab in the desktop app and enter:

1. Provider (select or type a custom provider ID)
2. API key (required for every provider)
3. Base URL (hardcoded for built-in providers; required only for custom providers)
4. Model (type to search the fetched list, or leave blank to use a currently available model at request time)

No CLI/startup prompts are issued. If unconfigured, an error appears only when starting an investigation.
