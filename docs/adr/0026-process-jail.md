# ADR-0026: Tier 3 process jail

- Status: Accepted for Windows (spike S7); macOS still to measure
- Date: 2026-11-30
- Refs: security spec §2.3; QA SEC-CMD-04 ("terminates the entire process group within 1.5 s"); plan P1.5; `docs/spikes.md` §S7

## Context

Without Docker, approved commands run on the host. A runaway build, a fork bomb or a memory bomb must be stopped as a whole tree, and nothing may outlive the daemon.

## Decision (Windows)

- Each command gets its own **Job Object** with:
  - `KILL_ON_JOB_CLOSE`;
  - `ActiveProcessLimit = 256` (the same as the container `--pids-limit`);
  - a per-process memory limit (1 GB, as in the container profile).
- The runner calls `CreateProcessW` with `CREATE_SUSPENDED`, assigns the process to the job, then resumes it. Assigning after a normal spawn leaves a window in which children escape. `std::process::Command` cannot do this, so `office-sandbox` has its own spawn path (or uses `PROC_THREAD_ATTRIBUTE_JOB_LIST`).
- Only the root process gets `CREATE_NO_WINDOW`. Its children inherit that windowless console instead of each starting their own `conhost.exe`.
- Timeout, pause and cancel all use `TerminateJobObject`. If the daemon crashes, Windows closes its job handles and the trees die with it.
- macOS: a new session (`setsid`) and `killpg` with `SIGKILL`, plus the 1 s RSS watchdog. S7's macOS half measures it.

## Evidence (S7, Windows 11; the spike itself ran inside the terminal's job, so nesting works)

| Case | Result |
|---|---|
| 507-process tree, `TerminateJobObject` | All gone after 86 ms |
| Same, last job handle closed | All gone after 65 ms |
| Fork bomb for 3 s | Capped at 256; all gone 205 ms after terminate |
| 256 MB memory cap | 128 MB allowed; 512 MB fails |
| The process holding the job is killed | Its tree is gone after 148 ms |

## Consequences

Every case is far inside the 1.5 s budget. Starting processes is the slow part (the 507-process tree took 0.7 s to come up); killing them is not. CI repeats SEC-CMD-04 on a clean Windows 11 runner, where security software may behave differently.
