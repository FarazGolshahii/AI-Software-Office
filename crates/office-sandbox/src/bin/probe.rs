//! `office-sandbox-probe`: a misbehaving program for the sandbox penetration tests
//! (QA plan SEC-CMD-02 … 04). Not shipped.
//!
//! - `env`: print the environment, one `KEY=value` per line.
//! - `secret`: write a synthetic API key to stderr.
//! - `fork <n>`: start `n` children that sleep, as fast as possible, then wait.
//! - `alloc <mb>`: allocate and touch `mb` megabytes.
//! - `sleep <s>`: sleep.
//! - `echo <text…>`: print the arguments.
//! - `write <path> <text>`: write a file (relative to the working directory).

use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |i: usize| args.get(i).cloned().unwrap_or_default();
    match arg(1).as_str() {
        "env" => {
            let mut vars: Vec<(String, String)> = std::env::vars().collect();
            vars.sort();
            for (k, v) in vars {
                println!("{k}={v}");
            }
        }
        "secret" => {
            eprintln!(
                "error: upstream said key sk-proj-1234567890abcdef1234567890abcdef is invalid"
            );
            println!("done");
        }
        "fork" => {
            let n: usize = arg(2).parse().unwrap_or(500);
            let exe = std::env::current_exe().expect("own path");
            let mut children = Vec::new();
            let mut failed = 0;
            for _ in 0..n {
                match std::process::Command::new(&exe)
                    .args(["sleep", "60"])
                    .spawn()
                {
                    Ok(c) => children.push(c),
                    Err(_) => {
                        failed += 1;
                        std::thread::sleep(Duration::from_millis(5));
                    }
                }
            }
            println!("started {} children, {failed} refused", children.len());
            std::thread::sleep(Duration::from_secs(60));
        }
        "alloc" => {
            let mb: usize = arg(2).parse().unwrap_or(4096);
            let mut blocks: Vec<Vec<u8>> = Vec::new();
            for i in 0..mb {
                let mut block = Vec::new();
                if block.try_reserve_exact(1 << 20).is_err() {
                    eprintln!("allocation refused after {i} MB");
                    std::process::exit(3);
                }
                block.resize(1 << 20, 1u8);
                blocks.push(block);
            }
            println!("allocated {mb} MB");
        }
        "sleep" => std::thread::sleep(Duration::from_secs(arg(2).parse().unwrap_or(1))),
        "echo" => println!("{}", args[2..].join(" ")),
        "write" => {
            std::fs::write(arg(2), arg(3)).expect("write");
            println!("wrote {}", arg(2));
        }
        "exit" => std::process::exit(arg(2).parse().unwrap_or(1)),
        other => {
            eprintln!("unknown probe mode {other:?}");
            std::process::exit(2);
        }
    }
}
