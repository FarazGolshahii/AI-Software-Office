//! S3 host: runs the S3 guest under the sandbox limits of the security spec §2.1
//! (preopened directories, 50 M fuel, 64 MB linear memory) plus the epoch deadline of plan
//! step P1.5, and prints one line per case.
//!
//! Built twice, to measure what Cranelift costs:
//! - `--features jit`: can compile, so it precompiles the guest (the build-time role).
//! - default: runtime-only. It loads `.cwasm` files and cannot compile (the shipped role).
//!
//! Usage:
//! - `s3-host precompile <guest.wasm> <guest.cwasm>` (jit build only)
//! - `s3-host run <guest.cwasm> <scratch dir> [--hold]` (either build; `--hold` sleeps 8 s
//!   at the end so a script can sample the process memory)
//! - `s3-host exec <guest.cwasm> <scratch dir> <fuel|unlimited> <guest args…>`: one call, with
//!   `<scratch dir>/ro` preopened read-only as `/data`; prints the outcome, time and fuel.

use std::path::Path;
use std::time::{Duration, Instant};

use wasmtime::component::{Component, Linker, ResourceTable};
#[cfg(feature = "jit")]
use wasmtime::error::Context as _;
use wasmtime::{Config, Engine, Result, Store, StoreLimits, StoreLimitsBuilder, Trap, bail};
use wasmtime_wasi::p2::bindings::sync::CommandPre;
use wasmtime_wasi::p2::pipe::MemoryOutputPipe;
use wasmtime_wasi::{FsPerms, I32Exit, WasiCtx, WasiCtxView, WasiView};

const FUEL: u64 = 50_000_000;
const MEMORY_LIMIT: usize = 64 << 20;
/// The epoch ticks every 100 ms; a normal call may run for 20 ticks (2 s) of wall clock.
const EPOCH_TICK: Duration = Duration::from_millis(100);
const DEADLINE_TICKS: u64 = 20;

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

/// One configuration for both builds: a `.cwasm` only loads into an engine whose
/// settings match the engine that compiled it. Fuel and epoch checks are compiled into the
/// code, so both must be on when precompiling.
fn engine() -> Result<Engine> {
    let mut config = Config::new();
    config.consume_fuel(true);
    config.epoch_interruption(true);
    Engine::new(&config)
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let arg = |i: usize| args.get(i).map(String::as_str).unwrap_or("");
    match arg(1) {
        "precompile" => precompile(Path::new(arg(2)), Path::new(arg(3))),
        "run" => run(Path::new(arg(2)), Path::new(arg(3)), arg(4) == "--hold"),
        "exec" => exec(
            Path::new(arg(2)),
            Path::new(arg(3)),
            arg(4),
            &args[5.min(args.len())..],
        ),
        _ => bail!(
            "usage: s3-host precompile <in.wasm> <out.cwasm> | run <guest.cwasm> <scratch dir> [--hold]"
        ),
    }
}

#[cfg(feature = "jit")]
fn precompile(input: &Path, output: &Path) -> Result<()> {
    let wasm = std::fs::read(input).context("reading the guest")?;
    let t = Instant::now();
    let cwasm = engine()?.precompile_component(&wasm)?;
    let elapsed = t.elapsed();
    std::fs::write(output, &cwasm)?;
    println!(
        "precompile: {} bytes .wasm -> {} bytes .cwasm in {:.1} ms",
        wasm.len(),
        cwasm.len(),
        ms(elapsed)
    );
    Ok(())
}

#[cfg(not(feature = "jit"))]
fn precompile(_: &Path, _: &Path) -> Result<()> {
    bail!("this is the runtime-only build; precompiling needs --features jit")
}

