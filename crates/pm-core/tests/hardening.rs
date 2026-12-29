//! Hardening the process. In its own file, as it affects the whole process.
#![allow(clippy::unwrap_used)]

#[test]
fn hardening_succeeds_and_takes_effect() {
    pm_core::harden_process().unwrap();
    // Doing it again is harmless.
    pm_core::harden_process().unwrap();

    #[cfg(target_os = "linux")]
    {
        let limits = std::fs::read_to_string("/proc/self/limits").unwrap();
        let core = limits
            .lines()
            .find(|line| line.starts_with("Max core file size"))
            .unwrap();
        assert_eq!(
            core.split_whitespace().filter(|word| *word == "0").count(),
            2
        );
    }
}
