use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CpuGovernor {
    Powersave,
    Schedutil,
    Performance,
}

impl CpuGovernor {
    fn name(self) -> &'static str {
        match self {
            Self::Powersave => "powersave",
            Self::Schedutil => "schedutil",
            Self::Performance => "performance",
        }
    }
}

/// Owns device governor selection and returns to schedutil on exit.
pub struct CpuGovernors {
    policies: Vec<PathBuf>,
    requested: Option<CpuGovernor>,
}

impl Default for CpuGovernors {
    fn default() -> Self {
        Self::new()
    }
}

impl CpuGovernors {
    pub fn new() -> Self {
        Self::at(Path::new("/sys/devices/system/cpu/cpufreq"))
    }

    fn at(root: &Path) -> Self {
        let policies = fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("policy"))
            .filter_map(|entry| {
                let path = entry.path().join("scaling_governor");
                fs::read_to_string(&path).ok()?;
                Some(path)
            })
            .collect();
        Self {
            policies,
            requested: None,
        }
    }

    pub fn set(&mut self, governor: CpuGovernor) {
        if self.requested == Some(governor) {
            return;
        }
        self.requested = Some(governor);
        for policy in &self.policies {
            if let Err(error) = fs::write(policy, governor.name()) {
                if governor == CpuGovernor::Powersave {
                    let _ = fs::write(policy, CpuGovernor::Schedutil.name());
                } else {
                    eprintln!(
                        "slot: CPU {}: {error} ({})",
                        governor.name(),
                        policy.display()
                    );
                }
            }
        }
    }
}

impl CpuGovernors {
    pub fn restore(&mut self) {
        self.requested = None;
        self.set(CpuGovernor::Schedutil);
    }
}

impl Drop for CpuGovernors {
    fn drop(&mut self) {
        self.restore();
    }
}

/// Switches any Mali/GPU devfreq device to `simple_ondemand` when available.
/// Leaves max frequency untouched so peak performance is unaffected while idle draw drops.
pub fn tune_gpu_devfreq() -> usize {
    tune_gpu_devfreq_in(Path::new("/sys/class/devfreq"))
}

pub fn tune_gpu_devfreq_in(devfreq_root: &Path) -> usize {
    let mut tuned = 0;
    let Ok(entries) = fs::read_dir(devfreq_root) else {
        return 0;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !name.contains("gpu") && !name.contains("mali") {
            continue;
        }
        let dir = entry.path();
        let avail = match fs::read_to_string(dir.join("available_governors")) {
            Ok(s) => s,
            Err(_) => continue,
        };
        if !avail.split_whitespace().any(|g| g == "simple_ondemand") {
            continue;
        }
        let gov_path = dir.join("governor");
        if fs::read_to_string(&gov_path).is_ok_and(|cur| cur.trim() == "simple_ondemand") {
            tuned += 1;
            continue;
        }
        if fs::write(&gov_path, "simple_ondemand").is_ok() {
            tuned += 1;
            eprintln!("slot: GPU devfreq {}: simple_ondemand", name);
        }
    }
    tuned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_devfreq_selects_simple_ondemand_when_available() {
        let root = tempfile::tempdir().unwrap();
        let gpu = root.path().join("1800000.gpu");
        let dmc = root.path().join("dmc");
        fs::create_dir_all(&gpu).unwrap();
        fs::create_dir_all(&dmc).unwrap();
        fs::write(
            gpu.join("available_governors"),
            "performance powersave simple_ondemand\n",
        )
        .unwrap();
        fs::write(gpu.join("governor"), "performance\n").unwrap();
        fs::write(
            dmc.join("available_governors"),
            "performance simple_ondemand\n",
        )
        .unwrap();
        fs::write(dmc.join("governor"), "performance\n").unwrap();

        assert_eq!(tune_gpu_devfreq_in(root.path()), 1);
        assert_eq!(
            fs::read_to_string(gpu.join("governor")).unwrap(),
            "simple_ondemand"
        );
        assert_eq!(
            fs::read_to_string(dmc.join("governor")).unwrap(),
            "performance\n"
        );
        // Calling again when already set stays safe and counts it.
        assert_eq!(tune_gpu_devfreq_in(root.path()), 1);
        // Missing dir or unsupported governor is a safe no-op.
        assert_eq!(tune_gpu_devfreq_in(&root.path().join("missing")), 0);
        let unsupported = root.path().join("2000000.mali");
        fs::create_dir_all(&unsupported).unwrap();
        fs::write(unsupported.join("available_governors"), "performance\n").unwrap();
        fs::write(unsupported.join("governor"), "performance\n").unwrap();
        assert_eq!(tune_gpu_devfreq_in(root.path()), 1);
        assert_eq!(
            fs::read_to_string(unsupported.join("governor")).unwrap(),
            "performance\n"
        );
    }

    #[test]
    fn switches_all_policies_and_returns_to_schedutil() {
        let root = tempfile::tempdir().unwrap();
        let paths: Vec<_> = ["performance", "ondemand"]
            .into_iter()
            .enumerate()
            .map(|(n, gov)| {
                let dir = root.path().join(format!("policy{n}"));
                fs::create_dir(&dir).unwrap();
                let path = dir.join("scaling_governor");
                fs::write(&path, gov).unwrap();
                path
            })
            .collect();
        {
            let mut cpu = CpuGovernors::at(root.path());
            cpu.set(CpuGovernor::Schedutil);
            for path in &paths {
                assert_eq!(fs::read_to_string(path).unwrap(), "schedutil");
            }
            cpu.set(CpuGovernor::Powersave);
            for path in &paths {
                assert_eq!(fs::read_to_string(path).unwrap(), "powersave");
            }
            cpu.set(CpuGovernor::Performance);
            for path in &paths {
                assert_eq!(fs::read_to_string(path).unwrap(), "performance");
            }
            cpu.restore();
        }
        assert_eq!(fs::read_to_string(&paths[0]).unwrap(), "schedutil");
        assert_eq!(fs::read_to_string(&paths[1]).unwrap(), "schedutil");
    }

    #[test]
    fn absent_cpufreq_is_supported() {
        let root = tempfile::tempdir().unwrap();
        let mut cpu = CpuGovernors::at(&root.path().join("absent"));
        cpu.set(CpuGovernor::Schedutil);
        cpu.set(CpuGovernor::Performance);
    }
}
