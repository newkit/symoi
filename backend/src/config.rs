use std::{env, path::PathBuf, time::Duration};

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub bind_addr: String,
    pub playbook_dir: PathBuf,
    pub static_dir: PathBuf,
    pub max_concurrent_runs: usize,
    pub run_timeout: Duration,
    pub host_key_checking: bool,
    pub ansible_playbook_bin: String,
    /// tasks may carry their own (edited / custom) playbook
    pub custom_playbooks: bool,
    /// login cookie only over HTTPS (also set per request by X-Forwarded-Proto: https)
    pub cookie_secure: bool,
}

fn var(name: &str, default: &str) -> String {
    env::var(name).unwrap_or_else(|_| default.to_string())
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        let database_url = env::var("DATABASE_URL")
            .map_err(|_| anyhow::anyhow!("DATABASE_URL must be set (postgres://user:pass@host/db)"))?;
        Ok(Self {
            database_url,
            bind_addr: var("BIND_ADDR", "0.0.0.0:8080"),
            playbook_dir: PathBuf::from(var("PLAYBOOK_DIR", "../ansible/playbooks")),
            static_dir: PathBuf::from(var("STATIC_DIR", "../frontend/dist")),
            max_concurrent_runs: var("MAX_CONCURRENT_RUNS", "8").parse().unwrap_or(8),
            run_timeout: Duration::from_secs(var("RUN_TIMEOUT_SECS", "300").parse().unwrap_or(300)),
            host_key_checking: matches!(var("SYMO_HOST_KEY_CHECKING", "false").as_str(), "1" | "true" | "yes"),
            ansible_playbook_bin: var("ANSIBLE_PLAYBOOK", "ansible-playbook"),
            custom_playbooks: !matches!(var("SYMO_CUSTOM_PLAYBOOKS", "true").as_str(), "0" | "false" | "no"),
            cookie_secure: matches!(var("SYMO_COOKIE_SECURE", "false").as_str(), "1" | "true" | "yes"),
        })
    }
}
