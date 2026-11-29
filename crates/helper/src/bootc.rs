//! Running bootc.

use async_trait::async_trait;

/// What a finished command left behind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub success: bool,
    pub stdout: String,
    pub stderr: String,
}

/// Runs `bootc` with the given arguments.
#[async_trait]
pub trait Bootc: Send + Sync {
    /// `Err(NotFound)` when bootc is not installed.
    async fn run(&self, args: &[&str]) -> std::io::Result<Output>;
}

/// The real program, at a fixed path. The helper never searches `PATH`.
pub struct System {
    pub program: std::path::PathBuf,
}

impl Default for System {
    fn default() -> Self {
        System {
            program: "/usr/bin/bootc".into(),
        }
    }
}

#[async_trait]
impl Bootc for System {
    async fn run(&self, args: &[&str]) -> std::io::Result<Output> {
        let out = tokio::process::Command::new(&self.program)
            .args(args)
            .env_clear()
            .env("PATH", "/usr/sbin:/usr/bin")
            .env("LC_ALL", "C.UTF-8")
            .stdin(std::process::Stdio::null())
            .kill_on_drop(false)
            .output()
            .await?;
        Ok(Output {
            success: out.status.success(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        })
    }
}
