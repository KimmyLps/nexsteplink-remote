//! What Docker reports about its containers, images, volumes and networks.

use super::{report::Sections, text_enum};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum DockerReport {
    NotInstalled,
    /// Only root and the `docker` group may use Docker on this server.
    NoPermission,
    NotRunning,
    Failed {
        message: String,
    },
    Ready {
        overview: DockerOverview,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DockerOverview {
    pub version: String,
    pub containers: Vec<Container>,
    /// Containers that exist but could not be described, so the list must not look complete.
    pub unreadable_containers: usize,
    pub images: Vec<Image>,
    pub volumes: Vec<Volume>,
    pub networks: Vec<Network>,
}

/// Also describes the JSON that the script asks Docker for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Container {
    pub id: String,
    #[serde(deserialize_with = "without_slash")]
    pub name: String,
    pub image: String,
    pub image_id: String,
    /// Docker's word: `created`, `running`, `paused`, `restarting`, `removing`, `exited`, `dead`.
    pub state: String,
    /// `starting`, `healthy` or `unhealthy`. `None` without a health check.
    #[serde(deserialize_with = "health")]
    pub health: Option<String>,
    pub exit_code: i64,
    pub out_of_memory: bool,
    pub created_at: String,
    pub started_at: String,
    pub finished_at: String,
    pub restart_count: u64,
    pub restart_policy: String,
    #[serde(deserialize_with = "ports")]
    pub ports: Vec<Port>,
    #[serde(deserialize_with = "or_default")]
    pub mounts: Vec<ContainerMount>,
    #[serde(deserialize_with = "attached")]
    pub networks: Vec<AttachedNetwork>,
    /// Names only. The values, which often hold passwords, never leave the server.
    #[serde(deserialize_with = "or_default")]
    pub environment: Vec<String>,
    /// These are empty for a container that Compose didn't start.
    pub compose_project: String,
    pub compose_service: String,
    pub compose_files: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Port {
    /// Such as `80/tcp`.
    pub container: String,
    /// `None` when the port isn't open to the outside.
    pub host: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all(serialize = "camelCase", deserialize = "PascalCase"))]
#[ts(export)]
pub struct ContainerMount {
    /// `volume`, `bind` or `tmpfs`.
    #[serde(rename(serialize = "kind", deserialize = "Type"))]
    pub kind: String,
    /// The volume's name. Empty for other kinds.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub source: String,
    pub destination: String,
    #[serde(rename(serialize = "writable", deserialize = "RW"))]
    pub writable: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AttachedNetwork {
    pub name: String,
    pub address: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Image {
    pub id: String,
    #[serde(deserialize_with = "or_default")]
    pub tags: Vec<String>,
    pub size: u64,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Volume {
    pub name: String,
    pub driver: String,
    pub mountpoint: String,
    pub created_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Network {
    pub id: String,
    pub name: String,
    pub driver: String,
    pub scope: String,
    pub internal: bool,
    #[serde(deserialize_with = "subnets")]
    pub subnets: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ContainerStats {
    pub id: String,
    /// Percent of one core.
    pub cpu: Option<f32>,
    pub memory: Option<f64>,
    pub memory_limit: Option<f64>,
    /// Bytes since the container started.
    pub received: Option<f64>,
    pub sent: Option<f64>,
    pub read: Option<f64>,
    pub written: Option<f64>,
    pub processes: Option<u32>,
}

/// In bytes, rounded by Docker.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DockerDiskUse {
    pub kinds: Vec<DiskUseKind>,
    /// By volume name.
    pub volumes: HashMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DiskUseKind {
    /// Docker's name: `Images`, `Containers`, `Local Volumes` or `Build Cache`.
    pub kind: String,
    pub size: Option<f64>,
    pub reclaimable: Option<f64>,
}

text_enum!(ContainerAction {
    Start => "start",
    Stop => "stop",
    Restart => "restart",
});

/// A container id that is safe to put in a script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerId(String);

impl ContainerId {
    pub fn parse(text: &str) -> AppResult<Self> {
        let is_id = text.len() == 64
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        if !is_id {
            return Err(AppError::validation("Invalid container."));
        }
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

fn without_slash<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(String::deserialize(deserializer)?
        .trim_start_matches('/')
        .to_owned())
}

/// Docker says `none`, or nothing, for a container without a health check.
fn health<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let health: Option<String> = or_default(deserializer)?;
    Ok(health.filter(|word| !word.is_empty() && word != "none"))
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Binding {
    #[serde(default)]
    host_ip: String,
    host_port: String,
}

fn ports<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<Port>, D::Error> {
    let raw: HashMap<String, Option<Vec<Binding>>> = or_default(deserializer)?;
    let mut ports = Vec::new();
    for (container, bindings) in raw {
        let bindings = bindings.unwrap_or_default();
        if bindings.is_empty() {
            ports.push(Port {
                container,
                host: None,
            });
            continue;
        }
        ports.extend(bindings.into_iter().map(|binding| Port {
            container: container.clone(),
            host: Some(match binding.host_ip.as_str() {
                "" => binding.host_port,
                ip if ip.contains(':') => format!("[{ip}]:{}", binding.host_port),
                ip => format!("{ip}:{}", binding.host_port),
            }),
        }));
    }
    ports.sort_by(|a, b| (&a.container, &a.host).cmp(&(&b.container, &b.host)));
    Ok(ports)
}

fn attached<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<AttachedNetwork>, D::Error> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(rename = "IPAddress", default)]
        address: String,
    }
    let raw: HashMap<String, Raw> = or_default(deserializer)?;
    let mut networks: Vec<_> = raw
        .into_iter()
        .map(|(name, Raw { address })| AttachedNetwork { name, address })
        .collect();
    networks.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(networks)
}

fn subnets<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    struct Raw {
        #[serde(rename = "Subnet", default)]
        subnet: String,
    }
    let raw: Vec<Raw> = or_default(deserializer)?;
    Ok(raw.into_iter().map(|Raw { subnet }| subnet).collect())
}

/// Reads one JSON object per line. One that can't be read is left out rather than hiding the rest.
fn objects<T: for<'de> Deserialize<'de>>(sections: &Sections, name: &str) -> Vec<T> {
    sections
        .lines(name)
        .filter(|line| line.starts_with('{'))
        .filter_map(|line| {
            serde_json::from_str(line)
                .inspect_err(|error| tracing::warn!(name, %error, "unreadable answer from Docker"))
                .ok()
        })
        .collect()
}

pub fn read_report(text: &str) -> AppResult<DockerReport> {
    let sections = Sections::parse(text);
    if sections.has("missing") {
        return Ok(DockerReport::NotInstalled);
    }
    if sections.has("failed") {
        return Ok(failure(&message(&sections)));
    }
    let version = sections.first("version").ok_or_else(unreadable)?;
    let containers: Vec<Container> = objects(&sections, "containers");
    let listed = sections.lines("listed").filter(|id| !id.is_empty()).count();
    Ok(DockerReport::Ready {
        overview: DockerOverview {
            version: version.trim().to_owned(),
            unreadable_containers: listed.saturating_sub(containers.len()),
            containers,
            images: objects(&sections, "images"),
            volumes: objects(&sections, "volumes"),
            networks: objects(&sections, "networks"),
        },
    })
}

fn unreadable() -> AppError {
    AppError::new(
        crate::error::ErrorCode::DockerFailed,
        "Docker's answer could not be read.",
    )
}

fn message(sections: &Sections) -> String {
    let text = sections.lines("failed").collect::<Vec<_>>().join("\n");
    text.trim().chars().take(400).collect()
}

fn failure(message: &str) -> DockerReport {
    let text = message.to_lowercase();
    // Docker also warns that it can't read its own settings, which stops nothing.
    let refused = |line: &str| line.contains("permission denied") && line.contains("connect");
    if text.lines().any(refused) {
        DockerReport::NoPermission
    } else if text.contains("cannot connect") || text.contains("failed to connect") {
        DockerReport::NotRunning
    } else {
        DockerReport::Failed {
            message: message.to_owned(),
        }
    }
}

/// Fails with Docker's own words when the script reports a failure.
pub fn check(text: &str) -> AppResult<Sections<'_>> {
    let sections = Sections::parse(text);
    if sections.has("failed") {
        return Err(AppError::new(
            crate::error::ErrorCode::DockerFailed,
            message(&sections),
        ));
    }
    if !sections.has("ok") {
        return Err(unreadable());
    }
    Ok(sections)
}

pub fn read_stats(text: &str) -> AppResult<Vec<ContainerStats>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Raw {
        #[serde(rename = "ID")]
        id: String,
        #[serde(rename = "CPUPerc")]
        cpu: String,
        mem_usage: String,
        #[serde(rename = "NetIO")]
        network: String,
        #[serde(rename = "BlockIO")]
        disk: String,
        #[serde(rename = "PIDs")]
        processes: String,
    }
    let sections = check(text)?;
    let stats = objects::<Raw>(&sections, "ok").into_iter().map(|raw| {
        let [memory, memory_limit] = pair(&raw.mem_usage);
        let [received, sent] = pair(&raw.network);
        let [read, written] = pair(&raw.disk);
        ContainerStats {
            id: raw.id,
            cpu: raw.cpu.trim_end_matches('%').parse().ok(),
            memory,
            memory_limit,
            received,
            sent,
            read,
            written,
            processes: raw.processes.parse().ok(),
        }
    });
    Ok(stats.collect())
}

pub fn read_disk_use(text: &str) -> AppResult<DockerDiskUse> {
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct Kind {
        r#type: String,
        size: String,
        reclaimable: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "PascalCase")]
    struct VolumeSize {
        name: String,
        size: String,
    }
    let sections = check(text)?;
    let volumes: Vec<VolumeSize> = sections
        .first("volumes")
        .and_then(|line| serde_json::from_str(line).ok())
        .unwrap_or_default();
    Ok(DockerDiskUse {
        kinds: objects::<Kind>(&sections, "ok")
            .into_iter()
            .map(|kind| DiskUseKind {
                size: size(&kind.size),
                // Followed by a percentage, such as `4.096kB (33%)`.
                reclaimable: kind.reclaimable.split(' ').next().and_then(size),
                kind: kind.r#type,
            })
            .collect(),
        volumes: volumes
            .into_iter()
            .filter_map(|volume| Some((volume.name, size(&volume.size)?)))
            .collect(),
    })
}

