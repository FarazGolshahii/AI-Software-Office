//! Tier 3: approved shell commands as restricted host processes (security spec §2.3,
//! ADR-0026, plan P1.5).
//!
//! - No shell: the parsed plan runs directly (lists, pipelines, file redirections).
//! - Scrubbed environment with an isolated home ([`crate::env`]); working directory = workspace.
//! - Windows: every process starts **suspended**, joins a Job Object (`KILL_ON_JOB_CLOSE`,
//!   `ActiveProcessLimit = 256`, a job memory cap), then resumes — so nothing it spawns can
//!   escape the jail. macOS / Linux: a new process group, killed with `killpg(SIGKILL)`, plus a
//!   1 s watchdog on the group's process count and resident memory.
//! - A wall-clock timeout (120 s by default), cancellation (tap on the shoulder, pause), and a
//!   `max_build_runners` semaphore (2) around everything.
//! - Output is captured, size-limited and redacted before anyone sees it.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use office_protocol::SandboxTier;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

use crate::error::{SandboxError, SandboxResult};
use crate::redact::Redactor;
use crate::shell::{Connector, Pipeline, Redirect, Script};

/// Limits for one command line.
#[derive(Debug, Clone)]
pub struct RunnerConfig {
    pub max_runners: usize,
    pub timeout: Duration,
    /// Memory for the whole process tree (the container profile's 1 GB).
    pub memory_limit_mb: u64,
    /// Live processes at once (the container profile's `--pids-limit 256`).
    pub max_processes: u32,
    /// Bytes of each output stream kept (head and tail).
    pub output_limit: usize,
}

impl Default for RunnerConfig {
    fn default() -> Self {
        Self {
            max_runners: 2,
            timeout: Duration::from_secs(120),
            memory_limit_mb: 1024,
            max_processes: 256,
            output_limit: 64 * 1024,
        }
    }
}

/// One approved command line to run.
#[derive(Debug, Clone)]
pub struct RunSpec {
    pub script: Script,
    /// The workspace (integration worktree).
    pub cwd: PathBuf,
    /// The scrubbed environment ([`crate::env::scrubbed_env`]).
    pub env: Vec<(String, String)>,
    /// Overrides the configured timeout.
    pub timeout: Option<Duration>,
}

/// What happened.
#[derive(Debug, Clone, PartialEq)]
pub struct RunOutput {
    /// Exit code of the last pipeline that ran; `None` when killed.
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
    /// Why the tree was killed (timeout, cancelled, memory, process limit).
    pub killed: Option<String>,
    pub duration_ms: u64,
    /// Most processes alive at once, as far as the jail could tell.
    pub peak_processes: u32,
    pub tier: SandboxTier,
}

impl RunOutput {
    pub fn success(&self) -> bool {
        self.exit_code == Some(0)
    }
}

/// Runs commands under the Tier 3 jail.
pub struct ProcessRunner {
    config: Mutex<RunnerConfig>,
    permits: Arc<Semaphore>,
    max_permits: std::sync::atomic::AtomicUsize,
    busy: Arc<std::sync::atomic::AtomicU32>,
    redactor: Arc<std::sync::RwLock<Redactor>>,
}

impl ProcessRunner {
    pub fn new(config: RunnerConfig, redactor: Arc<std::sync::RwLock<Redactor>>) -> Arc<Self> {
        let permits = Arc::new(Semaphore::new(config.max_runners.max(1)));
        Arc::new(Self {
            max_permits: std::sync::atomic::AtomicUsize::new(config.max_runners.max(1)),
            config: Mutex::new(config),
            permits,
            busy: Arc::new(std::sync::atomic::AtomicU32::new(0)),
            redactor,
        })
    }

    /// Runners in use now (`SandboxStatus`).
    pub fn busy(&self) -> u32 {
        self.busy.load(Ordering::Relaxed)
    }

    pub fn max_runners(&self) -> u32 {
        self.max_permits.load(Ordering::Relaxed) as u32
    }

