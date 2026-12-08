//! A blocking client for the daemon's control channel (`crates/office-daemon/src/control.rs`):
//! one JSON object per line each way, over a named pipe (Windows) or a Unix socket.

use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

/// Sends `{"cmd": cmd}` and returns the daemon's answer. `NotFound` or `ConnectionRefused`
/// means no daemon serves `control`.
pub fn request(control: &str, cmd: &str, timeout: Duration) -> std::io::Result<Value> {
    // A pipe read cannot time out on its own, so the exchange runs on a short-lived thread.
    let (tx, rx) = mpsc::channel();
    let control = control.to_owned();
    let cmd = cmd.to_owned();
    std::thread::Builder::new()
        .name("office-control".into())
        .spawn(move || {
            let _ = tx.send(exchange(&control, &cmd, timeout));
        })?;
    rx.recv_timeout(timeout).unwrap_or_else(|_| {
        Err(std::io::Error::new(
            ErrorKind::TimedOut,
            "the office service did not answer",
        ))
    })
}

/// True when the error says nothing is listening, as opposed to a daemon that is busy.
pub fn absent(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused)
}

fn exchange(control: &str, cmd: &str, timeout: Duration) -> std::io::Result<Value> {
    let stream = connect(control, timeout)?;
    let mut writer = stream.try_clone()?;
    let mut line = json!({ "cmd": cmd }).to_string();
    line.push('\n');
    writer.write_all(line.as_bytes())?;
    writer.flush()?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    if reply.trim().is_empty() {
        return Err(std::io::Error::new(
            ErrorKind::UnexpectedEof,
            "the office service closed the channel",
        ));
    }
    serde_json::from_str(reply.trim()).map_err(|e| std::io::Error::new(ErrorKind::InvalidData, e))
}

#[cfg(windows)]
fn connect(name: &str, timeout: Duration) -> std::io::Result<std::fs::File> {
    // Every pipe instance busy: the daemon makes a new one per client, so wait briefly.
    const ERROR_PIPE_BUSY: i32 = 231;
    let deadline = std::time::Instant::now() + timeout;
    loop {
        match std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(name)
        {
            Ok(file) => return Ok(file),
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY)
                    && std::time::Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(unix)]
fn connect(path: &str, timeout: Duration) -> std::io::Result<std::os::unix::net::UnixStream> {
    let stream = std::os::unix::net::UnixStream::connect(path)?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_write_timeout(Some(timeout))?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_listening_reads_as_absent() {
        let name = if cfg!(windows) {
            r"\\.\pipe\virtual-office-daemon-test-nobody".to_owned()
        } else {
            std::env::temp_dir()
                .join("virtual-office-test-nobody.sock")
                .display()
                .to_string()
        };
        let err = request(&name, "health", Duration::from_secs(2)).unwrap_err();
        assert!(absent(&err), "{err:?}");
    }
}
