use tracing_subscriber::EnvFilter;

/// Logs to stderr. Libraries stay at `warn`, because their debug output may include
/// protocol data; the override exists for development.
pub fn init() {
    let filter = EnvFilter::try_from_env("NEX_REMOTE_LOG")
        .unwrap_or_else(|_| EnvFilter::new("warn,nex_remote_lib=info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}
