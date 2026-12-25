# Contracts

Shared REST and WebSocket contracts between the backend and the mobile app, as the npm workspace `@bullion/contracts`.

| File | Generated from | Phase |
|---|---|---|
| `openapi.json` | Rust types and handlers | 2 (OQ-061) |
| `generated/openapi.ts` | `openapi.json` | 2 (OQ-061) |
| `index.ts` | Written by hand: the types that the app may import | 2 |
| `ws.schema.json` | Rust WebSocket message types (OQ-089) | 6 |
| Example WebSocket messages | Written by hand, valid and invalid | 6 |

From the repository root:

```sh
npm run contracts:generate    # after changing an endpoint or a response type
npm run check:contracts       # also run by CI; changes nothing
```

This workspace has its own TypeScript 5, because `openapi-typescript` does not support version 6 yet. The app uses the generated types with version 6.

Generated files are never edited by hand. See [API_SPECIFICATION.md §2](../docs/API_SPECIFICATION.md#2-contract-tooling).
