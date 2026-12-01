//! S7: a Windows Job Object jail for Tier 3 commands (security spec §2.3, QA SEC-CMD-04).
//!
//! Cases:
//! 1. kill a 507-process tree with `TerminateJobObject`;
//! 2. the same tree dies when the job handle closes (`KILL_ON_JOB_CLOSE`);
//! 3. a fork bomb is capped by `ActiveProcessLimit` and then killed;
//! 4. a per-process memory cap refuses a large allocation;
//! 5. the tree dies when the process holding the job is itself killed (daemon crash).
//!
//! Usage: `s7-jail` runs every case; `s7-jail supervise` is the helper for case 5.

use std::mem::{size_of, zeroed};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_PROCESS_MEMORY,
    JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
    QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CreateProcessW, GetCurrentProcess, GetExitCodeProcess,
    INFINITE, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW, WaitForSingleObject,
};

const CHILD: &str = "s7-child.exe";
const DEPTH: usize = 2;
const FANOUT: usize = 22;
const TREE_SIZE: usize = 1 + FANOUT + FANOUT * FANOUT; // 507

struct Job(HANDLE);

impl Job {
    fn new(flags: u32, active_process_limit: u32, process_memory_limit: usize) -> Job {
        // SAFETY: plain Win32 calls with valid pointers to stack values.
        unsafe {
            let handle = CreateJobObjectW(null(), null());
            assert!(!handle.is_null(), "CreateJobObjectW failed");
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            info.BasicLimitInformation.LimitFlags = flags;
            info.BasicLimitInformation.ActiveProcessLimit = active_process_limit;
            info.ProcessMemoryLimit = process_memory_limit;
            let ok = SetInformationJobObject(
                handle,
                JobObjectExtendedLimitInformation,
                (&raw const info).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            assert!(ok != 0, "SetInformationJobObject failed");
            Job(handle)
        }
    }

    fn accounting(&self) -> JOBOBJECT_BASIC_ACCOUNTING_INFORMATION {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        // SAFETY: the buffer is the size we pass.
        unsafe {
            QueryInformationJobObject(
                self.0,
                JobObjectBasicAccountingInformation,
                (&raw mut info).cast(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                null_mut(),
            );
        }
        info
    }

    fn active(&self) -> u32 {
        self.accounting().ActiveProcesses
    }

    fn terminate(&self) {
        // SAFETY: valid job handle.
        unsafe { TerminateJobObject(self.0, 1) };
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: we own the handle.
        unsafe { CloseHandle(self.0) };
    }
}

/// Starts `exe args` suspended, assigns it to `job`, then resumes it, so the process
/// cannot start anything before it is jailed. Returns the process handle.
fn spawn_in_job(job: &Job, exe: &Path, args: &str) -> HANDLE {
    let mut command_line: Vec<u16> = format!("\"{}\" {args}", exe.display())
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: zeroed STARTUPINFOW / PROCESS_INFORMATION are valid; pointers outlive the call.
    unsafe {
        let mut startup: STARTUPINFOW = zeroed();
        startup.cb = size_of::<STARTUPINFOW>() as u32;
        let mut process: PROCESS_INFORMATION = zeroed();
        let ok = CreateProcessW(
            null(),
            command_line.as_mut_ptr(),
            null(),
            null(),
            0,
            CREATE_SUSPENDED | CREATE_NO_WINDOW,
            null(),
            null(),
            &startup,
            &mut process,
        );
        assert!(ok != 0, "CreateProcessW failed for {}", exe.display());
        assert!(
            AssignProcessToJobObject(job.0, process.hProcess) != 0,
            "AssignProcessToJobObject failed"
        );
        ResumeThread(process.hThread);
        CloseHandle(process.hThread);
        process.hProcess
    }
}

/// Counts running processes with this image name, system-wide.
fn count_processes(image: &str) -> usize {
    let wanted: Vec<u16> = image.encode_utf16().collect();
    let mut count = 0;
    // SAFETY: standard Toolhelp enumeration; the entry is sized via dwSize.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return usize::MAX;
        }
        let mut entry: PROCESSENTRY32W = zeroed();
        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot, &mut entry) != 0;
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(0);
            if entry.szExeFile[..len].eq_ignore_ascii_case_u16(&wanted) {
                count += 1;
            }
            more = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
    }
    count
}

trait EqIgnoreAsciiCaseU16 {
    fn eq_ignore_ascii_case_u16(&self, other: &[u16]) -> bool;
}

impl EqIgnoreAsciiCaseU16 for [u16] {
    fn eq_ignore_ascii_case_u16(&self, other: &[u16]) -> bool {
        let lower = |c: u16| if (65..=90).contains(&c) { c + 32 } else { c };
        self.len() == other.len() && self.iter().zip(other).all(|(a, b)| lower(*a) == lower(*b))
    }
}

