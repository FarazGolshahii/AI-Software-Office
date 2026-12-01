# ADR-0009: A* runs in the client

- Status: Accepted
- Date: 2026-11-30
- Refs: `technical_prd.md` §3 (office-canvas: "tilemap, pathfinding"), §7.1, §8.3; QA plan TC-UI-02; plan D8

## Context

The repository layout and §8.3 put pathfinding in the client. The `AgentWalkTriggered` event also carries `path_nodes`.

## Decision

A* runs in `apps/desktop-client/src/office-canvas/pathfinding`. It uses deterministic tie-breaking and a time-space reservation table, so two walkers never share a tile. `path_nodes` stays in the event as an optional daemon hint for future mobile clients.

## Consequences

TC-UI-02 (12 simultaneous walkers, zero collisions) is a client test. The daemon only needs the floor layout to validate desks.
