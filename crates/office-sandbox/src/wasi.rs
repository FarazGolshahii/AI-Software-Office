//! Tier 1: the Wasmtime (WASI P2) host for `tool-fs`, `tool-ast` and `tool-git` (ADR-0023).
//!
//! - Runtime-only Wasmtime: tools are precompiled `.cwasm` (by `cargo xtask build-wasm`) and
//!   loaded with `Component::deserialize_file`. [`sandbox_config`] is shared with `xtask`, so the
//!   compile-time and run-time `Config`s are identical (fuel and epoch checks are compiled in).
//! - One pre-linked `InstancePre` per tool; a fresh `Store` per call (≈ 0.02 ms, spike S3).
//! - Per call: 64 MB `StoreLimits`, a fuel budget, an epoch deadline (a ticker thread bumps the
//!   epoch every 100 ms), and the workspace preopened as `/` — read-only unless the operation
//!   writes. Host policy ([`crate::paths::PathPolicy`]) runs before every call.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;
use wasmtime::component::{Component, Linker, ResourceTable};
use wasmtime::{Config, Engine, Store, StoreLimits, StoreLimitsBuilder, Trap};
use wasmtime_wasi::p2::bindings::sync::CommandPre;
use wasmtime_wasi::p2::pipe::{MemoryInputPipe, MemoryOutputPipe};
use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxView, WasiView};

use crate::error::{SandboxError, SandboxResult};

/// Linear memory cap per call (security spec §2.1).
pub const MEMORY_LIMIT: usize = 64 << 20;
/// Default fuel per call (security spec §2.1).
pub const BASE_FUEL: u64 = 50_000_000;
/// `tool-ast` needs more: 150 M plus 6,000 per input byte (spike S3).
pub const AST_BASE_FUEL: u64 = 150_000_000;
pub const AST_FUEL_PER_BYTE: u64 = 6_000;
/// Inputs over this size are refused by `tool-ast` (ADR-0023).
pub const AST_MAX_INPUT: u64 = 1024 * 1024;
/// Epoch tick and the default wall-clock allowance (20 ticks = 2 s).
pub const EPOCH_TICK: Duration = Duration::from_millis(100);
pub const DEADLINE_TICKS: u64 = 20;
/// Output larger than this is cut (the tools themselves truncate long reads).
const OUTPUT_LIMIT: usize = 8 << 20;

/// The one Wasmtime configuration for precompiling (`xtask`) and loading (daemon).
pub fn sandbox_config() -> Config {
    let mut config = Config::new();
    config.consume_fuel(true);
    config.epoch_interruption(true);
    config
}

/// The three tool components.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolKind {
    Fs,
    Ast,
    Git,
}

impl ToolKind {
    pub const ALL: [ToolKind; 3] = [ToolKind::Fs, ToolKind::Ast, ToolKind::Git];

    /// File stem of the component (`tool-fs` → `tool-fs.cwasm`).
    pub fn file_stem(self) -> &'static str {
        match self {
            ToolKind::Fs => "tool-fs",
            ToolKind::Ast => "tool-ast",
            ToolKind::Git => "tool-git",
        }
    }
}

/// Where precompiled tools are looked up: `OFFICE_TOOLS_DIR`, `<exe dir>/tools`, then the
/// repository's `target/tools` (where `cargo xtask build-wasm` writes them).
pub fn default_tools_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("OFFICE_TOOLS_DIR") {
        return PathBuf::from(dir);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let candidate = dir.join("tools");
        if candidate.join("tool-fs.cwasm").exists() {
            return candidate;
        }
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("target")
        .join("tools")
}

struct State {
    wasi: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
}

impl WasiView for State {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// What a tool call returned.
#[derive(Debug, Clone)]
pub struct ToolOutput {
    pub value: Value,
    pub fuel_used: u64,
    pub elapsed: Duration,
}

/// A directory the guest sees.
#[derive(Debug, Clone)]
pub struct Preopen {
    pub host: PathBuf,
    pub guest: String,
    pub writable: bool,
}

/// Loaded tool components on a shared engine.
pub struct ToolHost {
    engine: Engine,
    tools: HashMap<ToolKind, Arc<CommandPre<State>>>,
    dir: PathBuf,
    stop: Arc<std::sync::atomic::AtomicBool>,
}

impl ToolHost {
    /// Loads every `.cwasm` found in `dir`. Missing tools are reported by [`ToolHost::has`].
    pub fn load(dir: &Path) -> SandboxResult<ToolHost> {
        let engine = Engine::new(&sandbox_config())
            .map_err(|e| SandboxError::Unavailable(format!("wasmtime engine: {e}")))?;
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let ticker = engine.clone();
        let ticker_stop = stop.clone();
        std::thread::Builder::new()
            .name("office-wasm-epoch".into())
            .spawn(move || {
                while !ticker_stop.load(std::sync::atomic::Ordering::Relaxed) {
                    std::thread::sleep(EPOCH_TICK);
                    ticker.increment_epoch();
                }
            })
            .map_err(|e| SandboxError::Unavailable(e.to_string()))?;
        let mut linker = Linker::<State>::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker)
            .map_err(|e| SandboxError::Unavailable(format!("link WASI: {e}")))?;
        let mut tools = HashMap::new();
        for kind in ToolKind::ALL {
            let path = dir.join(format!("{}.cwasm", kind.file_stem()));
            if !path.exists() {
                continue;
            }
            // SAFETY: the file is produced by `cargo xtask build-wasm` with `sandbox_config()`
            // for this Wasmtime version. A mismatch fails the load with an error.
            let component =
                unsafe { Component::deserialize_file(&engine, &path) }.map_err(|e| {
                    SandboxError::Unavailable(format!(
                        "{}: {e}. Rebuild with `cargo xtask build-wasm`.",
                        path.display()
                    ))
                })?;
            let pre = linker
                .instantiate_pre(&component)
                .and_then(CommandPre::new)
                .map_err(|e| SandboxError::Unavailable(format!("{}: {e}", path.display())))?;
            tools.insert(kind, Arc::new(pre));
        }
        Ok(ToolHost {
            engine,
            tools,
            dir: dir.to_path_buf(),
            stop,
        })
    }

