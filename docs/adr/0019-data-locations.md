# ADR-0019: Where office data lives

- Status: Accepted
- Date: 2026-11-30
- Refs: `technical_prd.md` §4.1, §6.2, §9.1; security spec §2.1; QA plan SEC-FS-03; plan D18

## Context

The PRD keeps data in `~/.virtual-office/`. The vector index lives in `.virtual-office/lancedb/`, and SEC-FS-03 refers to `.virtual-office/office.db` inside a workspace.

## Decision

- **Global**, in `~/.virtual-office/`: `office.db` (all projects), `daemon.lock`, `run/` (socket and endpoint file), `templates/`.
- **Per workspace**, in `<workspace>/.virtual-office/`: the code index (`index.db`, SQLite + sqlite-vec, ADR-0024) and the integration worktree. It is added to `.git/info/exclude` and is never committed.
- The sandbox hides both from every agent.

## Consequences

One daemon serves several projects from one database. Deleting a workspace's `.virtual-office/` only costs a re-index.
