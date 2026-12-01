use serde::Serialize;
use std::fs;
use std::thread;

#[derive(Debug, Clone, Serialize)]
pub struct SystemResources {
    pub host_cpus: usize,
    pub cgroup_cpus: Option<f64>,
    pub effective_cpus: usize,
    pub host_memory_bytes: u64,
    pub cgroup_memory_bytes: Option<u64>,
    pub effective_memory_bytes: u64,
    pub in_container: bool,
    pub simd_features: Vec<&'static str>,
}

impl SystemResources {
    pub fn detect() -> Self {
        let host_cpus = thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4);
        let cgroup_cpus = read_cgroup_cpus();
        let effective_cpus = cgroup_cpus
            .map(|c| c.ceil().max(1.0) as usize)
            .unwrap_or(host_cpus)
            .max(1);

        let host_memory_bytes = read_host_memory_bytes().unwrap_or(4 * 1024 * 1024 * 1024);
        let cgroup_memory_bytes = read_cgroup_memory_limit_bytes()
            .filter(|&limit| limit > 0 && limit < (1u64 << 50) && limit <= host_memory_bytes);

        let effective_memory_bytes = cgroup_memory_bytes.unwrap_or(host_memory_bytes);
        let in_container = cgroup_memory_bytes.is_some()
            || cgroup_cpus.is_some()
            || std::path::Path::new("/.dockerenv").exists();

        Self {
            host_cpus,
            cgroup_cpus,
            effective_cpus,
            host_memory_bytes,
            cgroup_memory_bytes,
            effective_memory_bytes,
            in_container,
            simd_features: detect_simd_features(),
        }
    }
}

fn read_cgroup_memory_limit_bytes() -> Option<u64> {
    // cgroup v2
    if let Ok(raw) = fs::read_to_string("/sys/fs/cgroup/memory.max") {
        let trimmed = raw.trim();
        if trimmed != "max" {
            if let Ok(val) = trimmed.parse::<u64>() {
                return Some(val);
            }
        }
    }
    // cgroup v1 fallback
    if let Ok(raw) = fs::read_to_string("/sys/fs/cgroup/memory/memory.limit_in_bytes") {
        if let Ok(val) = raw.trim().parse::<u64>() {
            return Some(val);
        }
    }
    None
}

fn read_cgroup_cpus() -> Option<f64> {
    // cgroup v2: "<quota> <period>" or "max <period>"
    if let Ok(raw) = fs::read_to_string("/sys/fs/cgroup/cpu.max") {
        let mut parts = raw.split_whitespace();
        if let (Some(quota_str), Some(period_str)) = (parts.next(), parts.next()) {
            if quota_str != "max" {
                if let (Ok(quota), Ok(period)) =
                    (quota_str.parse::<f64>(), period_str.parse::<f64>())
                {
                    if quota > 0.0 && period > 0.0 {
                        return Some(quota / period);
                    }
                }
            }
        }
    }
    // cgroup v1 fallback
    if let (Ok(q_raw), Ok(p_raw)) = (
        fs::read_to_string("/sys/fs/cgroup/cpu/cpu.cfs_quota_us"),
        fs::read_to_string("/sys/fs/cgroup/cpu/cpu.cfs_period_us"),
    ) {
        if let (Ok(quota), Ok(period)) = (q_raw.trim().parse::<f64>(), p_raw.trim().parse::<f64>())
        {
            if quota > 0.0 && period > 0.0 {
                return Some(quota / period);
            }
        }
    }
    None
}

fn read_host_memory_bytes() -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        if let Ok(meminfo) = fs::read_to_string("/proc/meminfo") {
            for line in meminfo.lines() {
                if let Some(rest) = line.strip_prefix("MemTotal:") {
                    let kb_str = rest.trim().split_whitespace().next()?;
                    if let Ok(kb) = kb_str.parse::<u64>() {
                        return Some(kb * 1024);
                    }
                }
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(out) = std::process::Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output()
        {
            if let Ok(s) = String::from_utf8(out.stdout) {
                if let Ok(bytes) = s.trim().parse::<u64>() {
                    return Some(bytes);
                }
            }
        }
    }
    None
}

pub fn read_current_memory_bytes() -> Option<u64> {
    // Prefer cgroup v2 current usage if inside container
    if let Ok(raw) = fs::read_to_string("/sys/fs/cgroup/memory.current") {
        if let Ok(val) = raw.trim().parse::<u64>() {
            if val > 0 {
                return Some(val);
            }
        }
    }
    // Linux /proc/self/statm RSS (2nd field in pages)
    #[cfg(target_os = "linux")]
    {
        if let Ok(statm) = fs::read_to_string("/proc/self/statm") {
            if let Some(rss_pages_str) = statm.split_whitespace().nth(1) {
                if let Ok(pages) = rss_pages_str.parse::<u64>() {
                    return Some(pages * 4096);
                }
            }
        }
    }
    None
}

pub fn detect_simd_features() -> Vec<&'static str> {
    let mut features = Vec::new();
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    {
        if std::arch::is_x86_feature_detected!("avx512f") {
            features.push("AVX-512F");
        }
        if std::arch::is_x86_feature_detected!("avx2") {
            features.push("AVX2");
        }
        if std::arch::is_x86_feature_detected!("sse4.1") {
            features.push("SSE4.1");
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        if std::arch::is_aarch64_feature_detected!("neon") {
            features.push("NEON");
        }
    }
    if features.is_empty() {
        features.push("scalar");
    }
    features
}