    /// Applies new limits (Settings → concurrency, sandbox).
    pub fn reconfigure(&self, config: RunnerConfig) {
        let old = self
            .max_permits
            .swap(config.max_runners.max(1), Ordering::Relaxed);
        let new = config.max_runners.max(1);
        if new > old {
            self.permits.add_permits(new - old);
        } else if new < old {
            let permits = self.permits.clone();
            let shrink = (old - new) as u32;
            tokio::spawn(async move {
                if let Ok(p) = permits.acquire_many(shrink).await {
                    p.forget();
                }
            });
        }
        if let Ok(mut c) = self.config.lock() {
            *c = config;
        }
    }

    /// Runs `spec`, waiting for a free runner first. Cancelling kills the whole tree.
    pub async fn run(&self, spec: RunSpec, cancel: CancellationToken) -> SandboxResult<RunOutput> {
        let _permit = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(SandboxError::Cancelled),
            p = self.permits.clone().acquire_owned() => p.map_err(|_| SandboxError::Cancelled)?,
        };
        let config = self.config.lock().map(|c| c.clone()).unwrap_or_default();
        let redactor = self.redactor.read().map(|r| r.clone()).unwrap_or_default();
        let stop = Arc::new(AtomicBool::new(false));
        let busy = self.busy.clone();
        busy.fetch_add(1, Ordering::Relaxed);
        let worker_stop = stop.clone();
        let mut handle = tokio::task::spawn_blocking(move || execute(spec, &config, &worker_stop));
        let result = tokio::select! {
            r = &mut handle => r,
            _ = cancel.cancelled() => {
                stop.store(true, Ordering::Relaxed);
                handle.await
            }
        };
        busy.fetch_sub(1, Ordering::Relaxed);
        let mut output = result.map_err(|e| SandboxError::Io(format!("runner thread: {e}")))??;
        output.stdout = redactor.redact(&output.stdout);
        output.stderr = redactor.redact(&output.stderr);
        if cancel.is_cancelled() && output.killed.is_some() {
            return Err(SandboxError::Cancelled);
        }
        Ok(output)
    }
}

/// Bounded capture: keeps the head and the tail of a stream.
#[derive(Default)]
struct Capture {
    head: Vec<u8>,
    tail: std::collections::VecDeque<u8>,
    dropped: usize,
    limit: usize,
}

impl Capture {
    fn new(limit: usize) -> Self {
        Self {
            limit,
            ..Self::default()
        }
    }

    fn push(&mut self, bytes: &[u8]) {
        let head_limit = self.limit / 4;
        let tail_limit = self.limit - head_limit;
        let mut rest = bytes;
        if self.head.len() < head_limit {
            let take = rest.len().min(head_limit - self.head.len());
            self.head.extend_from_slice(&rest[..take]);
            rest = &rest[take..];
        }
        for &b in rest {
            if self.tail.len() == tail_limit {
                self.tail.pop_front();
                self.dropped += 1;
            }
            self.tail.push_back(b);
        }
    }

    fn text(&self) -> String {
        let mut out = String::from_utf8_lossy(&self.head).into_owned();
        if self.dropped > 0 {
            out.push_str(&format!("\n… [{} bytes omitted] …\n", self.dropped));
        }
        let tail: Vec<u8> = self.tail.iter().copied().collect();
        out.push_str(&String::from_utf8_lossy(&tail));
        out
    }
}

fn spawn_reader(
    reader: std::io::PipeReader,
    sink: Arc<Mutex<Capture>>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut reader = reader;
        let mut buf = [0u8; 8192];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if let Ok(mut c) = sink.lock() {
                        c.push(&buf[..n]);
                    }
                }
            }
        }
    })
}

/// Looks a program up on `PATH` (and `PATHEXT` on Windows), or relative to `cwd`.
pub fn resolve_program(program: &str, env: &[(String, String)], cwd: &Path) -> Option<PathBuf> {
    let get = |name: &str| {
        env.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    };
    let exts: Vec<String> = if cfg!(windows) {
        get("PATHEXT")
            .unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".to_owned())
            .split(';')
            .filter(|e| !e.is_empty())
            .map(|e| e.to_ascii_lowercase())
            .collect()
    } else {
        Vec::new()
    };
    let candidates = |base: PathBuf| -> Option<PathBuf> {
        if base.is_file() && (!cfg!(windows) || base.extension().is_some()) {
            return Some(base);
        }
        for ext in &exts {
            let mut with = base.clone().into_os_string();
            with.push(ext);
            let p = PathBuf::from(with);
            if p.is_file() {
                return Some(p);
            }
        }
        None
    };
    if program.contains('/') || program.contains('\\') {
        let p = Path::new(program);
        let base = if p.is_absolute() {
            p.to_path_buf()
        } else {
            cwd.join(p)
        };
        return candidates(base);
    }
    let path = get("PATH")?;
    std::env::split_paths(&path).find_map(|dir| candidates(dir.join(program)))
}

