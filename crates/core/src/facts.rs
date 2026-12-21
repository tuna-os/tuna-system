//! Facts that any user can read: no helper and no password.
//!
//! Each function takes the root of the file tree, so a test can point it at a
//! fake tree. The app passes `/`.

use std::path::Path;

/// Secure Boot, in the words a person needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecureBoot {
    On,
    Off,
    /// The computer did not start in UEFI mode, so Secure Boot does not exist.
    NotUefi,
    /// The firmware variable cannot be read from here (for example in a sandbox).
    Unknown,
}

/// The TPM chip, which can unlock an encrypted disk without a passphrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tpm {
    Missing,
    /// A TPM 1.2 chip. It cannot unlock the disk.
    Version12,
    Version2,
}

const SECURE_BOOT_VAR: &str =
    "sys/firmware/efi/efivars/SecureBoot-8be4df61-93ca-11d2-aa0d-00e098032b8c";

pub fn secure_boot(root: &Path) -> SecureBoot {
    // 4 bytes of variable attributes, then 1 byte: 1 = on.
    match std::fs::read(root.join(SECURE_BOOT_VAR)) {
        Ok(bytes) if bytes.len() >= 5 => {
            if bytes[4] == 1 {
                SecureBoot::On
            } else {
                SecureBoot::Off
            }
        }
        Ok(_) => SecureBoot::Unknown,
        Err(_) if root.join("sys/firmware/efi").is_dir() => SecureBoot::Unknown,
        Err(_) if root.join("sys/firmware").is_dir() => SecureBoot::NotUefi,
        Err(_) => SecureBoot::Unknown,
    }
}

pub fn tpm(root: &Path) -> Tpm {
    let dir = root.join("sys/class/tpm/tpm0");
    if !dir.exists() {
        return Tpm::Missing;
    }
    match std::fs::read_to_string(dir.join("tpm_version_major")) {
        Ok(v) if v.trim() == "2" => Tpm::Version2,
        Ok(_) => Tpm::Version12,
        // No version file: a 2.0 chip behind the resource manager. Treat as 2.
        Err(_) => Tpm::Version2,
    }
}

/// The running kernel, for example `6.17.9-300.fc44.x86_64`.
pub fn kernel(root: &Path) -> Option<String> {
    std::fs::read_to_string(root.join("proc/sys/kernel/osrelease"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tree() -> tempdir::Dir {
        tempdir::Dir::new()
    }

    // A tiny temp dir, so the crate needs no extra dependency.
    mod tempdir {
        use std::path::{Path, PathBuf};
        pub struct Dir(PathBuf);
        impl Dir {
            pub fn new() -> Self {
                let p = std::env::temp_dir().join(format!(
                    "tuna-system-facts-{}-{:?}",
                    std::process::id(),
                    std::thread::current().id()
                ));
                let _ = std::fs::remove_dir_all(&p);
                std::fs::create_dir_all(&p).unwrap();
                Dir(p)
            }
            pub fn path(&self) -> &Path {
                &self.0
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn secure_boot_reads_the_fifth_byte() {
        let t = tree();
        let var = t.path().join(SECURE_BOOT_VAR);
        fs::create_dir_all(var.parent().unwrap()).unwrap();
        fs::write(&var, [6, 0, 0, 0, 1]).unwrap();
        assert_eq!(secure_boot(t.path()), SecureBoot::On);
        fs::write(&var, [6, 0, 0, 0, 0]).unwrap();
        assert_eq!(secure_boot(t.path()), SecureBoot::Off);
    }

    #[test]
    fn secure_boot_without_uefi_or_view() {
        let t = tree();
        assert_eq!(secure_boot(t.path()), SecureBoot::Unknown);
        fs::create_dir_all(t.path().join("sys/firmware")).unwrap();
        assert_eq!(secure_boot(t.path()), SecureBoot::NotUefi);
        fs::create_dir_all(t.path().join("sys/firmware/efi")).unwrap();
        assert_eq!(secure_boot(t.path()), SecureBoot::Unknown);
    }

    #[test]
    fn secure_boot_short_variable_is_unknown() {
        let t = tree();
        let var = t.path().join(SECURE_BOOT_VAR);
        fs::create_dir_all(var.parent().unwrap()).unwrap();
        fs::write(&var, [6, 0, 0, 0]).unwrap();
        assert_eq!(secure_boot(t.path()), SecureBoot::Unknown);
    }

    #[test]
    fn tpm_versions() {
        let t = tree();
        assert_eq!(tpm(t.path()), Tpm::Missing);
        let dir = t.path().join("sys/class/tpm/tpm0");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("tpm_version_major"), "2\n").unwrap();
        assert_eq!(tpm(t.path()), Tpm::Version2);
        fs::write(dir.join("tpm_version_major"), "1\n").unwrap();
        assert_eq!(tpm(t.path()), Tpm::Version12);
    }

    #[test]
    fn tpm_without_a_version_file_is_version_2() {
        let t = tree();
        fs::create_dir_all(t.path().join("sys/class/tpm/tpm0")).unwrap();
        assert_eq!(tpm(t.path()), Tpm::Version2);
    }

    #[test]
    fn kernel_is_trimmed_and_empty_or_missing_values_are_absent() {
        let t = tree();
        let release = t.path().join("proc/sys/kernel/osrelease");
        fs::create_dir_all(release.parent().unwrap()).unwrap();
        assert_eq!(kernel(t.path()), None);
        fs::write(&release, "6.17.9-test\n").unwrap();
        assert_eq!(kernel(t.path()).as_deref(), Some("6.17.9-test"));
        fs::write(&release, " \n").unwrap();
        assert_eq!(kernel(t.path()), None);
    }
}
