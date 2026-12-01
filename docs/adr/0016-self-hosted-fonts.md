# ADR-0016: Self-hosted fonts

- Status: Accepted, implemented in P0.4
- Date: 2026-11-30
- Refs: `technical_prd.md` §9.1 (no traffic except LLM endpoints); design `DS-Type`; plan D15

## Context

The artboards load Inter, Space Grotesk and JetBrains Mono from Google Fonts. A local-first app must not call third-party hosts at runtime.

## Decision

The fonts ship inside the app through `@fontsource/*` packages: Latin subset, only the weights DS-Type uses (Inter 400–700, Space Grotesk 500–700, JetBrains Mono 400–600). They are imported in `apps/desktop-client/src/design/fonts.ts`.

## Consequences

About 220 KB of woff2 is added to the bundle. A non-Latin UI language (see plan §8, question 5) would add subsets.
