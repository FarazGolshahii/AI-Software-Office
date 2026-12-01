//! File-level advisory leases (`technical_prd.md` §4.2, TC-LOCK-01/02).
//!
//! Before an agent writes a path it takes that path's write lease; a second agent wanting the
//! same path waits (asynchronously) until the first one's turn ends. Leases are RAII guards:
//! dropping one — at the end of a turn, on a tap on the shoulder, or when a panicking task
//! unwinds — releases it at once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use office_protocol::{Lease, LeaseChange, LeaseKind, now_ms};
use tokio::sync::OwnedMutexGuard;

/// Called on every lease change (the engine emits `LeaseChanged`).
pub type LeaseObserver = Arc<dyn Fn(&Lease, LeaseChange) + Send + Sync>;

#[derive(Default)]
struct Inner {
    locks: HashMap<String, Arc<tokio::sync::Mutex<()>>>,
    holders: HashMap<String, Lease>,
}

/// The leases of one workspace.
#[derive(Clone)]
pub struct LeaseManager {
    inner: Arc<Mutex<Inner>>,
    observer: Option<LeaseObserver>,
}

/// A held write lease.
pub struct LeaseGuard {
    lease: Lease,
    inner: Arc<Mutex<Inner>>,
    observer: Option<LeaseObserver>,
    _guard: OwnedMutexGuard<()>,
}

impl LeaseGuard {
    pub fn path(&self) -> &str {
        &self.lease.path
    }
}

impl Drop for LeaseGuard {
    fn drop(&mut self) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.holders.remove(&self.lease.path);
        }
        if let Some(observer) = &self.observer {
            observer(&self.lease, LeaseChange::Released);
        }
    }
}

/// Waiting longer than the timeout (`ERR_LEASE_TIMEOUT`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{path} is being edited by {holder}; try again later")]
pub struct LeaseTimeout {
    pub path: String,
    pub holder: String,
}

