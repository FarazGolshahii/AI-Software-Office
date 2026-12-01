# Security policy

The Virtual AI Software Office runs AI agents that read, write and execute code on your machine. The sandbox, the command policy and the handling of provider keys are security boundaries, and reports about them are very welcome.

The threat model and the controls behind it are in the [security, sandboxing and resilience specification](docs/security_sandboxing_resilience_specification.md).

## Supported versions

The project is pre-release (0.1.x). Security fixes land on the `main` branch only.

## Reporting a vulnerability

Do **not** open a public issue, pull request or discussion for a vulnerability.

Report it privately with GitHub's [**Report a vulnerability**](https://github.com/FarazGolshahii/AI-Software-Office/security/advisories/new) form (Security tab, then Advisories). Please include:

- what an attacker can achieve, and in which configuration (operating system, sandbox tier, model provider);
- steps or a proof of concept that reproduce it;
- the commit you tested.

You will get an acknowledgement, updates while a fix is prepared, and credit in the published advisory unless you prefer to stay anonymous. Please keep the details private until the fix is released.

## Scope

In scope:

- escaping the Wasmtime (WASI P2) tool sandbox, the container tier or the process jail;
- bypassing the path policy, or the command policy and its shell parser ([ADR-0029](docs/adr/0029-shell-subset-parser.md));
- provider keys or other secrets reaching logs, the event stream, prompts or tool output past the redaction filter;
- connecting to the daemon's loopback WebSocket without the per-launch token or from an origin outside the allowlist ([ADR-0011](docs/adr/0011-loopback-websocket.md));
- agent work moving `main` or destroying user files outside the git safety rules ([ADR-0010](docs/adr/0010-git-integration-worktree.md)).

Out of scope:

- an agent doing something the configured policy allows (open a normal issue if a default seems unsafe);
- attacks that need an already compromised user account or administrator access;
- vulnerabilities in third-party dependencies with no impact on the office (report those upstream).
