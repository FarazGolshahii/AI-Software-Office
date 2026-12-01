//! S7 child process. Modes:
//! - `tree <depth> <fanout>`: spawn `fanout` children one level down, then sleep forever.
//! - `bomb`: spawn copies of itself as fast as possible, forever (fork bomb).
//! - `alloc <MB>`: allocate and touch that much memory, then exit 0.
//!
//! Children inherit the windowless console of the root (which the jail starts with
//! CREATE_NO_WINDOW), as the child processes of a real build command would. Giving each
//! child its own console would add one conhost.exe per process to the job.

use std::process::Command;

fn spawn(args: &[&str]) -> bool {
    Command::new(std::env::current_exe().expect("current exe"))
        .args(args)
        .spawn()
        .is_ok()
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let num = |i: usize| {
        args.get(i)
            .and_then(|a| a.parse::<usize>().ok())
            .unwrap_or(0)
    };
    match args.get(1).map(String::as_str) {
        Some("tree") => {
            let (depth, fanout) = (num(2), num(3));
            if depth > 0 {
                let next = (depth - 1).to_string();
                let fanout_arg = fanout.to_string();
                for _ in 0..fanout {
                    spawn(&["tree", &next, &fanout_arg]);
                }
            }
            loop {
                std::thread::park();
            }
        }
        Some("bomb") => loop {
            if !spawn(&["bomb"]) {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        },
        Some("alloc") => {
            let bytes = num(2) << 20;
            let v = vec![1u8; bytes];
            std::process::exit(if std::hint::black_box(v).len() == bytes {
                0
            } else {
                3
            });
        }
        _ => std::process::exit(2),
    }
}