struct Running {
    children: Vec<Child>,
}

fn open_redirect_target(cwd: &Path, target: &str, append: bool) -> std::io::Result<std::fs::File> {
    if matches!(target, "/dev/null" | "NUL" | "nul") {
        return if cfg!(windows) {
            std::fs::OpenOptions::new().write(true).open("NUL")
        } else {
            std::fs::OpenOptions::new().write(true).open("/dev/null")
        };
    }
    let path = cwd.join(target.trim_start_matches('/'));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(path)
}

enum Out {
    Pipe(std::io::PipeWriter),
    File(std::fs::File),
}

impl Out {
    fn stdio(&self) -> std::io::Result<Stdio> {
        Ok(match self {
            Out::Pipe(w) => Stdio::from(w.try_clone()?),
            Out::File(f) => Stdio::from(f.try_clone()?),
        })
    }
}

/// Spawns one pipeline inside the jail. Returns the children (last one decides the status).
fn spawn_pipeline(
    pipeline: &Pipeline,
    spec: &RunSpec,
    jail: &jail::Jail,
    stdout_sink: &std::io::PipeWriter,
    stderr_sink: &std::io::PipeWriter,
    errors: &mut Vec<String>,
) -> std::io::Result<Running> {
    let mut children = Vec::new();
    let mut previous_reader: Option<std::io::PipeReader> = None;
    let count = pipeline.commands.len();
    for (i, cmd) in pipeline.commands.iter().enumerate() {
        let Some(program) = cmd.program() else {
            continue;
        };
        let Some(resolved) = resolve_program(program, &spec.env, &spec.cwd) else {
            errors.push(format!("command not found: {program}"));
            previous_reader = None;
            continue;
        };
        // Where stdout goes: a file, the next process, or the capture.
        let mut next_reader = None;
        let mut stdout: Out = if i + 1 < count {
            let (r, w) = std::io::pipe()?;
            next_reader = Some(r);
            Out::Pipe(w)
        } else {
            Out::Pipe(stdout_sink.try_clone()?)
        };
        let mut stderr: Out = Out::Pipe(stderr_sink.try_clone()?);
        let mut stdin = Stdio::null();
        if let Some(r) = previous_reader.take() {
            stdin = Stdio::from(r);
        }
        let mut dup_err_to_out = false;
        for r in &cmd.redirects {
            match r {
                Redirect::Write {
                    fd: 1,
                    target,
                    append,
                } => stdout = Out::File(open_redirect_target(&spec.cwd, &target.text, *append)?),
                Redirect::Write {
                    fd: 2,
                    target,
                    append,
                } => stderr = Out::File(open_redirect_target(&spec.cwd, &target.text, *append)?),
                Redirect::Write { .. } => {}
                Redirect::WriteBoth { target, append } => {
                    let f = open_redirect_target(&spec.cwd, &target.text, *append)?;
                    stderr = Out::File(f.try_clone()?);
                    stdout = Out::File(f);
                }
                Redirect::Read { fd: 0, target } => {
                    stdin = Stdio::from(std::fs::File::open(
                        spec.cwd.join(target.text.trim_start_matches('/')),
                    )?);
                }
                Redirect::Read { .. } => {}
                Redirect::Dup { fd: 2, to: 1 } => dup_err_to_out = true,
                Redirect::Dup { fd: 1, to: 2 } => {
                    stdout = match &stderr {
                        Out::Pipe(w) => Out::Pipe(w.try_clone()?),
                        Out::File(f) => Out::File(f.try_clone()?),
                    }
                }
                Redirect::Dup { .. } => {}
            }
        }
        let mut command = Command::new(&resolved);
        command
            .args(cmd.args())
            .current_dir(&spec.cwd)
            .env_clear()
            .envs(spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
            .envs(
                cmd.assignments
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.text.as_str())),
            )
            .stdin(stdin)
            .stdout(stdout.stdio()?)
            .stderr(if dup_err_to_out {
                stdout.stdio()?
            } else {
                stderr.stdio()?
            });
        jail.prepare(&mut command);
        let child = command.spawn()?;
        jail.adopt(&child)?;
        children.push(child);
        // Drop our copies of the write ends so readers see EOF when the children exit.
        drop(stdout);
        drop(stderr);
        previous_reader = next_reader;
    }
    Ok(Running { children })
}

