# ADR-0021: Night palette for chrome vs floor

- Status: Accepted
- Date: 2026-11-30
- Refs: design `DS-Color` (dark theme), `Main-Night`, `TopBar`, `Office-Iso`; plan D20

## Context

DS-Color defines dark tokens (canvas `#0F1115`, surface `#16181D`). The Main-Night artboard uses slightly deeper values (page `#0B0D11`, panels `#14171D`).

## Decision

App chrome uses the DS-Color dark tokens (`tokens.css`, `data-theme="night"`). The floor stage keeps its own night palette, ported from Office-Iso. A few night values not on DS-Color are marked *derived* in `tokens.css` and need a design review.

## Consequences

One dark theme for all screens. The floor's night lighting is a scene palette, not a second theme.
