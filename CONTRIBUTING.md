# Contributing

Read [CLAUDE.md](CLAUDE.md) for the architecture and coding rules, and work only within the current phase of the [roadmap](docs/DEVELOPMENT_ROADMAP.md). Setup is in the [README](README.md#development).

## Branches

- `main` is always buildable. Changes reach it through a pull request with passing CI.
- Create a short-lived branch from `main`, named `<type>/<short-description>`, for example `feat/health-endpoint` or `docs/fix-roadmap-links`.
- Types are the same as for commits, below.
- One topic per branch.

## Commits

Use [Conventional Commits](https://www.conventionalcommits.org/): `<type>(<optional scope>): <summary>`

| Type | Use for |
|---|---|
| `feat` | New behaviour |
| `fix` | A bug fix |
| `docs` | Documentation only |
| `refactor` | A code change that does not alter behaviour |
| `test` | Tests only |
| `build` | Dependencies and build configuration |
| `ci` | GitHub Actions |
| `chore` | Anything else that does not touch product code |

- Scopes are a crate name (`domain`, `application`, `simulator`, `infrastructure`, `api`, `server`) or `mobile`, `contracts`, `docker`.
- Write the summary as an instruction, without a final full stop, in at most 72 characters: `feat(domain): add checked paise arithmetic`.
- Explain why in the body when the reason is not obvious, and name the decision ID (`OQ-NNN`) or ADR if there is one.
- Mark a breaking contract change with `!` after the type or scope.
- Never commit secrets, `.env` files or signing keys.

## Pull requests

- Run the [checks](README.md#checks) before opening one.
- Update the documentation in the same pull request when behaviour or a documented decision changes.
- Commit lock files (`package-lock.json`, `backend/Cargo.lock`) with the change that altered them.
- A new crate, a new major dependency, or a change to the allowed crate dependencies needs the owner's approval first.

## Dependency overrides

The root `package.json` contains npm `overrides`. Remove one when it is no longer needed.

| Package | Why |
|---|---|
| `react`, `react-dom` | Keeps one copy of React, at the version the Expo SDK expects. Change them together with `react` in `mobile/package.json` on every Expo upgrade. |
| `plist`, `parse5` | The versions that Expo and Jest tooling would otherwise pull in have known high-severity vulnerabilities. |