fn execute(spec: RunSpec, config: &RunnerConfig, stop: &AtomicBool) -> SandboxResult<RunOutput> {
    let started = Instant::now();
    let timeout = spec.timeout.unwrap_or(config.timeout);
    let jail = jail::Jail::new(config.max_processes, config.memory_limit_mb << 20)
        .map_err(|e| SandboxError::Io(format!("cannot create the process jail: {e}")))?;
    let (out_reader, out_writer) = std::io::pipe()?;
    let (err_reader, err_writer) = std::io::pipe()?;
    let stdout_capture = Arc::new(Mutex::new(Capture::new(config.output_limit)));
    let stderr_capture = Arc::new(Mutex::new(Capture::new(config.output_limit)));
    let out_thread = spawn_reader(out_reader, stdout_capture.clone());
    let err_thread = spawn_reader(err_reader, stderr_capture.clone());

    let mut last_status: Option<i32> = Some(0);
    let mut killed: Option<String> = None;
    let mut timed_out = false;
    let mut peak = 0u32;
    let mut errors = Vec::new();
    let mut previous = Connector::Seq;
    for item in &spec.script.items {
        let run_it = match previous {
            Connector::And => last_status == Some(0),
            Connector::Or => last_status != Some(0),
            Connector::Seq | Connector::End => true,
        };
        previous = item.next;
        if !run_it {
            continue;
        }
        let before = errors.len();
        let mut running = match spawn_pipeline(
            &item.pipeline,
            &spec,
            &jail,
            &out_writer,
            &err_writer,
            &mut errors,
        ) {
            Ok(r) => r,
            Err(e) => {
                errors.push(format!(
                    "cannot start `{}`: {e}",
                    pipeline_text(&item.pipeline)
                ));
                last_status = Some(127);
                continue;
            }
        };
        if running.children.is_empty() {
            last_status = Some(if errors.len() > before { 127 } else { 0 });
            continue;
        }
        // Wait, watching the clock, the stop flag and the jail's counters.
        let mut last_watch = Instant::now();
        loop {
            let mut all_done = true;
            for child in running.children.iter_mut() {
                match child.try_wait() {
                    Ok(Some(_)) => {}
                    Ok(None) => all_done = false,
                    Err(_) => {}
                }
            }
            if all_done {
                break;
            }
            if stop.load(Ordering::Relaxed) {
                killed = Some("cancelled".into());
            } else if started.elapsed() >= timeout {
                timed_out = true;
                killed = Some(format!("timed out after {} s", timeout.as_secs()));
            } else if last_watch.elapsed() >= Duration::from_secs(1) {
                last_watch = Instant::now();
                let stats = jail.stats();
                peak = peak.max(stats.processes);
                if stats.memory_bytes > (config.memory_limit_mb << 20) {
                    killed = Some(format!(
                        "used more than {} MB of memory",
                        config.memory_limit_mb
                    ));
                } else if stats.processes > config.max_processes {
                    killed = Some(format!(
                        "started more than {} processes",
                        config.max_processes
                    ));
                }
            }
            if killed.is_some() {
                jail.kill();
                for child in running.children.iter_mut() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        peak = peak
            .max(jail.stats().processes)
            .max(running.children.len() as u32);
        if killed.is_some() {
            last_status = None;
            break;
        }
        let last = running.children.last_mut().expect("non-empty");
        last_status = last.wait().ok().and_then(|s| s.code());
        for child in running.children.iter_mut() {
            let _ = child.wait();
        }
    }
    // Nothing outlives the command: background leftovers die with the jail.
    peak = peak.max(jail.stats().processes);
    jail.kill();
    drop(jail);
    drop(out_writer);
    drop(err_writer);
    let _ = out_thread.join();
    let _ = err_thread.join();
    let stdout = stdout_capture.lock().map(|c| c.text()).unwrap_or_default();
    let mut stderr = stderr_capture.lock().map(|c| c.text()).unwrap_or_default();
    for e in errors {
        if !stderr.is_empty() && !stderr.ends_with('\n') {
            stderr.push('\n');
        }
        stderr.push_str(&e);
        stderr.push('\n');
    }
    if let Some(reason) = &killed {
        stderr.push_str(&format!("[office sandbox] process tree killed: {reason}\n"));
    }
    Ok(RunOutput {
        exit_code: last_status,
        stdout,
        stderr,
        timed_out,
        killed,
        duration_ms: started.elapsed().as_millis() as u64,
        peak_processes: peak,
        tier: SandboxTier::Process,
    })
}

fn pipeline_text(p: &Pipeline) -> String {
    p.commands
        .iter()
        .map(crate::policy::display_command)
        .collect::<Vec<_>>()
        .join(" | ")
}

/// Process counts and memory of a jail.
#[derive(Debug, Clone, Copy, Default)]
pub struct JailStats {
    pub processes: u32,
    pub memory_bytes: u64,
}

#[cfg(windows)]
mod jail {
    //! Windows Job Object jail (spike S7, ADR-0026).
    use std::mem::{size_of, zeroed};
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION, JOB_OBJECT_LIMIT_JOB_MEMORY,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
        JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
        TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
    };

    use super::JailStats;

    pub struct Jail {
        job: HANDLE,
    }

    // SAFETY: a job handle is a kernel object handle; the Job APIs are thread-safe.
    unsafe impl Send for Jail {}
    // SAFETY: as above; the handle is only used through thread-safe Win32 calls.
    unsafe impl Sync for Jail {}

    impl Jail {
        pub fn new(max_processes: u32, memory_bytes: u64) -> std::io::Result<Jail> {
            // SAFETY: plain Win32 calls with pointers to live stack values.
            unsafe {
                let job = CreateJobObjectW(null(), null());
                if job.is_null() {
                    return Err(std::io::Error::last_os_error());
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                    | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                    | JOB_OBJECT_LIMIT_JOB_MEMORY
                    | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
                info.BasicLimitInformation.ActiveProcessLimit = max_processes.max(1);
                info.JobMemoryLimit = memory_bytes as usize;
                let ok = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    let e = std::io::Error::last_os_error();
                    CloseHandle(job);
                    return Err(e);
                }
                Ok(Jail { job })
            }
        }

        /// Start suspended and without a console window (only our direct children get the
        /// flag; their children inherit the windowless console, ADR-0026).
        pub fn prepare(&self, command: &mut Command) {
            command.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
        }

        /// Assign to the job, then resume: nothing runs outside the jail.
        pub fn adopt(&self, child: &Child) -> std::io::Result<()> {
            // SAFETY: the child's process handle is valid while `child` lives.
            let assigned =
                unsafe { AssignProcessToJobObject(self.job, child.as_raw_handle() as HANDLE) };
            if assigned == 0 {
                let e = std::io::Error::last_os_error();
                // SAFETY: terminating our own suspended child.
                unsafe {
                    windows_sys::Win32::System::Threading::TerminateProcess(
                        child.as_raw_handle() as HANDLE,
                        1,
                    )
                };
                return Err(e);
            }
            resume_process(child.id())
        }

        pub fn kill(&self) {
            // SAFETY: valid job handle.
            unsafe { TerminateJobObject(self.job, 1) };
        }

        pub fn stats(&self) -> JailStats {
            // SAFETY: the buffers are the sizes we pass.
            unsafe {
                let mut basic: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = zeroed();
                QueryInformationJobObject(
                    self.job,
                    JobObjectBasicAccountingInformation,
                    (&raw mut basic).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    null_mut(),
                );
                let mut ext: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
                QueryInformationJobObject(
                    self.job,
                    JobObjectExtendedLimitInformation,
                    (&raw mut ext).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                    null_mut(),
                );
                // Windows enforces the job memory cap itself (allocations fail past it), so the
                // peak never exceeds the limit; it is reported for the record only.
                JailStats {
                    processes: basic.ActiveProcesses,
                    memory_bytes: ext.PeakJobMemoryUsed as u64,
                }
            }
        }
    }

    impl Drop for Jail {
        fn drop(&mut self) {
            // SAFETY: we own the handle; KILL_ON_JOB_CLOSE takes any leftover tree down.
            unsafe { CloseHandle(self.job) };
        }
    }

    /// Resumes the (single, suspended) main thread of `pid`.
    fn resume_process(pid: u32) -> std::io::Result<()> {
        // SAFETY: standard Toolhelp thread enumeration; the entry is sized via dwSize.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snapshot == INVALID_HANDLE_VALUE {
                return Err(std::io::Error::last_os_error());
            }
            let mut entry: THREADENTRY32 = zeroed();
            entry.dwSize = size_of::<THREADENTRY32>() as u32;
            let mut resumed = false;
            let mut more = Thread32First(snapshot, &mut entry) != 0;
            while more {
                if entry.th32OwnerProcessID == pid {
                    let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                    if !thread.is_null() {
                        ResumeThread(thread);
                        CloseHandle(thread);
                        resumed = true;
                    }
                }
                more = Thread32Next(snapshot, &mut entry) != 0;
            }
            CloseHandle(snapshot);
            if resumed {
                Ok(())
            } else {
                Err(std::io::Error::other(format!(
                    "no thread to resume for process {pid}"
                )))
            }
        }
    }
}

