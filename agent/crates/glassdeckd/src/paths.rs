//! Where the agent keeps its files (XDG base directories).
//!
//! - config: `$XDG_CONFIG_HOME/glassdeck` holds config.json, host.pem (the host key) and devices.json
//! - state:  `$XDG_STATE_HOME/glassdeck` holds audit.jsonl
//! - runtime: `$XDG_RUNTIME_DIR/glassdeck` holds control.sock
//!
//! `GLASSDECK_HOME` puts all three under one directory (tests, and running a second agent).

use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Paths {
    pub config: PathBuf,
    pub state: PathBuf,
    pub runtime: PathBuf,
}

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

impl Paths {
    pub fn from_env() -> Self {
        if let Some(home) = env_dir("GLASSDECK_HOME") {
            return Self::under(home);
        }
        #[cfg(windows)]
        if let Some(app) = env_dir("APPDATA") {
            // %APPDATA%\GlassDeck\Agent: config, state and run side by side
            return Self::under(app.join("GlassDeck").join("Agent"));
        }
        let home = env_dir("HOME").unwrap_or_else(|| PathBuf::from("."));
        #[cfg(unix)]
        let uid = std::fs::metadata("/proc/self").map(|m| std::os::unix::fs::MetadataExt::uid(&m)).unwrap_or(0);
        #[cfg(not(unix))]
        let uid = 0;
        Self {
            config: env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config")).join("glassdeck"),
            state: env_dir("XDG_STATE_HOME").unwrap_or_else(|| home.join(".local/state")).join("glassdeck"),
            runtime: env_dir("XDG_RUNTIME_DIR")
                .unwrap_or_else(|| PathBuf::from(format!("/run/user/{uid}")))
                .join("glassdeck"),
        }
    }

    pub fn under(root: PathBuf) -> Self {
        Self { config: root.join("config"), state: root.join("state"), runtime: root.join("run") }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config.join("config.json")
    }
    pub fn host_key(&self) -> PathBuf {
        self.config.join("host.pem")
    }
    pub fn devices(&self) -> PathBuf {
        self.config.join("devices.json")
    }
    pub fn audit(&self) -> PathBuf {
        self.state.join("audit.jsonl")
    }
    pub fn control_socket(&self) -> PathBuf {
        self.runtime.join("control.sock")
    }
}
