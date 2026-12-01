# ADR-0010: Integration worktree for parallel agents

- Status: Accepted (spike S5, Windows; see `docs/spikes.md` §S5)
- Date: 2026-11-30
- Refs: `technical_prd.md` §4.2, §9.3; security spec §5; QA plan TC-LOCK-01; plan D9

## Context

The specs ask for one branch per task (`ai-office/task-<id>`) and also for agents that work on the same files at once under advisory leases (`CO_WORK_SYNC`, TC-LOCK-01). One working tree can have only one branch checked out. Checking branches out in the user's own folder would also change their checkout.

## Decision

- All agents work in one **integration worktree**: a linked `git worktree` on `ai-office/<slug>`, outside the user's checkout, so file leases and co-working behave as specified.
- Each task's file set is written to `ai-office/task-<n>` by editing a tree in memory: start from the base tree, upsert the task's files, write it, commit, update the ref. No index or checkout is involved.
- Before every turn the engine takes a snapshot tree. "Undo last turn" restores that turn's paths from it.
- **All git work runs in-process with `gix`** (0.91 or later), including adding the worktree (`Repository::add_worktree`). The `git` CLI is not used on any path.
- **Line endings and filters:**
  - Blobs that go on task branches pass through gix's to-git filter pipeline (`core.autocrlf`, `.gitattributes`), so they are byte-identical to what `git add` would store.
  - Undo snapshots store raw worktree bytes, so an undo restores exactly what was on disk.
- Snapshots of known paths use the paths the turn's file tools wrote. After a shell command (paths unknown) the engine falls back to a gix status scan of the worktree.

## Evidence (S5, Windows 11, SSD, 2,000 files / 50,000 lines, p50 / p95)

| Operation | gix | git CLI |
|---|---|---|
| One `git` process | — | 28 / 47 ms |
| Add the worktree | 0.52 s | 2.33 s |
| Snapshot, known paths | 64 / 83 ms | — |
| Snapshot, full scan | 102 / 123 ms | 206 / 506 ms |
| Commit + update-ref | 7 / 10 ms | 88 / 101 ms |
| Unified diff of a turn | 7 / 10 ms | 51 / 68 ms |
| Restore 5 paths (undo) | 9 / 22 ms | 62 / 135 ms |

With the to-git filters, gix's tree for the same worktree state equalled `git add -A && git write-tree`. Without them, all 150 changed files differed (CRLF from Git for Windows' `core.autocrlf = true`).

## Consequences

- No dependency on an installed `git` for the engine. The user still needs git for their own work, and the daemon does not call it.
- The plan's "under 10 ms" holds for restore (p50), commit and diff. A snapshot costs 60–100 ms, mostly writing loose objects (about 7 trees and 5 blobs per turn), which is small next to a model turn. Keeping objects in memory and persisting them in one pack per turn halves it if needed.
- Tests: snapshot-and-undo property tests, plus a parity test that gix's task-branch tree equals `git write-tree` on Windows with `core.autocrlf = true` and on macOS.
- Still open: how a task branch lands on the integration branch when QA passes (fast-forward of the task commits; conflicts go back to the agent), to settle in P1.6.
