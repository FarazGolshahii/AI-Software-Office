# ADR-0029: Our own fail-closed shell-subset parser

- Status: Accepted
- Date: 2026-11-30
- Refs: security spec §3.1; `implementation_plan.md` P1.5 (command policy), §3.2; QA plan SEC-CMD-01 … 05; code: `crates/office-sandbox/src/shell.rs`, `policy.rs`, `runner.rs`

## Context

The security spec and plan P1.5 name `brush-parser` / `shlex` for the command policy: parse every `sandbox_exec` line, classify each simple command against the allow / ask / deny tables, and refuse what cannot be classified.

Two facts changed the choice while building P1.5:

1. **We never run a shell.** The Tier 3 runner (ADR-0026) starts programs directly and wires pipes and redirects itself, so no line is ever handed to `bash` or `cmd.exe`. A full POSIX grammar (functions, arithmetic, parameter expansion, …) would parse constructs the runner cannot execute anyway.
2. **Classification must fail closed and see everything.** An attacker hides commands inside `$(…)`, backticks, subshells or process substitution. The policy has to inspect those inner commands *and* refuse the line, whatever they contain.

## Decision

`office-sandbox::shell` is a small hand-written parser (about 700 lines with its tests).

- **Executes:** simple commands with single-quoted, double-quoted and (POSIX only) backslash-escaped words; `NAME=value` prefixes; pipelines `|`; lists `&&`, `||`, `;` and newlines; redirects `>`, `>>`, `<`, `2>`, `2>&1`, `&>` to workspace files. On Windows backslashes stay literal, because they are path separators.
- **Recognises but never runs:** command substitution (`$(…)`, backticks), subshells and `{ …; }` groups, process substitution, background jobs (`&`), here-documents (`<<`), `|&`. Their inner text is parsed too.

The policy (`policy.rs`) walks the parse, nested constructs included (depth limit 4), and takes the worst verdict:

- every recognised construct is **denied**, after its inner commands were classified (a hidden `rm -rf /` still shows up as a security event);
- `$VAR` expansions are denied (secret-looking names such as `$OPENAI_API_KEY` as a security event), and so is a leading `~`; globs are passed to the program literally, never expanded;
- inline interpreter code (`bash -c`, `node -e`, `python -c`, `powershell -Command`, …), piping into a shell (`curl … | bash`), protected environment variables (`PATH`, `LD_PRELOAD`, `DYLD_*`, …) and absolute or `..` redirect targets are denied;
- each simple command is matched against the allow / ask / deny tables and the path policy.

Only a *plain* script (no recognised construct, no substitution) is handed to the runner, and the runner executes that parsed `Script`, never a re-joined string, so what was classified is exactly what runs. A syntax error is a refusal.

## Consequences

- No third-party parser in the most security-sensitive path; the grammar's unit tests and the SEC-CMD penetration tests (`crates/office-sandbox/tests/security_penetration.rs`) pin its behaviour.
- Agents cannot use shell conveniences (`$HOME`, `$(…)`, `&`). The protocol envelope (prompt layer 1) says so, and every refusal tells the agent which construct to drop.
- A later need (say, globs expanded by the runner) extends this grammar and its tests rather than adopting a general shell parser.
- `security_sandboxing_resilience_specification.md` §3.1 and plan §3.2 / P1.5 still name `brush-parser` / `shlex`; this ADR supersedes that choice.
