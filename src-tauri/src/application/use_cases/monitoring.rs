//! Reads a server's state and its containers over the SSH connection. Nothing is installed on the
//! server, and nothing runs with more rights than the account has.

use super::connections::{ManagedConnection, lock};
use crate::{
    domain::{
        containers::{
            self, ContainerAction, ContainerId, ContainerStats, DockerDiskUse, DockerReport,
        },
        monitoring::{self, Counters, MonitorSnapshot},
    },
    error::{AppError, AppResult, ErrorCode},
};
use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::{Mutex as AsyncMutex, Semaphore};

const MONITOR: &str = include_str!("scripts/monitor.sh");
const DOCKER: &str = include_str!("scripts/docker.sh");

/// Readings closer together than this get the same answer.
const SHORTEST_INTERVAL: Duration = Duration::from_secs(1);
const QUICK: Duration = Duration::from_secs(15);
/// Docker walks every volume to measure it, and waits for containers to stop.
const SLOW: Duration = Duration::from_secs(120);
/// OpenSSH allows ten channels per connection by default, and terminals need some.
const MAX_SCRIPTS: usize = 3;
const MAX_LOG_LINES: u32 = 2000;

#[derive(Clone)]
struct Reading {
    at: Instant,
    snapshot: MonitorSnapshot,
    counters: Counters,
}

pub struct MonitorAccess {
    connection: Arc<ManagedConnection>,
    scripts: Semaphore,
    /// Held while reading, so readings never overlap.
    reading: AsyncMutex<()>,
    last: Mutex<Option<Reading>>,
}

impl MonitorAccess {
    pub(super) fn new(connection: Arc<ManagedConnection>) -> Self {
        Self {
            connection,
            scripts: Semaphore::new(MAX_SCRIPTS),
            reading: AsyncMutex::default(),
            last: Mutex::default(),
        }
    }

    async fn run(&self, script: &str, timeout: Duration) -> AppResult<String> {
        let _permit = self
            .scripts
            .acquire()
            .await
            .map_err(|_| AppError::internal())?;
        self.connection.transport.run_script(script, timeout).await
    }

    async fn docker(&self, call: &str, timeout: Duration) -> AppResult<String> {
        self.run(&format!("{DOCKER}\n{call}\n"), timeout).await
    }

    pub async fn snapshot(&self) -> AppResult<MonitorSnapshot> {
        let _reading = self.reading.lock().await;
        let last = lock(&self.last).clone();
        if let Some(last) = &last
            && last.at.elapsed() < SHORTEST_INTERVAL
        {
            return Ok(last.snapshot.clone());
        }
        let text = self.run(MONITOR, QUICK).await?;
        let (snapshot, counters) =
            monitoring::read(&text, last.as_ref().map(|last| &last.counters)).ok_or_else(|| {
                AppError::new(
                    ErrorCode::MonitoringUnsupported,
                    "Only Linux servers can be monitored.",
                )
            })?;
        *lock(&self.last) = Some(Reading {
            at: Instant::now(),
            snapshot: snapshot.clone(),
            counters,
        });
        Ok(snapshot)
    }

    pub async fn docker_report(&self) -> AppResult<DockerReport> {
        containers::read_report(&self.docker("overview", QUICK).await?)
    }

    /// Takes about two seconds, because Docker measures over that time.
    pub async fn docker_stats(&self) -> AppResult<Vec<ContainerStats>> {
        containers::read_stats(&self.docker("stats", QUICK).await?)
    }

    /// Can take long on a server with large volumes.
    pub async fn docker_disk_use(&self) -> AppResult<DockerDiskUse> {
        containers::read_disk_use(&self.docker("disk_use", SLOW).await?)
    }

    /// The newest lines, oldest first, each starting with its time.
    pub async fn docker_logs(&self, id: &ContainerId, lines: u32) -> AppResult<String> {
        let lines = lines.clamp(1, MAX_LOG_LINES);
        let text = self
            .docker(&format!("logs {} {lines}", id.as_str()), QUICK)
            .await?;
        // Log lines may look like anything, so only the first line is a marker.
        match text.split_once('\n') {
            Some(("@@ok", logs)) => Ok(logs.to_owned()),
            _ => containers::check(&text).map(|_| String::new()),
        }
    }

    pub async fn docker_control(&self, id: &ContainerId, action: ContainerAction) -> AppResult<()> {
        let call = format!("control {} {}", action.as_str(), id.as_str());
        containers::check(&self.docker(&call, SLOW).await?).map(|_| ())
    }
}
