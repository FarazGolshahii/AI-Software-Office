# ADR-0018: Protocol v1 command additions

- Status: Accepted
- Date: 2026-11-30
- Refs: `technical_prd.md` §7; QA plan TC-BUDGET-02 (`UpdateBudgetLimit`); plan D17, §4.2

## Context

The design needs actions the PRD's command list does not have: pause and resume everyone, bench and resume an agent, roll back a prompt, approve or deny an install, dismiss an alert, reorder cards, import and export presets, settings, providers and briefings.

## Decision

Protocol v1 is the PRD's events and commands plus the additions listed in plan §4.2, including request / response queries and a `CommandAck` with a `request_id`. `office-protocol` defines them in P1.1, and `ts-rs` generates the TypeScript.

## Consequences

The CI parity job (Rust encodes fixtures, TypeScript decodes them) covers every command and event.