/// Polls `condition` every millisecond until it holds or `timeout` passes.
fn wait_until(timeout: Duration, mut condition: impl FnMut() -> bool) -> Option<Duration> {
    let start = Instant::now();
    while start.elapsed() < timeout {
        if condition() {
            return Some(start.elapsed());
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    None
}

fn ms(d: Option<Duration>) -> String {
    d.map_or_else(
        || "timed out".to_owned(),
        |d| format!("{:.0} ms", d.as_secs_f64() * 1e3),
    )
}

fn exit_code(process: HANDLE) -> u32 {
    let mut code = 0;
    // SAFETY: valid process handle owned by the caller.
    unsafe {
        WaitForSingleObject(process, INFINITE);
        GetExitCodeProcess(process, &mut code);
        CloseHandle(process);
    }
    code
}

fn child_exe() -> PathBuf {
    std::env::current_exe()
        .expect("current exe")
        .with_file_name(CHILD)
}

fn tree_args() -> String {
    format!("tree {DEPTH} {FANOUT}")
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("supervise") {
        supervise();
        return;
    }
    let child = child_exe();
    let mut in_job = 0;
    // SAFETY: pseudo-handle for the current process; null job means "any job".
    unsafe { IsProcessInJob(GetCurrentProcess(), null_mut(), &mut in_job) };
    println!("this process already runs inside a job: {}", in_job != 0);
    assert_eq!(
        count_processes(CHILD),
        0,
        "leftover {CHILD} processes; kill them first"
    );

    // 1. Kill a 507-process tree with TerminateJobObject.
    let job = Job::new(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, 0, 0);
    let root = spawn_in_job(&job, &child, &tree_args());
    let up = wait_until(Duration::from_secs(180), || {
        count_processes(CHILD) >= TREE_SIZE
    });
    println!(
        "1. tree of {TREE_SIZE}: all running after {} (job counts {} processes, Toolhelp {} {CHILD})",
        ms(up),
        job.active(),
        count_processes(CHILD)
    );
    let start = Instant::now();
    job.terminate();
    let job_empty = wait_until(Duration::from_secs(10), || job.active() == 0);
    let gone = wait_until(Duration::from_secs(10), || count_processes(CHILD) == 0)
        .map(|_| start.elapsed());
    println!(
        "   TerminateJobObject: job empty after {}, no {CHILD} left after {}",
        ms(job_empty),
        ms(gone)
    );
    // SAFETY: handle from spawn_in_job.
    unsafe { CloseHandle(root) };
    drop(job);

    // 2. Closing the last job handle kills the tree (KILL_ON_JOB_CLOSE).
    let job = Job::new(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, 0, 0);
    let root = spawn_in_job(&job, &child, &tree_args());
    wait_until(Duration::from_secs(180), || {
        count_processes(CHILD) >= TREE_SIZE
    });
    // SAFETY: handle from spawn_in_job.
    unsafe { CloseHandle(root) };
    drop(job);
    let gone = wait_until(Duration::from_secs(10), || count_processes(CHILD) == 0);
    println!(
        "2. close the job handle: no {CHILD} left after {}",
        ms(gone)
    );

    // 3. Fork bomb capped at 256 active processes (like `--pids-limit=256`).
    let job = Job::new(
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        256,
        0,
    );
    let root = spawn_in_job(&job, &child, "bomb");
    std::thread::sleep(Duration::from_secs(3));
    let info = job.accounting();
    println!(
        "3. fork bomb for 3 s: job counts {} active (limit 256), {} started in total; Toolhelp {} {CHILD}",
        info.ActiveProcesses,
        info.TotalProcesses,
        count_processes(CHILD)
    );
    let start = Instant::now();
    job.terminate();
    let job_empty = wait_until(Duration::from_secs(10), || job.active() == 0);
    let gone = wait_until(Duration::from_secs(10), || count_processes(CHILD) == 0)
        .map(|_| start.elapsed());
    println!(
        "   killed: job empty after {}, no {CHILD} left after {}",
        ms(job_empty),
        ms(gone)
    );
    // SAFETY: handle from spawn_in_job.
    unsafe { CloseHandle(root) };
    drop(job);

    // 4. Per-process memory cap of 256 MB.
    let job = Job::new(
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_PROCESS_MEMORY,
        0,
        256 << 20,
    );
    let small = exit_code(spawn_in_job(&job, &child, "alloc 128"));
    let large = exit_code(spawn_in_job(&job, &child, "alloc 512"));
    println!("4. memory cap 256 MB: alloc 128 MB exits {small:#x}, alloc 512 MB exits {large:#x}");
    drop(job);

    // 5. The process that holds the job dies (daemon crash): the tree must die with it.
    let mut supervisor = std::process::Command::new(std::env::current_exe().expect("exe"))
        .arg("supervise")
        .spawn()
        .expect("spawn supervisor");
    let up = wait_until(Duration::from_secs(180), || {
        count_processes(CHILD) >= TREE_SIZE
    });
    let start = Instant::now();
    supervisor.kill().expect("kill supervisor");
    let gone = wait_until(Duration::from_secs(10), || count_processes(CHILD) == 0)
        .map(|_| start.elapsed());
    let _ = supervisor.wait();
    println!(
        "5. supervisor killed (tree up after {}): no {CHILD} left after {}",
        ms(up),
        ms(gone)
    );
}

/// Helper for case 5: hold a job with a running tree until killed.
fn supervise() {
    let job = Job::new(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, 0, 0);
    let _root = spawn_in_job(&job, &child_exe(), &tree_args());
    loop {
        std::thread::park();
    }
}