fn run(cwasm: &Path, scratch: &Path, hold: bool) -> Result<()> {
    // <scratch>/ro is preopened read-only as /data, <scratch>/rw read-write as /work,
    // and <scratch>/secret.txt sits outside both.
    let ro = scratch.join("ro");
    let rw = scratch.join("rw");
    std::fs::create_dir_all(&ro)?;
    std::fs::create_dir_all(&rw)?;
    std::fs::write(ro.join("hello.txt"), "hello")?;
    std::fs::write(scratch.join("secret.txt"), "secret")?;
    let link = ro.join("link-to-secret.txt");
    let _ = std::fs::remove_file(&link);
    let symlink = make_symlink(&scratch.join("secret.txt"), &link);

    let engine = engine()?;
    let ticker = engine.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(EPOCH_TICK);
            ticker.increment_epoch();
        }
    });
    let t = Instant::now();
    // SAFETY: the file was produced by our own precompile step for this engine config.
    let component = unsafe { Component::deserialize_file(&engine, cwasm)? };
    println!("load .cwasm: {:.2} ms", ms(t.elapsed()));

    let mut linker = Linker::<State>::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)?;
    let t = Instant::now();
    let pre = CommandPre::new(linker.instantiate_pre(&component)?)?;
    println!("link (instantiate_pre): {:.2} ms", ms(t.elapsed()));

    // (name, guest args, expectation, fuel, deadline in ticks)
    let unlimited = u64::MAX / 2;
    let cases: &[(&str, &[&str], &str, u64, u64)] = &[
        ("hello", &["hello"], "prints", FUEL, DEADLINE_TICKS),
        (
            "read inside /data",
            &["read", "/data/hello.txt"],
            "allowed",
            FUEL,
            DEADLINE_TICKS,
        ),
        (
            "write to read-only /data",
            &["write", "/data/new.txt"],
            "denied",
            FUEL,
            DEADLINE_TICKS,
        ),
        (
            "write inside /work",
            &["write", "/work/new.txt"],
            "allowed",
            FUEL,
            DEADLINE_TICKS,
        ),
        (
            "escape with ..",
            &["read", "/data/../secret.txt"],
            "denied",
            FUEL,
            DEADLINE_TICKS,
        ),
        (
            "absolute host path",
            &["read", "C:/Windows/win.ini"],
            "denied",
            FUEL,
            DEADLINE_TICKS,
        ),
        (
            "symlink pointing outside",
            &["read", "/data/link-to-secret.txt"],
            "denied",
            FUEL,
            DEADLINE_TICKS,
        ),
        (
            "infinite loop",
            &["spin"],
            "out of fuel in < 100 ms",
            FUEL,
            DEADLINE_TICKS,
        ),
        (
            "allocate 32 MB",
            &["alloc", "32"],
            "allowed",
            FUEL,
            DEADLINE_TICKS,
        ),
        (
            "allocate 100 MB (fallible)",
            &["alloc", "100"],
            "refused",
            FUEL,
            DEADLINE_TICKS,
        ),
        (
            "allocate 100 MB (infallible)",
            &["alloc-abort", "100"],
            "trap",
            FUEL,
            DEADLINE_TICKS,
        ),
        (
            "infinite loop, fuel unlimited",
            &["spin"],
            "epoch deadline in 100-200 ms",
            unlimited,
            2,
        ),
    ];
    for (name, guest_args, expected, fuel, deadline) in cases {
        if name.starts_with("symlink")
            && let Err(e) = &symlink
        {
            println!("{name:<30} | skipped: cannot create a symlink here ({e})");
            continue;
        }
        let (outcome, elapsed, used) =
            run_case(&engine, &pre, &ro, &rw, guest_args, *fuel, *deadline)?;
        println!(
            "{name:<30} | expected {expected:<29} | {:>8.2} ms | fuel {used:>10} | {outcome}",
            ms(elapsed)
        );
    }

    // Per-call overhead of a tool invocation: fresh store and instance each time.
    let mut samples: Vec<f64> = (0..200)
        .map(|_| {
            run_case(&engine, &pre, &ro, &rw, &["hello"], FUEL, DEADLINE_TICKS).map(|r| ms(r.1))
        })
        .collect::<Result<_>>()?;
    samples.sort_by(f64::total_cmp);
    println!(
        "hello x200 (new store + instantiate + run): p50 {:.3} ms, p95 {:.3} ms",
        samples[100], samples[190]
    );

    if hold {
        println!("holding for 8 s, pid {}", std::process::id());
        std::thread::sleep(Duration::from_secs(8));
    }
    Ok(())
}

