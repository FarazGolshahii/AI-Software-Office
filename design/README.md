# Design source (read-only)

The visual spec for the app: the *Virtual AI Software Office* design canvas, exported on 2026-11-30 (canvas version `1796019677-7df9`). Do not edit these files. When the design changes, re-export the canvas and replace them.

- `canvas.json` is the canvas index: every artboard's frame, page and title.
- Each `*.dc.html` file is one artboard. The canvas runtime (`support.js`) is not included, so the files don't open standalone. Read them as source: markup with inline styles, plus a `<script type="text/x-dc">` block whose `renderVals()` holds the artboard's data and palettes.

| Page | Artboards |
|---|---|
| App screens (22) | Onboarding, Kickoff, Approval-Gate, Main, Main-Night, Desk-Inspector, Tap-Shoulder, Alerts, Kanban, Standup, Workflow, Library, Hire-Identity, Hire-Prompt, Hire-Routing, Hire-Model, Hire-Tools, Budget, Budget-Frozen, Team, Settings, Complete |
| Design system (12) | DS-Overview, DS-Color, DS-Type, DS-Layout, DS-Icons, DS-States, DS-Components, DS-Product, DS-Floor-Kit, Floor, TopBar, Office-Iso |

How the code uses them:

- `cargo xtask extract-icons` reads `DS-Icons.dc.html` as data and generates `apps/desktop-client/src/design/icons.ts`.
- `apps/desktop-client/src/design/tokens.css` and `status.ts` carry the values from DS-Color, DS-Type, DS-Layout and DS-States (`docs/implementation_plan.md`, Appendix A).
- Phase 3 ports the Office-Iso scene builders and palettes to PixiJS (`docs/implementation_plan.md` §1.5).
- Visual baselines compare each screen against its artboard at 1440 × 900 (Appendix D of the plan).
