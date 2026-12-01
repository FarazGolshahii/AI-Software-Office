# ADR-0014: The QA SLA table governs releases

- Status: Accepted
- Date: 2026-11-30
- Refs: `technical_prd.md` §1.2, §10; QA plan §2; plan D13

## Context

The specs give different RAM targets: combined under 220 MB (NFR), under 150 MB (Phase 3 exit) and ≤ 180 MB (QA pass); daemon under 25 MB (NFR) vs ≤ 22 MB (QA).

## Decision

Release gates use the QA SLA table (pass / warning / hard failure). The other figures are tracked as stretch targets in `docs/budget-ledger.md`.

## Consequences

CI stage 3 (P5.2) enforces exactly one set of numbers.
