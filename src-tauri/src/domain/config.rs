//! Compares what two environments give the same program: environment variables, files and limits.
//! Secrets are compared here and leave only as "set", "missing" or "the same".

use super::rancher::{WorkloadKey, or_default};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use ts_rs::TS;
use zeroize::Zeroizing;

/// What one ConfigMap or Secret holds.
pub enum Stored {
    Values(BTreeMap<String, Zeroizing<String>>),
    Missing,
    /// The account may not read it.
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum ConfigSource {
    Workload,
    ConfigMap { name: String },
    Secret { name: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ConfigWhat {
    Variable,
    /// A file that a ConfigMap or Secret puts in the container.
    File,
    Memory,
    Cpu,
    Readiness,
}

/// What may be shown of one side.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum ConfigShown {
    None,
    Value {
        text: String,
    },
    File {
        lines: usize,
    },
    /// Set, and secret.
    Hidden,
    Unreadable,
}

/// How the right side differs from the left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ConfigFinding {
    /// Only the left side has it.
    Missing,
    /// Only the right side has it.
    Extra,
    Different,
    Same,
    /// One of them can't be read.
    Unknown,
}

/// What is wrong with a value of Production even though it is there.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ConfigWarning {
    SameSecret,
    TestSystem,
    DebugLog,
    Less,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConfigRow {
    /// Names the row in what is remembered.
    pub id: String,
    pub name: String,
    pub what: ConfigWhat,
    pub source: ConfigSource,
    pub is_secret: bool,
    pub left: ConfigShown,
    pub right: ConfigShown,
    pub finding: ConfigFinding,
    pub warning: Option<ConfigWarning>,
    /// Changes when a value does, without saying what it is.
    pub mark: String,
    /// The user has said that this difference is fine.
    pub is_kept: bool,
    pub needs_look: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ConfigComparison {
    pub rows: Vec<ConfigRow>,
    /// Secrets and ConfigMaps that the account may not read, by namespace.
    pub unreadable: Vec<String>,
}

/// A difference that the user has looked at, for one pair of one release setup.
#[derive(Debug, Clone, PartialEq)]
pub struct KeptConfig {
    pub place: String,
    pub row: String,
    pub mark: String,
}

/* What Kubernetes says about a workload */

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct ConfigObject {
    spec: Spec,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Spec {
    template: Template,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Template {
    spec: PodSpec,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct PodSpec {
    #[serde(deserialize_with = "or_default")]
    containers: Vec<Container>,
    #[serde(deserialize_with = "or_default")]
    volumes: Vec<Volume>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Container {
    name: String,
    #[serde(deserialize_with = "or_default")]
    env: Vec<Variable>,
    #[serde(deserialize_with = "or_default")]
    env_from: Vec<VariableSource>,
    #[serde(deserialize_with = "or_default")]
    volume_mounts: Vec<Mount>,
    #[serde(deserialize_with = "or_default")]
    resources: Resources,
    readiness_probe: Option<Probe>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Variable {
    name: String,
    #[serde(deserialize_with = "or_default")]
    value: String,
    value_from: Option<ValueFrom>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct ValueFrom {
    config_map_key_ref: Option<KeyRef>,
    secret_key_ref: Option<KeyRef>,
    field_ref: Option<FieldRef>,
    resource_field_ref: Option<ResourceRef>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct KeyRef {
    name: String,
    key: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct FieldRef {
    field_path: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ResourceRef {
    resource: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct VariableSource {
    #[serde(deserialize_with = "or_default")]
    prefix: String,
    config_map_ref: Option<NameRef>,
    secret_ref: Option<NameRef>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct NameRef {
    name: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Mount {
    name: String,
    mount_path: String,
    #[serde(deserialize_with = "or_default")]
    sub_path: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Volume {
    name: String,
    config_map: Option<ConfigMapVolume>,
    secret: Option<SecretVolume>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct ConfigMapVolume {
    name: String,
    #[serde(deserialize_with = "or_default")]
    items: Vec<KeyPath>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct SecretVolume {
    secret_name: String,
    #[serde(deserialize_with = "or_default")]
    items: Vec<KeyPath>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct KeyPath {
    key: String,
    path: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Resources {
    #[serde(deserialize_with = "or_default")]
    limits: BTreeMap<String, serde_json::Value>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Probe {
    http_get: Option<HttpGet>,
    tcp_socket: Option<Port>,
    exec: Option<Exec>,
    grpc: Option<Port>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct HttpGet {
    path: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Port {
    port: serde_json::Value,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Exec {
    #[serde(deserialize_with = "or_default")]
    command: Vec<String>,
}

impl Probe {
    fn text(&self) -> String {
        let port = |port: &Port| port.port.to_string().trim_matches('"').to_owned();
        if let Some(get) = &self.http_get {
            format!("GET {}", get.path)
        } else if let Some(socket) = &self.tcp_socket {
            format!("TCP {}", port(socket))
        } else if let Some(grpc) = &self.grpc {
            format!("gRPC {}", port(grpc))
        } else {
            self.exec
                .as_ref()
                .map(|exec| exec.command.join(" "))
                .unwrap_or_default()
        }
    }
}

impl VariableSource {
    fn source(&self) -> Option<ConfigSource> {
        let map = self.config_map_ref.as_ref().map(|found| {
            let name = found.name.clone();
            ConfigSource::ConfigMap { name }
        });
        map.or_else(|| {
            let name = self.secret_ref.as_ref()?.name.clone();
            Some(ConfigSource::Secret { name })
        })
    }
}

impl Volume {
    fn source(&self) -> Option<(ConfigSource, &[KeyPath])> {
        let (source, items) = match (&self.config_map, &self.secret) {
            (Some(map), _) => (
                ConfigSource::ConfigMap {
                    name: map.name.clone(),
                },
                &map.items,
            ),
            (None, Some(secret)) => (
                ConfigSource::Secret {
                    name: secret.secret_name.clone(),
                },
                &secret.items,
            ),
            (None, None) => return None,
        };
        Some((source, items))
    }
}

/* One environment */

struct Item {
    source: ConfigSource,
    is_secret: bool,
    /// Missing when it can't be read.
    value: Option<Zeroizing<String>>,
}

impl Item {
    fn new(source: &ConfigSource, name: &str, value: Option<Zeroizing<String>>) -> Self {
        let is_secret = matches!(source, ConfigSource::Secret { .. })
            || value
                .as_ref()
                .is_some_and(|value| looks_secret(name, value));
        Self {
            source: source.clone(),
            is_secret,
            value,
        }
    }
}

type Items = BTreeMap<(ConfigWhat, String), Item>;
pub type StoredBySource = BTreeMap<ConfigSource, Stored>;

/// Passwords end up outside of Secrets too, and must not be shown from there either.
fn looks_secret(name: &str, value: &str) -> bool {
    // `postgres://user:password@host`
    let has_login = value.split_once("://").is_some_and(|(_, rest)| {
        let login = rest.split(['/', '?', '#']).next().unwrap_or_default();
        login
            .rsplit_once('@')
            .is_some_and(|(login, _)| login.contains(':'))
    });
    let lower = value.to_ascii_lowercase();
    let has_field = ["password=", "pwd=", "secret=", "accountkey=", "-----begin "]
        .iter()
        .any(|field| lower.contains(field) && !lower.ends_with(field));
    if has_login || has_field {
        return true;
    }
    let is_plain = value.is_empty()
        || value.parse::<f64>().is_ok()
        || matches!(lower.as_str(), "true" | "false" | "yes" | "no");
    if is_plain {
        return false;
    }
    let name: String = name
        .to_ascii_uppercase()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect();
    let about = [
        "URL", "URI", "PATH", "FILE", "NAME", "HEADER", "ISSUER", "TYPE", "HOST",
    ];
    if about.iter().any(|end| name.ends_with(end)) {
        return false;
    }
    [
        "PASSWORD",
        "PASSWD",
        "PASSPHRASE",
        "PWD",
        "SECRET",
        "TOKEN",
        "APIKEY",
        "PRIVATEKEY",
        "ACCESSKEY",
        "ENCRYPTIONKEY",
        "CREDENTIAL",
    ]
    .iter()
    .any(|word| name.contains(word))
}

impl ConfigObject {
    fn container(&self, name: Option<&str>) -> Option<&Container> {
        let all = &self.spec.template.spec.containers;
        match name {
            Some(name) => all.iter().find(|container| container.name == name),
            None => all.first(),
        }
    }

    /// The ConfigMaps and Secrets that have to be read to know what the container gets.
    pub fn sources(&self, container: Option<&str>) -> BTreeSet<ConfigSource> {
        let Some(container) = self.container(container) else {
            return BTreeSet::new();
        };
        let map = |name: &str| ConfigSource::ConfigMap {
            name: name.to_owned(),
        };
        let secret = |name: &str| ConfigSource::Secret {
            name: name.to_owned(),
        };
        let mut all = BTreeSet::new();
        all.extend(container.env_from.iter().filter_map(VariableSource::source));
        for from in container.env.iter().flat_map(|one| &one.value_from) {
            all.extend(from.config_map_key_ref.as_ref().map(|key| map(&key.name)));
            all.extend(from.secret_key_ref.as_ref().map(|key| secret(&key.name)));
        }
        for (_, volume) in self.mounts(container) {
            all.extend(volume.source().map(|(source, _)| source));
        }
        all
    }

    fn mounts<'a>(
        &'a self,
        container: &'a Container,
    ) -> impl Iterator<Item = (&'a Mount, &'a Volume)> {
        let volumes = &self.spec.template.spec.volumes;
        container.volume_mounts.iter().filter_map(|mount| {
            let volume = volumes.iter().find(|volume| volume.name == mount.name)?;
            Some((mount, volume))
        })
    }

    fn items(&self, container: Option<&str>, stored: &StoredBySource) -> Items {
        let mut items = Items::new();
        let Some(container) = self.container(container) else {
            return items;
        };
        // Kubernetes lets a variable of the workload win over one from a whole ConfigMap.
        for from in &container.env_from {
            let Some(source) = from.source() else {
                continue;
            };
            if let Some(Stored::Values(values)) = stored.get(&source) {
                for (key, value) in values {
                    let name = format!("{}{key}", from.prefix);
                    let item = Item::new(&source, &name, Some(value.clone()));
                    items.insert((ConfigWhat::Variable, name), item);
                }
            }
        }
        for variable in &container.env {
            let name = &variable.name;
            let key = (ConfigWhat::Variable, name.clone());
            let from = variable.value_from.as_ref();
            let reference = from.and_then(|from| {
                let map = from.config_map_key_ref.as_ref().map(|key| {
                    let name = key.name.clone();
                    (ConfigSource::ConfigMap { name }, &key.key)
                });
                map.or_else(|| {
                    let key = from.secret_key_ref.as_ref()?;
                    let name = key.name.clone();
                    Some((ConfigSource::Secret { name }, &key.key))
                })
            });
            let item = if let Some((source, entry)) = reference {
                match stored.get(&source) {
                    Some(Stored::Values(values)) => values
                        .get(entry)
                        .map(|value| Item::new(&source, name, Some(value.clone()))),
                    Some(Stored::Missing) => None,
                    Some(Stored::Unreadable) | None => Some(Item::new(&source, name, None)),
                }
            } else {
                let text = match from {
                    None => variable.value.clone(),
                    Some(from) => match (&from.field_ref, &from.resource_field_ref) {
                        (Some(field), _) => format!("(pod) {}", field.field_path),
                        (None, Some(field)) => format!("(pod) {}", field.resource),
                        (None, None) => String::new(),
                    },
                };
                let value = Some(Zeroizing::new(text));
                Some(Item::new(&ConfigSource::Workload, name, value))
            };
            match item {
                Some(item) => items.insert(key, item),
                None => items.remove(&key),
            };
        }
        for (mount, volume) in self.mounts(container) {
            let Some((source, paths)) = volume.source() else {
                continue;
            };
            let Some(Stored::Values(values)) = stored.get(&source) else {
                continue;
            };
            for (key, value) in values {
                let path = match paths.iter().find(|path| path.key == *key) {
                    Some(path) => &path.path,
                    None if paths.is_empty() => key,
                    None => continue,
                };
                // One file of the volume, mounted under another name.
                let name = if mount.sub_path.is_empty() {
                    format!("{}/{path}", mount.mount_path.trim_end_matches('/'))
                } else if mount.sub_path == *path {
                    mount.mount_path.clone()
                } else {
                    continue;
                };
                let mut item = Item::new(&source, "", Some(value.clone()));
                item.is_secret |= matches!(source, ConfigSource::Secret { .. });
                items.insert((ConfigWhat::File, name), item);
            }
        }
        let mut setting = |what, text: Option<String>| {
            if let Some(text) = text.filter(|text| !text.is_empty()) {
                let value = Some(Zeroizing::new(text));
                let item = Item {
                    source: ConfigSource::Workload,
                    is_secret: false,
                    value,
                };
                items.insert((what, String::new()), item);
            }
        };
        let limit = |name: &str| {
            let limit = container.resources.limits.get(name)?;
            Some(limit.to_string().trim_matches('"').to_owned())
        };
        setting(ConfigWhat::Memory, limit("memory"));
        setting(ConfigWhat::Cpu, limit("cpu"));
        setting(
            ConfigWhat::Readiness,
            container.readiness_probe.as_ref().map(Probe::text),
        );
        items
    }
}

/// `512Mi`, `1.5Gi`, `500m` or a plain number.
fn quantity(text: &str) -> Option<f64> {
    let end = text
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(end);
    let factor = match unit {
        "" => 1.0,
        "m" => 0.001,
        "k" => 1e3,
        "M" => 1e6,
        "G" => 1e9,
        "T" => 1e12,
        "Ki" => 1024.0,
        "Mi" => 1_048_576.0,
        "Gi" => 1_073_741_824.0,
        "Ti" => 1_099_511_627_776.0,
        _ => return None,
    };
    Some(number.parse::<f64>().ok()? * factor)
}

/// An address or an environment's name with a word in it that no Production has.
fn is_test_system(name: &str, value: &str) -> bool {
    let name = name.to_ascii_uppercase();
    let is_place = value.contains("://")
        || value.contains('.')
        || (value.contains('=') && value.contains(';'))
        || ["ENV", "URL", "URI", "HOST", "ADDR", "ENDPOINT", "SERVER"]
            .iter()
            .any(|word| name.contains(word));
    // A password may hold anything, so only the part of an address after it counts.
    let value = value.rsplit('@').next().unwrap_or_default();
    is_place
        && value
            .to_ascii_lowercase()
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| {
                [
                    "sandbox",
                    "staging",
                    "stg",
                    "uat",
                    "dev",
                    "develop",
                    "development",
                    "test",
                    "testing",
                    "sit",
                    "qa",
                    "preprod",
                ]
                .contains(&word)
            })
}

fn is_debug_log(name: &str, value: &str) -> bool {
    let name = name.to_ascii_uppercase();
    let value = value.to_ascii_lowercase();
    (name.contains("LOG") && matches!(value.as_str(), "debug" | "trace" | "verbose" | "silly"))
        || (name == "DEBUG" || name.ends_with("_DEBUG"))
            && !matches!(value.as_str(), "" | "0" | "false" | "no" | "off")
}

fn shown(what: ConfigWhat, item: Option<&Item>) -> ConfigShown {
    match item {
        None => ConfigShown::None,
        Some(Item { value: None, .. }) => ConfigShown::Unreadable,
        Some(Item {
            is_secret: true, ..
        }) => ConfigShown::Hidden,
        Some(Item {
            value: Some(value), ..
        }) if what == ConfigWhat::File => ConfigShown::File {
            lines: value.lines().count(),
        },
        Some(Item {
            value: Some(value), ..
        }) => ConfigShown::Value {
            text: value.chars().take(2000).collect(),
        },
    }
}

/// One of the two environments.
pub struct ConfigSide<'a> {
    /// Names it in what is remembered.
    pub place: String,
    pub object: &'a ConfigObject,
    pub container: Option<&'a str>,
    pub stored: &'a StoredBySource,
    /// Also when nobody has said which environment it is.
    pub is_production: bool,
}

impl ConfigSide<'_> {
    /// Whether this may come from something that the container gets as a whole and that can't be
    /// read, so that nobody knows whether it is there.
    fn may_hide(&self, what: ConfigWhat, like: &ConfigSource) -> bool {
        let Some(container) = self.object.container(self.container) else {
            return false;
        };
        let is_hidden = |source: ConfigSource| {
            std::mem::discriminant(&source) == std::mem::discriminant(like)
                && matches!(self.stored.get(&source), Some(Stored::Unreadable))
        };
        match what {
            ConfigWhat::Variable => container
                .env_from
                .iter()
                .filter_map(VariableSource::source)
                .any(is_hidden),
            ConfigWhat::File => self
                .object
                .mounts(container)
                .filter_map(|(_, volume)| volume.source())
                .any(|(source, _)| is_hidden(source)),
            _ => false,
        }
    }
}

pub fn place_of(key: &WorkloadKey, container: Option<&str>) -> String {
    let WorkloadKey {
        rancher_id,
        cluster,
        namespace,
        kind,
        name,
    } = key;
    let container = container.unwrap_or_default();
    format!(
        "{rancher_id}/{cluster}/{namespace}/{}/{name}/{container}",
        kind.resource()
    )
}

/// The same for both directions, so that swapping the sides forgets nothing.
pub fn pair_of(left: &str, right: &str) -> String {
    let (first, second) = if left <= right {
        (left, right)
    } else {
        (right, left)
    };
    format!("{first}|{second}")
}

/// Changes with the values. Too short to find out a value from it, and a secret isn't in it at all.
fn mark_of(sides: [(&str, Option<&Item>); 2], finding: ConfigFinding) -> String {
    let mut sides = sides;
    sides.sort_by_key(|(place, _)| *place);
    let mut digest = Sha256::new();
    for (place, item) in sides {
        digest.update(place.as_bytes());
        let is_secret = item.is_some_and(|item| item.is_secret);
        let (state, text) = match item {
            None => (0, ""),
            Some(Item { value: None, .. }) => (1, ""),
            Some(Item { value: Some(_), .. }) if is_secret => (2, ""),
            Some(Item {
                value: Some(value), ..
            }) => (3, value.as_str()),
        };
        digest.update([0, state]);
        digest.update(text.as_bytes());
        digest.update([0]);
    }
    let digest = digest.finalize();
    let word = match finding {
        ConfigFinding::Missing | ConfigFinding::Extra => "one",
        ConfigFinding::Different => "different",
        ConfigFinding::Same => "same",
        ConfigFinding::Unknown => "unknown",
    };
    format!("{word} {:02x}{:02x}{:02x}", digest[0], digest[1], digest[2])
}

pub fn compare(left: &ConfigSide, right: &ConfigSide, kept: &[KeptConfig]) -> Vec<ConfigRow> {
    let (items_left, items_right) = (
        left.object.items(left.container, left.stored),
        right.object.items(right.container, right.stored),
    );
    let names: BTreeSet<_> = items_left.keys().chain(items_right.keys()).collect();
    let to_production = right.is_production && !left.is_production;
    names
        .into_iter()
        .map(|key| {
            let (what, name) = key;
            let (a, b) = (items_left.get(key), items_right.get(key));
            let is_secret = [a, b].into_iter().flatten().any(|item| item.is_secret);
            let value = |item: Option<&Item>| item.and_then(|item| item.value.clone());
            // A whole Secret that can't be read may hold it, and nobody would know.
            let may_hide = |side: &ConfigSide, other: Option<&Item>| {
                other.is_some_and(|item| side.may_hide(*what, &item.source))
            };
            let (a_hides, b_hides) = (may_hide(left, b), may_hide(right, a));
            let finding = match (a, b) {
                (Some(_), None) if b_hides => ConfigFinding::Unknown,
                (None, Some(_)) if a_hides => ConfigFinding::Unknown,
                (Some(_), None) => ConfigFinding::Missing,
                (None, _) => ConfigFinding::Extra,
                (Some(_), Some(_)) => match (value(a), value(b)) {
                    (Some(a), Some(b)) if a == b => ConfigFinding::Same,
                    (Some(_), Some(_)) => ConfigFinding::Different,
                    _ => ConfigFinding::Unknown,
                },
            };
            let has_less = || {
                let amount = |item| value(item).and_then(|text| quantity(&text));
                matches!((amount(a), amount(b)), (Some(a), Some(b)) if b < a)
            };
            let warning = value(b).filter(|_| to_production).and_then(|value| {
                let is_limit = matches!(what, ConfigWhat::Memory | ConfigWhat::Cpu);
                if is_limit {
                    return has_less().then_some(ConfigWarning::Less);
                }
                if *what != ConfigWhat::Variable {
                    return None;
                }
                if is_test_system(name, &value) && !(is_secret && !value.contains("://")) {
                    Some(ConfigWarning::TestSystem)
                } else if is_secret && finding == ConfigFinding::Same && !value.is_empty() {
                    Some(ConfigWarning::SameSecret)
                } else {
                    is_debug_log(name, &value).then_some(ConfigWarning::DebugLog)
                }
            });
            let id = format!("{what:?} {name}");
            let mark = mark_of([(&left.place, a), (&right.place, b)], finding);
            let pair = pair_of(&left.place, &right.place);
            let is_kept = kept
                .iter()
                .any(|one| one.place == pair && one.row == id && one.mark == mark);
            // Secrets should differ, and more memory for Production is how it should be.
            let is_usual = is_secret || matches!(what, ConfigWhat::Memory | ConfigWhat::Cpu);
            let is_odd = match finding {
                ConfigFinding::Missing | ConfigFinding::Extra => true,
                ConfigFinding::Different => !is_usual,
                ConfigFinding::Same | ConfigFinding::Unknown => false,
            };
            let hide = |shown| match shown {
                // One side says that it is a secret, so the other isn't shown either.
                ConfigShown::Value { .. } | ConfigShown::File { .. } if is_secret => {
                    ConfigShown::Hidden
                }
                shown => shown,
            };
            ConfigRow {
                id,
                name: name.clone(),
                what: *what,
                source: a
                    .or(b)
                    .map_or(ConfigSource::Workload, |item| item.source.clone()),
                is_secret,
                left: if a_hides && a.is_none() {
                    ConfigShown::Unreadable
                } else {
                    hide(shown(*what, a))
                },
                right: if b_hides && b.is_none() {
                    ConfigShown::Unreadable
                } else {
                    hide(shown(*what, b))
                },
                finding,
                warning,
                mark,
                is_kept,
                needs_look: !is_kept && (warning.is_some() || is_odd),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn object(json: serde_json::Value) -> ConfigObject {
        let spec = json!({ "spec": { "template": { "spec": json } } });
        serde_json::from_value(spec).unwrap()
    }

    fn values(pairs: &[(&str, &str)]) -> Stored {
        Stored::Values(
            pairs
                .iter()
                .map(|(key, value)| ((*key).to_owned(), Zeroizing::new((*value).to_owned())))
                .collect(),
        )
    }

    fn map(name: &str) -> ConfigSource {
        ConfigSource::ConfigMap { name: name.into() }
    }

    fn secret(name: &str) -> ConfigSource {
        ConfigSource::Secret { name: name.into() }
    }

    fn app(memory: &str) -> ConfigObject {
        object(json!({
            "containers": [{
                "name": "app",
                "envFrom": [{ "configMapRef": { "name": "config" } }],
                "env": [
                    { "name": "LOG_LEVEL", "value": "debug" },
                    { "name": "DB_PASSWORD", "valueFrom":
                        { "secretKeyRef": { "name": "secret", "key": "db" } } },
                    { "name": "JWT_SECRET", "valueFrom":
                        { "secretKeyRef": { "name": "secret", "key": "jwt" } } },
                    { "name": "POD_IP", "valueFrom":
                        { "fieldRef": { "fieldPath": "status.podIP" } } },
                ],
                "volumeMounts": [{ "name": "files", "mountPath": "/etc/app/" }],
                "resources": { "limits": { "memory": memory, "cpu": 1 } },
                "readinessProbe": { "httpGet": { "path": "/healthz", "port": 3000 } },
            }],
            "volumes": [{ "name": "files", "configMap": { "name": "files" } }],
        }))
    }

    fn sides(kept: &[KeptConfig], uat: StoredBySource, prod: StoredBySource) -> Vec<ConfigRow> {
        let (left, right) = (app("512Mi"), app("0.25Gi"));
        let side = |place: &str, object, stored, is_production| ConfigSide {
            place: place.into(),
            object,
            container: None,
            stored,
            is_production,
        };
        compare(
            &side("uat", &left, &uat, false),
            &side("prod", &right, &prod, true),
            kept,
        )
    }

    fn uat() -> StoredBySource {
        BTreeMap::from([
            (
                map("config"),
                values(&[
                    ("PAYMENT_URL", "https://sandbox.pay.example.com"),
                    ("QUOTE_TIMEOUT_MS", "3000"),
                    ("TZ", "Asia/Bangkok"),
                    ("TOKEN_TTL", "3600"),
                    ("DB_URL", "postgres://app:hunter2@db-uat/app"),
                    ("POOL", "10"),
                ]),
            ),
            (
                secret("secret"),
                values(&[("db", "one"), ("jwt", "shared")]),
            ),
            (map("files"), values(&[("app.conf", "a\nb\n")])),
        ])
    }

    fn production() -> StoredBySource {
        BTreeMap::from([
            (
                map("config"),
                values(&[
                    ("PAYMENT_URL", "https://sandbox.pay.example.com"),
                    ("TZ", "Asia/Bangkok"),
                    ("TOKEN_TTL", "3600"),
                    ("DB_URL", "postgres://app:other@db/app"),
                    ("POOL", "40"),
                    ("LEGACY", "true"),
                ]),
            ),
            (
                secret("secret"),
                values(&[("db", "two"), ("jwt", "shared")]),
            ),
            (map("files"), values(&[("app.conf", "a\nc\n")])),
        ])
    }

    fn row<'a>(rows: &'a [ConfigRow], name: &str) -> &'a ConfigRow {
        rows.iter().find(|row| row.name == name).expect(name)
    }

    #[test]
    fn says_what_production_needs_a_look_for() {
        let rows = sides(&[], uat(), production());
        let about = |name: &str| {
            let row = row(&rows, name);
            (row.finding, row.warning, row.needs_look)
        };
        use ConfigFinding::*;
        assert_eq!(about("QUOTE_TIMEOUT_MS"), (Missing, None, true));
        assert_eq!(about("LEGACY"), (Extra, None, true));
        assert_eq!(
            about("PAYMENT_URL"),
            (Same, Some(ConfigWarning::TestSystem), true)
        );
        assert_eq!(
            about("JWT_SECRET"),
            (Same, Some(ConfigWarning::SameSecret), true)
        );
        assert_eq!(about("DB_PASSWORD"), (Different, None, false));
        assert_eq!(
            about("LOG_LEVEL"),
            (Same, Some(ConfigWarning::DebugLog), true)
        );
        assert_eq!(about("POOL"), (Different, None, true));
        assert_eq!(about("TZ"), (Same, None, false));
        assert_eq!(about("POD_IP"), (Same, None, false));
        assert_eq!(about("/etc/app/app.conf"), (Different, None, true));
        let memory = rows.iter().find(|row| row.what == ConfigWhat::Memory);
        assert_eq!(memory.unwrap().warning, Some(ConfigWarning::Less));
        let cpu = rows.iter().find(|row| row.what == ConfigWhat::Cpu).unwrap();
        assert!(!cpu.needs_look);
    }

    #[test]
    fn no_secret_leaves() {
        let rows = sides(&[], uat(), production());
        let json = serde_json::to_string(&rows).unwrap();
        for secret in ["hunter2", "other@", "shared", "\"one\"", "\"two\""] {
            assert!(!json.contains(secret), "{secret}");
        }
        assert_eq!(row(&rows, "DB_URL").left, ConfigShown::Hidden);
        // A number is nothing to hide, whatever its name.
        let plain = ConfigShown::Value {
            text: "3600".into(),
        };
        assert_eq!(row(&rows, "TOKEN_TTL").left, plain);
    }

    #[test]
    fn what_was_accepted_comes_back_when_a_value_changes() {
        let pool = sides(&[], uat(), production());
        let kept = KeptConfig {
            place: pair_of("prod", "uat"),
            row: row(&pool, "POOL").id.clone(),
            mark: row(&pool, "POOL").mark.clone(),
        };
        let rows = sides(std::slice::from_ref(&kept), uat(), production());
        assert!(row(&rows, "POOL").is_kept && !row(&rows, "POOL").needs_look);
        let mut later = production();
        later.insert(map("config"), values(&[("POOL", "400")]));
        let rows = sides(&[kept], uat(), later);
        assert!(!row(&rows, "POOL").is_kept && row(&rows, "POOL").needs_look);
    }

    #[test]
    fn without_the_right_to_read_secrets_only_names_are_known() {
        let mut blind = production();
        blind.insert(secret("secret"), Stored::Unreadable);
        let rows = sides(&[], uat(), blind);
        let password = row(&rows, "DB_PASSWORD");
        assert_eq!(password.right, ConfigShown::Unreadable);
        assert_eq!(password.finding, ConfigFinding::Unknown);
        assert!(!password.needs_look);
        let mut gone = production();
        gone.insert(secret("secret"), Stored::Missing);
        let rows = sides(&[], uat(), gone);
        assert_eq!(row(&rows, "DB_PASSWORD").finding, ConfigFinding::Missing);
    }

    #[test]
    fn a_password_with_a_test_word_in_it_is_no_test_system() {
        assert!(!is_test_system(
            "DB_URL",
            "postgres://app:dev-x@db.example.com/app"
        ));
        assert!(is_test_system("DB_URL", "postgres://app:x@db-uat/app"));
        assert!(is_test_system("APP_ENV", "uat"));
        assert!(!is_test_system("DEFAULT_PAGE", "test"));
        assert_eq!(quantity("1Gi"), Some(1_073_741_824.0));
        assert_eq!(quantity("500m"), Some(0.5));
        assert_eq!(quantity("lots"), None);
    }
}
