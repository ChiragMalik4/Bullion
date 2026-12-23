# Contracts

Shared REST and WebSocket contracts between the backend and the mobile app. Empty until later phases:

| File | Generated from | Phase |
|---|---|---|
| `openapi.json` | Rust types and handlers | 2 (approach Proposed, OQ-061) |
| `ws.schema.json` | Rust WebSocket message types (OQ-089) | 6 |
| Example WebSocket messages | Written by hand, valid and invalid | 6 |

Generated files are never edited by hand. See [API_SPECIFICATION.md §2](../docs/API_SPECIFICATION.md#2-contract-tooling).