    pub fn has(&self, kind: ToolKind) -> bool {
        self.tools.contains_key(&kind)
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Runs one operation. `request` is the JSON the tool reads from stdin.
    pub fn call(
        &self,
        kind: ToolKind,
        request: &Value,
        preopen: Option<&Preopen>,
        fuel: u64,
        deadline_ticks: u64,
    ) -> SandboxResult<ToolOutput> {
        let pre = self.tools.get(&kind).ok_or_else(|| {
            SandboxError::Unavailable(format!(
                "{} is not built; run `cargo xtask build-wasm`",
                kind.file_stem()
            ))
        })?;
        let stdout = MemoryOutputPipe::new(OUTPUT_LIMIT);
        let stderr = MemoryOutputPipe::new(64 * 1024);
        let mut builder = WasiCtx::builder();
        builder
            .args(&[kind.file_stem()])
            .stdin(MemoryInputPipe::new(request.to_string()))
            .stdout(stdout.clone())
            .stderr(stderr.clone());
        if let Some(p) = preopen {
            let perms = if p.writable {
                FsPerms::ReadWrite
            } else {
                FsPerms::ReadOnly
            };
            builder
                .preopened_dir(&p.host, &p.guest, perms)
                .map_err(|e| SandboxError::Io(format!("preopen {}: {e}", p.host.display())))?;
        }
        let state = State {
            wasi: builder.build(),
            table: ResourceTable::new(),
            limits: StoreLimitsBuilder::new()
                .memory_size(MEMORY_LIMIT)
                .instances(4)
                .build(),
        };
        let mut store = Store::new(&self.engine, state);
        store.limiter(|s| &mut s.limits);
        store
            .set_fuel(fuel)
            .map_err(|e| SandboxError::Unavailable(e.to_string()))?;
        store.set_epoch_deadline(deadline_ticks);

        let started = Instant::now();
        let result = pre
            .instantiate(&mut store)
            .and_then(|command| command.wasi_cli_run().call_run(&mut store));
        let elapsed = started.elapsed();
        let fuel_used = fuel.saturating_sub(store.get_fuel().unwrap_or(0));
        match result {
            Ok(_) => {}
            Err(e) => {
                if let Some(trap) = e.downcast_ref::<Trap>() {
                    return Err(match trap {
                        Trap::OutOfFuel => SandboxError::Exhausted(format!(
                            "{} ran out of fuel after {fuel_used} instructions ({:.1} ms)",
                            kind.file_stem(),
                            elapsed.as_secs_f64() * 1e3
                        )),
                        Trap::Interrupt => SandboxError::Exhausted(format!(
                            "{} hit its time limit ({:.0} ms)",
                            kind.file_stem(),
                            elapsed.as_secs_f64() * 1e3
                        )),
                        other => SandboxError::Exhausted(format!(
                            "{} trapped: {other} (memory cap {} MB)",
                            kind.file_stem(),
                            MEMORY_LIMIT >> 20
                        )),
                    });
                }
                return Err(SandboxError::Tool {
                    kind: "trap".into(),
                    message: format!("{}: {e:#}", kind.file_stem()),
                });
            }
        }
        let bytes = stdout.contents();
        let value: Value = serde_json::from_slice(&bytes).map_err(|e| SandboxError::Tool {
            kind: "bad_output".into(),
            message: format!(
                "{} wrote invalid JSON ({e}); stderr: {}",
                kind.file_stem(),
                String::from_utf8_lossy(&stderr.contents())
            ),
        })?;
        Ok(ToolOutput {
            value,
            fuel_used,
            elapsed,
        })
    }
}

impl Drop for ToolHost {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

/// Fuel for a `tool-ast` call over `input_bytes` of source (spike S3).
pub fn ast_fuel(input_bytes: u64) -> u64 {
    AST_BASE_FUEL + AST_FUEL_PER_BYTE * input_bytes
}

/// Fuel for `tool-fs` and `tool-git`: the flat budget plus room proportional to the data.
pub fn io_fuel(input_bytes: u64) -> u64 {
    BASE_FUEL + 400 * input_bytes
}
