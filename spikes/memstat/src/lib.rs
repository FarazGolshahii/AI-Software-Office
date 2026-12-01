//! Memory counters of the current process (Windows), shared by the spikes.

use std::mem::{size_of, zeroed};

use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

/// Working set, peak working set and private bytes, in MB.
#[derive(Clone, Copy, Debug)]
pub struct Mem {
    pub working_set: f64,
    pub peak_working_set: f64,
    pub private: f64,
}

impl std::fmt::Display for Mem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "working set {:.1} MB (peak {:.1} MB), private {:.1} MB",
            self.working_set, self.peak_working_set, self.private
        )
    }
}

pub fn now() -> Mem {
    // SAFETY: the counters struct is sized through `cb`; the pseudo-handle needs no closing.
    let c = unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS_EX = zeroed();
        c.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        K32GetProcessMemoryInfo(
            GetCurrentProcess(),
            (&raw mut c).cast::<PROCESS_MEMORY_COUNTERS>(),
            c.cb,
        );
        c
    };
    let mb = |b: usize| b as f64 / (1024.0 * 1024.0);
    Mem {
        working_set: mb(c.WorkingSetSize),
        peak_working_set: mb(c.PeakWorkingSetSize),
        private: mb(c.PrivateUsage),
    }
}