/// `1.238MiB / 15.71GiB`
fn pair(text: &str) -> [Option<f64>; 2] {
    match text.split_once('/') {
        Some((first, second)) => [size(first), size(second)],
        None => [None, None],
    }
}

fn size(text: &str) -> Option<f64> {
    let text = text.trim();
    let end = text.find(|letter: char| letter.is_ascii_alphabetic())?;
    let number: f64 = text[..end].trim().parse().ok()?;
    let unit = match &text[end..] {
        "B" => 1.0,
        "kB" | "KB" => 1e3,
        "MB" => 1e6,
        "GB" => 1e9,
        "TB" => 1e12,
        "KiB" => 1024.0,
        "MiB" => 1024.0 * 1024.0,
        "GiB" => 1024.0 * 1024.0 * 1024.0,
        "TiB" => 1024.0 * 1024.0 * 1024.0 * 1024.0,
        _ => return None,
    };
    Some(number * unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_apart_why_docker_is_unavailable() {
        let read = |text: &str| read_report(text).unwrap();
        assert_eq!(read("@@missing\n"), DockerReport::NotInstalled);
        assert_eq!(
            read(
                "@@failed\npermission denied while trying to connect to the docker API at unix:///var/run/docker.sock"
            ),
            DockerReport::NoPermission
        );
        assert_eq!(
            read(
                "@@failed\nCannot connect to the Docker daemon at unix:///var/run/docker.sock. Is the docker daemon running?"
            ),
            DockerReport::NotRunning
        );
        assert_eq!(
            read(
                "@@failed\nWARNING: Error loading config file: open /root/.docker/config.json: permission denied\n\nfailed to connect to the docker API at unix:///var/run/docker.sock; check if the path is correct and if the daemon is running: dial unix /var/run/docker.sock: connect: no such file or directory"
            ),
            DockerReport::NotRunning
        );
        assert!(matches!(
            read("@@failed\nclient version 1.10 is too old"),
            DockerReport::Failed { .. }
        ));
        assert!(read_report("no such thing").is_err());
    }

    #[test]
    fn a_container_it_cannot_describe_is_still_counted() {
        let text = concat!(
            "@@version\n29.1\n@@containers\n",
            r#"{"id":"a","name":"/web","image":"nginx","imageId":"sha256:1","state":"exited","health":null,"exitCode":3,"outOfMemory":false,"createdAt":"","startedAt":"","finishedAt":"","restartCount":0,"restartPolicy":"no","ports":{"80/tcp":[{"HostIp":"::","HostPort":"8080"}],"443/tcp":null},"mounts":null,"networks":{"net":{"IPAddress":"172.18.0.2"}},"environment":["TOKEN"],"composeProject":"","composeService":"","composeFiles":""}"#,
            "\n{\"id\":\n@@listed\na\nb\n",
        );
        let DockerReport::Ready { overview } = read_report(text).unwrap() else {
            panic!("Docker answered");
        };
        assert_eq!(overview.unreadable_containers, 1);
        let web = &overview.containers[0];
        assert_eq!((web.name.as_str(), &web.health), ("web", &None));
        let ports: Vec<_> = web.ports.iter().map(|port| port.host.as_deref()).collect();
        assert_eq!(ports, [None, Some("[::]:8080")]);
    }

    #[test]
    fn reads_sizes_with_both_kinds_of_units() {
        assert_eq!(size("1.5kB"), Some(1500.0));
        assert_eq!(size(" 2MiB "), Some(2_097_152.0));
        assert_eq!((size("N/A"), size("--"), size("")), (None, None, None));
    }

    #[test]
    fn reads_statistics_and_leaves_out_what_docker_could_not_measure() {
        let text = concat!(
            "@@ok\n",
            r#"{"ID":"a","CPUPerc":"150.11%","MemUsage":"1MiB / 2GiB","NetIO":"54B / 84B","BlockIO":"0B / 1kB","PIDs":"2"}"#,
            "\n",
            r#"{"ID":"b","CPUPerc":"--","MemUsage":"-- / --","NetIO":"--","BlockIO":"--","PIDs":"--"}"#,
        );
        let stats = read_stats(text).unwrap();
        assert_eq!(stats[0].cpu, Some(150.11));
        assert_eq!(
            (stats[0].memory, stats[0].written),
            (Some(1_048_576.0), Some(1000.0))
        );
        assert_eq!((stats[1].cpu, stats[1].memory), (None, None));
    }

    #[test]
    fn only_a_full_id_names_a_container() {
        assert!(ContainerId::parse(&"a1".repeat(32)).is_ok());
        for text in [
            "",
            "web",
            "a1b2c3d4e5f6",
            &"g".repeat(64),
            &format!("{};reboot", "a".repeat(57)),
        ] {
            assert!(ContainerId::parse(text).is_err(), "{text}");
        }
    }
}
