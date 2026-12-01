# desktop-client

The AI Office desktop client: a Tauri v2 shell (`src-tauri/`) around a SolidJS front end (`src/`). The PixiJS v8 office floor arrives in Phase 3.

- `src/design/`: tokens (`tokens.css`), self-hosted fonts, the generated icon registry (`icons.ts`, from `cargo xtask extract-icons`), the status model (`status.ts`) and icon components.
- `src/screens/dev/Foundations.tsx`: dev gallery of the design foundations. Until the app shell lands (plan step P2.3), the window shows it.

Run `pnpm dev` for the browser at http://localhost:1420, or `pnpm tauri dev` for the desktop window. Run `pnpm test` for unit tests (Vitest + jsdom).