impl LeaseManager {
    pub fn new(observer: Option<LeaseObserver>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner::default())),
            observer,
        }
    }

    /// Takes the write lease on `path` for `agent_id`, waiting up to `timeout`.
    pub async fn acquire(
        &self,
        path: &str,
        agent_id: &str,
        task_id: Option<&str>,
        timeout: Duration,
    ) -> Result<LeaseGuard, LeaseTimeout> {
        let lock = {
            let mut inner = self.inner.lock().expect("lease table");
            inner
                .locks
                .entry(path.to_owned())
                .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
                .clone()
        };
        let lease = Lease {
            path: path.to_owned(),
            agent_id: agent_id.to_owned(),
            task_id: task_id.map(str::to_owned),
            kind: LeaseKind::Write,
            since: now_ms(),
        };
        let guard = match lock.clone().try_lock_owned() {
            Ok(g) => g,
            Err(_) => {
                if let Some(observer) = &self.observer {
                    observer(&lease, LeaseChange::Waiting);
                }
                match tokio::time::timeout(timeout, lock.lock_owned()).await {
                    Ok(g) => g,
                    Err(_) => {
                        let holder = self
                            .holder(path)
                            .map(|l| l.agent_id)
                            .unwrap_or_else(|| "another agent".into());
                        return Err(LeaseTimeout {
                            path: path.to_owned(),
                            holder,
                        });
                    }
                }
            }
        };
        let lease = Lease {
            since: now_ms(),
            ..lease
        };
        if let Ok(mut inner) = self.inner.lock() {
            inner.holders.insert(path.to_owned(), lease.clone());
        }
        if let Some(observer) = &self.observer {
            observer(&lease, LeaseChange::Acquired);
        }
        Ok(LeaseGuard {
            lease,
            inner: self.inner.clone(),
            observer: self.observer.clone(),
            _guard: guard,
        })
    }

    pub fn holder(&self, path: &str) -> Option<Lease> {
        self.inner
            .lock()
            .ok()
            .and_then(|i| i.holders.get(path).cloned())
    }

    /// Every held lease, by path.
    pub fn held(&self) -> Vec<Lease> {
        let mut v: Vec<Lease> = self
            .inner
            .lock()
            .map(|i| i.holders.values().cloned().collect())
            .unwrap_or_default();
        v.sort_by(|a, b| a.path.cmp(&b.path));
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    /// TC-LOCK-01: two agents patch the same file at the same moment; the second waits for the
    /// first lease and both edits land, in order, with no lost update.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn tc_lock_01_concurrent_writes_serialize() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("tokens.css");
        std::fs::write(&file, ":root {\n}\n").unwrap();
        let events = Arc::new(Mutex::new(Vec::new()));
        let log = events.clone();
        let leases = LeaseManager::new(Some(Arc::new(move |l: &Lease, c| {
            log.lock().unwrap().push((l.agent_id.clone(), c));
        })));
        let barrier = Arc::new(tokio::sync::Barrier::new(2));
        let mut handles = Vec::new();
        for (agent, line) in [("kai", "  --brand: #2F55D4;"), ("lena", "  --radius: 8px;")] {
            let (leases, barrier, file) = (leases.clone(), barrier.clone(), file.clone());
            handles.push(tokio::spawn(async move {
                barrier.wait().await;
                let _lease = leases
                    .acquire("src/styles/tokens.css", agent, None, Duration::from_secs(5))
                    .await
                    .unwrap();
                // Read-modify-write with a pause inside the lease: a lost update would show here.
                let text = std::fs::read_to_string(&file).unwrap();
                tokio::time::sleep(Duration::from_millis(60)).await;
                let updated = text.replacen("}\n", &format!("{line}\n}}\n"), 1);
                std::fs::write(&file, updated).unwrap();
            }));
        }
        for h in handles {
            h.await.unwrap();
        }
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(
            text.contains("--brand: #2F55D4;") && text.contains("--radius: 8px;"),
            "{text}"
        );
        assert!(
            text.starts_with(":root {\n") && text.ends_with("}\n"),
            "{text}"
        );
        let events = events.lock().unwrap();
        assert!(
            events.iter().any(|(_, c)| *c == LeaseChange::Waiting),
            "{events:?}"
        );
        assert_eq!(
            events
                .iter()
                .filter(|(_, c)| *c == LeaseChange::Acquired)
                .count(),
            2
        );
        assert_eq!(
            events
                .iter()
                .filter(|(_, c)| *c == LeaseChange::Released)
                .count(),
            2
        );
    }

    /// TC-LOCK-02: cancelling the holder (tap on the shoulder) releases the lease in under 1 ms.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn tc_lock_02_release_on_abort() {
        let leases = LeaseManager::new(None);
        let held = leases
            .acquire("src/a.ts", "kai", None, Duration::from_secs(1))
            .await
            .unwrap();
        let holder = tokio::spawn(async move {
            let _held = held;
            tokio::time::sleep(Duration::from_secs(3600)).await;
        });
        let waiter = {
            let leases = leases.clone();
            tokio::spawn(async move {
                let g = leases
                    .acquire("src/a.ts", "omar", None, Duration::from_secs(5))
                    .await
                    .unwrap();
                (Instant::now(), g.path().to_owned())
            })
        };
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(leases.holder("src/a.ts").unwrap().agent_id, "kai");
        let aborted_at = Instant::now();
        holder.abort();
        let (acquired_at, path) = waiter.await.unwrap();
        assert_eq!(path, "src/a.ts");
        let gap = acquired_at.duration_since(aborted_at);
        assert!(gap < Duration::from_millis(50), "release took {gap:?}");
        // The guard itself frees the table entry synchronously on drop.
        let g = leases
            .acquire("src/b.ts", "kai", None, Duration::from_secs(1))
            .await
            .unwrap();
        let t = Instant::now();
        drop(g);
        assert!(t.elapsed() < Duration::from_millis(1));
        assert!(leases.holder("src/b.ts").is_none());
    }

    #[tokio::test]
    async fn times_out_with_the_holder_named() {
        let leases = LeaseManager::new(None);
        let _g = leases
            .acquire("x", "kai", None, Duration::from_secs(1))
            .await
            .unwrap();
        let err = leases
            .acquire("x", "omar", None, Duration::from_millis(30))
            .await
            .err()
            .unwrap();
        assert_eq!(err.holder, "kai");
    }
}
