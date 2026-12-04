// Runtime sampling is shared by standalone load tools and integration tests.
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct BenchmarkRuntimeSnapshot {
    pub sampled_at_unix_secs: u64,
    pub elapsed_ms: u64,
    pub system_cpu_usage_basis_points: u64,
    pub process_cpu_usage_basis_points: u64,
    pub memory_total_bytes: u64,
    pub memory_used_bytes: u64,
    pub memory_available_bytes: u64,
    pub memory_used_basis_points: u64,
    pub process_memory_bytes: u64,
    pub process_virtual_memory_bytes: u64,
    pub process_memory_basis_points: u64,
    pub fd_open_count: u64,
    pub fd_limit: u64,
}

pub struct BenchmarkRuntimeSampler {
    started_at: Instant,
}

impl BenchmarkRuntimeSampler {
    pub fn new() -> Self {
        Self {
            started_at: Instant::now(),
        }
    }

    pub fn snapshot(&mut self) -> BenchmarkRuntimeSnapshot {
        BenchmarkRuntimeSnapshot {
            sampled_at_unix_secs: current_unix_secs(),
            elapsed_ms: self.started_at.elapsed().as_millis() as u64,
            system_cpu_usage_basis_points: 0,
            process_cpu_usage_basis_points: 0,
            memory_total_bytes: 0,
            memory_used_bytes: 0,
            memory_available_bytes: 0,
            memory_used_basis_points: 0,
            process_memory_bytes: 0,
            process_virtual_memory_bytes: 0,
            process_memory_basis_points: 0,
            fd_open_count: open_file_descriptors().unwrap_or(0),
            fd_limit: file_descriptor_limit(),
        }
    }
}

impl Default for BenchmarkRuntimeSampler {
    fn default() -> Self {
        Self::new()
    }
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn open_file_descriptors() -> Option<u64> {
    #[cfg(unix)]
    {
        for dir in ["/proc/self/fd", "/dev/fd"] {
            if let Ok(entries) = std::fs::read_dir(dir) {
                return Some(entries.count() as u64);
            }
        }
    }
    None
}

fn file_descriptor_limit() -> u64 {
    #[cfg(unix)]
    {
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        let result = unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) };
        if result == 0 {
            return limit.rlim_cur;
        }
    }
    0
}
