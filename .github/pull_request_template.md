## Summary

<!-- What does this change do, and why? Link the issue it resolves, for example "Closes #<number>". -->

## How it was tested

<!-- Commands, scenarios and platforms (Windows, macOS) you ran. -->

## Checklist

- [ ] `cargo fmt --all --check` and `cargo clippy --workspace --all-targets -- -D warnings` pass
- [ ] `cargo test --workspace` passes, with tests added or updated for this change
- [ ] `pnpm typecheck` and `pnpm test` pass (client changes)
- [ ] Generated files are regenerated, not edited by hand (`cargo xtask gen-ts`, `cargo xtask extract-icons`)
- [ ] A new or changed architecture decision has an ADR in `docs/adr/`
- [ ] Docs, the plan's Progress section and `docs/budget-ledger.md` are updated where affected
- [ ] No secrets, keys or personal data in code, fixtures or logs
