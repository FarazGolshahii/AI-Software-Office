# ADR-0025: Tier 2 containers through bollard

- Status: Accepted (spike S6, Docker Desktop on Windows). The install proxy is still to build
- Date: 2026-11-30
- Refs: security spec §2.2; `technical_prd.md` §5.2; QA SEC-CMD-04; plan P4.3; `docs/spikes.md` §S6

## Context

Shell commands run preferably in an ephemeral container. The settings are `--network=none`, `--memory=1024m --memory-swap=1024m --cpus=2.0 --pids-limit=256` and the workspace mounted at `/workspace`. Package installs may reach only an allowlist of registries.

## Decision

- Talk to the engine with **`bollard`**: the named pipe on Windows, the Unix socket on macOS and Linux. Do not shell out to the `docker` CLI.
- Every container is created with:
  - the limits above;
  - a read-only root filesystem and a 64 MB `tmpfs` at `/tmp`;
  - `cap_drop: ALL` and `no-new-privileges`;
  - the unprivileged user `65534:65534`;
  - the workspace bind-mounted at `/workspace`.
- Commands run with `network_mode: none`. Approved installs run on an `internal` Docker network whose only way out is an allowlist proxy container. The proxy is our own static binary, loaded with `docker import` so nothing is pulled from a registry. This part is P4.3 and still needs its own test.
- No image is pulled without the user's approval. The default runner images and their sizes are listed in Settings → Sandbox.

## Evidence (S6, Windows 11, Docker Desktop 29.9.3 on WSL2, `busybox:1.37`)

| Case | Result |
|---|---|
| Connect + version over the named pipe; `ping` | 50–180 ms; 2.3–2.9 ms p50 |
| `--network none` | Only `lo`; outbound requests fail |
| Limits seen from inside | `memory.max` 1 GiB, `pids.max` 256, `cpu.max` 2 CPUs, uid 65534, read-only root |
| Workspace bind mount | Writable; the host sees the file |
| Fork bomb | Capped at 255 processes; `SIGKILL` to exit in 84 ms |
| Memory bomb (1.5 GB) | OOM-killed (exit 137) |
| `internal` network | No egress, no DNS |
| Create + start + wait + remove of `true` | 335 ms p50 when warm |

bollard adds about 2.0 MB raw / 0.7 MB compressed. Part of that (hyper, tokio's I/O) the daemon has anyway.

## Consequences

- If Docker is not running, the sandbox falls back to Tier 3 (ADR-0026) and says so in the UI. Detect this from bollard's connection error. The spike did not test a stopped engine; P4.3 adds that case.
- Go for P4.3. At about a third of a second per container, the runner keeps one container per task step and runs that step's commands in it, rather than one container per command. The cost of `exec` into a running container is not measured yet.
- Still to build and test in P4.3: the allowlist proxy for approved installs.
