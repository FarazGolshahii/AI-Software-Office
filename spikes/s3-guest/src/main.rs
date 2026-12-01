//! S3 guest: a WASI P2 command whose first argument picks a behaviour, so the host
//! can test each sandbox limit from the security spec §2.1.
//! Build: `cargo build --release -p s3-guest --target wasm32-wasip2`.

use std::hint::black_box;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let arg = |i: usize| args.get(i).cloned().unwrap_or_default();
    match arg(1).as_str() {
        "hello" => println!("hello from a WASI P2 component"),
        "read" => match std::fs::read_to_string(arg(2)) {
            Ok(s) => println!("read ok: {} bytes", s.len()),
            Err(e) => println!("read denied: {e}"),
        },
        "write" => match std::fs::write(arg(2), b"written by the guest") {
            Ok(()) => println!("write ok"),
            Err(e) => println!("write denied: {e}"),
        },
        // An infinite loop, as a runaway regex or parser would be: fuel must stop it.
        "spin" => {
            let mut x: u64 = 0;
            loop {
                x = black_box(x.wrapping_add(1));
            }
        }
        // Graceful path: the allocation fails and the tool can report it.
        "alloc" => {
            let bytes = arg(2).parse::<usize>().unwrap_or(0) << 20;
            let mut v: Vec<u8> = Vec::new();
            match v.try_reserve_exact(bytes) {
                Ok(()) => {
                    v.resize(bytes, 1);
                    println!("alloc ok: {} MB", bytes >> 20);
                }
                Err(e) => println!("alloc refused: {e}"),
            }
        }
        // Ungraceful path: an infallible allocation aborts the guest.
        "alloc-abort" => {
            let v = vec![1u8; arg(2).parse::<usize>().unwrap_or(0) << 20];
            println!("alloc-abort survived: {} bytes", black_box(v).len());
        }
        other => {
            eprintln!("unknown mode {other:?}");
            std::process::exit(2);
        }
    }
}
