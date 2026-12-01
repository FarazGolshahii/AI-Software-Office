//! `tracing` to `logs/daemon.log` with a redaction layer (plan P1.3, security spec §5): every
//! line passes through the same [`Redactor`] that cleans agent output, so provider keys and
//! secret-shaped strings never reach the log.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex, RwLock};

use office_sandbox::Redactor;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::MakeWriter;

/// Log files are rotated past this size.
const MAX_LOG_BYTES: u64 = 10 << 20;

#[derive(Clone)]
struct Redacting {
    file: Arc<Mutex<File>>,
    redactor: Arc<RwLock<Redactor>>,
    echo: bool,
}

/// Collects one formatted event, redacts it as a whole, then writes it.
pub struct RedactingWriter {
    target: Redacting,
    buf: Vec<u8>,
}

impl Write for RedactingWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Drop for RedactingWriter {
    fn drop(&mut self) {
        if self.buf.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(&self.buf);
        let clean = self
            .target
            .redactor
            .read()
            .map(|r| r.redact(&text))
            .unwrap_or_else(|_| text.into_owned());
        if let Ok(mut f) = self.target.file.lock() {
            let _ = f.write_all(clean.as_bytes());
        }
        if self.target.echo {
            let _ = std::io::stderr().write_all(clean.as_bytes());
        }
    }
}

impl<'a> MakeWriter<'a> for Redacting {
    type Writer = RedactingWriter;

    fn make_writer(&'a self) -> Self::Writer {
        RedactingWriter {
            target: self.clone(),
            buf: Vec::with_capacity(256),
        }
    }
}

/// Installs the global subscriber. `OFFICE_LOG` overrides the filter (`debug`, `office=trace`…).
pub fn init(
    logs: &Path,
    redactor: Arc<RwLock<Redactor>>,
    verbose: bool,
    echo: bool,
) -> std::io::Result<()> {
    std::fs::create_dir_all(logs)?;
    let path = logs.join("daemon.log");
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = std::fs::rename(&path, logs.join("daemon.log.1"));
    }
    let file = OpenOptions::new().create(true).append(true).open(&path)?;
    let filter = EnvFilter::try_from_env("OFFICE_LOG").unwrap_or_else(|_| {
        EnvFilter::new(if verbose {
            "debug,hyper=info,reqwest=info,wasmtime=info,cranelift=info"
        } else {
            "info"
        })
    });
    let writer = Redacting {
        file: Arc::new(Mutex::new(file)),
        redactor,
        echo,
    };
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_target(false)
        .with_writer(writer)
        .try_init()
        .map_err(|e| std::io::Error::other(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_never_reach_the_log_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.path().join("t.log"))
            .unwrap();
        let redactor = Arc::new(RwLock::new(Redactor::new(vec![
            "sk-or-v1-supersecretkey000000000000".to_owned(),
        ])));
        let target = Redacting {
            file: Arc::new(Mutex::new(file)),
            redactor,
            echo: false,
        };
        {
            let mut w = target.make_writer();
            writeln!(
                w,
                "calling the provider with sk-or-v1-supersecretkey000000000000 and ghp_abcdefghijklmnopqrstuvwxyz0123456789"
            )
            .unwrap();
        }
        let text = std::fs::read_to_string(dir.path().join("t.log")).unwrap();
        assert!(!text.contains("supersecretkey"), "{text}");
        assert!(
            !text.contains("ghp_abcdefghijklmnopqrstuvwxyz0123456789"),
            "{text}"
        );
        assert!(text.contains("calling the provider"));
    }
}