#[cfg(unix)]
mod jail {
    //! Unix jail: one process group per command plus a watchdog (ADR-0026, macOS half).
    use std::os::unix::process::CommandExt;
    use std::process::{Child, Command};
    use std::sync::Mutex;

    use super::JailStats;

    pub struct Jail {
        groups: Mutex<Vec<i32>>,
    }

    impl Jail {
        pub fn new(_max_processes: u32, _memory_bytes: u64) -> std::io::Result<Jail> {
            Ok(Jail {
                groups: Mutex::new(Vec::new()),
            })
        }

        pub fn prepare(&self, command: &mut Command) {
            command.process_group(0);
        }

        pub fn adopt(&self, child: &Child) -> std::io::Result<()> {
            if let Ok(mut g) = self.groups.lock() {
                g.push(child.id() as i32);
            }
            Ok(())
        }

        pub fn kill(&self) {
            if let Ok(groups) = self.groups.lock() {
                for &pgid in groups.iter() {
                    // SAFETY: signalling a process group we created.
                    unsafe { libc::killpg(pgid, libc::SIGKILL) };
                }
            }
        }

        pub fn stats(&self) -> JailStats {
            use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
            let groups = self.groups.lock().map(|g| g.clone()).unwrap_or_default();
            if groups.is_empty() {
                return JailStats::default();
            }
            let mut system = System::new();
            system.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing().with_memory(),
            );
            let mut stats = JailStats::default();
            for (pid, process) in system.processes() {
                // SAFETY: getpgid only reads the target's process group.
                let pgid = unsafe { libc::getpgid(pid.as_u32() as i32) };
                if groups.contains(&pgid) {
                    stats.processes += 1;
                    stats.memory_bytes += process.memory();
                }
            }
            stats
        }
    }

    impl Drop for Jail {
        fn drop(&mut self) {
            self.kill();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_keeps_head_and_tail() {
        let mut c = Capture::new(40);
        c.push(&[b'a'; 10]);
        c.push(&[b'b'; 100]);
        c.push(b"END");
        let text = c.text();
        assert!(text.starts_with("aaaaaaaaaa"));
        assert!(text.contains("bytes omitted"));
        assert!(text.ends_with("END"));
    }

    #[test]
    fn resolves_programs_on_path() {
        let path = std::env::var("PATH").unwrap_or_default();
        let env = vec![
            ("PATH".to_owned(), path),
            ("PATHEXT".to_owned(), ".COM;.EXE;.BAT;.CMD".to_owned()),
        ];
        let cargo = resolve_program("cargo", &env, Path::new("."));
        assert!(cargo.is_some(), "cargo is on PATH for the test run");
        assert!(resolve_program("definitely-not-a-program-xyz", &env, Path::new(".")).is_none());
    }
}
