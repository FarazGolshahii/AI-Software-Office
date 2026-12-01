# ADR-0022: Local Windows toolchain

- Status: Accepted for Phase 0, revisit before Phase 1 ends
- Date: 2026-11-30
- Refs: plan Appendix C; ADR-0001

## Context

The development machine has Rust's GNU host toolchain (`x86_64-pc-windows-gnu`) and WinLibs MinGW-w64 GCC 16.1. Visual Studio 2022 Enterprise is installed, but without the C++ workload or a Windows SDK, so the MSVC toolchain cannot link. CI and release builds use MSVC (`windows-latest`).

Three windows-gnu problems surfaced while building the Tauri client:

1. **Spaces in the path.** MinGW `windres` passes the include path unquoted, and the repository path contains spaces (`…\Virtual AI Software Office\target\…`). Resource compilation fails.
2. **Export limit.** The template's `cdylib` crate type exceeds MinGW `ld`'s 65,535-export limit.
3. **Manifests.** GNU `ld` warns ".rsrc merge failure: multiple non-default manifests".

## Decision

- Drop `staticlib` / `cdylib` from the Tauri crate; it is desktop only. This fixes 2.
- Until MSVC is installed, local builds set `CARGO_TARGET_DIR` to a path without spaces. This fixes 1.
- Recommended: add the "Desktop development with C++" workload (VC tools + Windows 11 SDK) to the existing Visual Studio, then run `rustup set default-host x86_64-pc-windows-msvc`. Local builds then match CI and releases, and 1 and 3 go away.

## Consequences

Today's local build is verified on windows-gnu. MSVC-specific behaviour (WebView2 loader linking, resource manifests, C dependencies such as bundled SQLite) is first exercised in CI until the workload is installed.

A fourth difference, found in spike S1: a GNU build loads `WebView2Loader.dll` (160 KB) from the exe's folder, where MSVC links the loader statically. An exe copied without the DLL shows a "DLL not found" system dialog instead of starting. Releases are built with MSVC and do not need the DLL. A GNU build, if one is ever shipped, must carry it next to the exe.
