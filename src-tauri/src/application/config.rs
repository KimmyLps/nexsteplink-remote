use std::time::Duration;

/// Resource limits. Defaults are guardrails to tune after benchmarks, not product limits.
#[derive(Debug, Clone)]
pub struct CoreConfig {
    pub max_handshakes: usize,
    pub max_transfers: usize,
    pub max_queued_transfers: usize,
    pub max_sessions: usize,
    /// Stop reading from a shell once this many bytes wait to be drawn.
    pub terminal_pause_bytes: usize,
    /// Start reading again below this.
    pub terminal_resume_bytes: usize,
    pub prompt_timeout: Duration,
    pub shutdown_timeout: Duration,
    pub rollout_poll: Duration,
    /// How long new pods must run before a change of version counts as done.
    pub rollout_settle: Duration,
    /// How often the pods of a new version are looked at afterwards.
    pub watch_poll: Duration,
    /// What a minute of watching takes. Shorter in tests.
    pub watch_minute: Duration,
}

impl Default for CoreConfig {
    fn default() -> Self {
        Self {
            max_handshakes: 4,
            max_transfers: 4,
            max_queued_transfers: 500,
            max_sessions: 32,
            terminal_pause_bytes: 1024 * 1024,
            terminal_resume_bytes: 512 * 1024,
            prompt_timeout: Duration::from_secs(120),
            shutdown_timeout: Duration::from_secs(5),
            rollout_poll: Duration::from_secs(2),
            rollout_settle: Duration::from_secs(10),
            watch_poll: Duration::from_secs(5),
            watch_minute: Duration::from_secs(60),
        }
    }
}