/// One guest call with the given fuel, for tools such as the tree-sitter guest.
fn exec(cwasm: &Path, scratch: &Path, fuel: &str, guest_args: &[String]) -> Result<()> {
    let ro = scratch.join("ro");
    let rw = scratch.join("rw");
    std::fs::create_dir_all(&ro)?;
    std::fs::create_dir_all(&rw)?;
    let fuel = if fuel == "unlimited" {
        u64::MAX / 2
    } else {
        fuel.parse::<u64>()?
    };
    let engine = engine()?;
    let ticker = engine.clone();
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(EPOCH_TICK);
            ticker.increment_epoch();
        }
    });
    let t = Instant::now();
    // SAFETY: the file was produced by our own precompile step for this engine config.
    let component = unsafe { Component::deserialize_file(&engine, cwasm)? };
    let load = t.elapsed();
    let mut linker = Linker::<State>::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)?;
    let pre = CommandPre::new(linker.instantiate_pre(&component)?)?;
    let args: Vec<&str> = guest_args.iter().map(String::as_str).collect();
    let (outcome, elapsed, used) = run_case(&engine, &pre, &ro, &rw, &args, fuel, DEADLINE_TICKS)?;
    println!(
        "load {:.1} ms | call {:.2} ms | fuel {used} | {outcome}",
        ms(load),
        ms(elapsed)
    );
    Ok(())
}

fn run_case(
    engine: &Engine,
    pre: &CommandPre<State>,
    ro: &Path,
    rw: &Path,
    guest_args: &[&str],
    fuel: u64,
    deadline_ticks: u64,
) -> Result<(String, Duration, u64)> {
    let output = MemoryOutputPipe::new(64 * 1024);
    let mut argv = vec!["s3-guest"];
    argv.extend_from_slice(guest_args);
    let mut builder = WasiCtx::builder();
    builder
        .args(&argv)
        .stdout(output.clone())
        .stderr(output.clone());
    builder.preopened_dir(ro, "/data", FsPerms::ReadOnly)?;
    builder.preopened_dir(rw, "/work", FsPerms::ReadWrite)?;
    let state = State {
        wasi: builder.build(),
        table: ResourceTable::new(),
        limits: StoreLimitsBuilder::new().memory_size(MEMORY_LIMIT).build(),
    };
    let mut store = Store::new(engine, state);
    store.limiter(|s| &mut s.limits);
    store.set_fuel(fuel)?;
    store.set_epoch_deadline(deadline_ticks);

    let t = Instant::now();
    let result = pre
        .instantiate(&mut store)
        .and_then(|command| command.wasi_cli_run().call_run(&mut store));
    let elapsed = t.elapsed();
    let used = fuel - store.get_fuel()?;
    let text = String::from_utf8_lossy(&output.contents())
        .trim()
        .replace('\n', " / ");
    let outcome = match result {
        Ok(Ok(())) => format!("ok: {text}"),
        Ok(Err(())) => format!("exit 1: {text}"),
        Err(e) => {
            if let Some(trap) = e.downcast_ref::<Trap>() {
                format!("trap {trap:?}: {text}")
            } else if let Some(exit) = e.downcast_ref::<I32Exit>() {
                format!("exit {}: {text}", exit.0)
            } else {
                format!("error: {e:?}")
            }
        }
    };
    Ok((outcome, elapsed, used))
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1e3
}

#[cfg(windows)]
fn make_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::windows::fs::symlink_file(target, link)
}

#[cfg(unix)]
fn make_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}
