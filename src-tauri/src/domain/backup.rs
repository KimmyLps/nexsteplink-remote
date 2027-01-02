//! Everything the user set up, as one file for another computer, and how it joins what is there.
//!
//! Nothing here is ever deleted or overwritten by itself: what differs is the user's choice.

use super::{
    destination::{Destination, DestinationInput},
    host_trust::{HostTrustRecord, TrustStatus},
    ids::*,
    login::{RunAs, SavedLogin},
    logs::{LogPlace, LogSet},
    notify::{Chat, NotifySettings},
    on_connect::OnConnect,
    rancher::{NamespaceMark, Rancher},
    release::{DeployTarget, ReleaseApp, ReleaseAppInput, Step, Track},
    secret::Secret,
    server::{AuthMethod, ServerGroup, ServerInput, ServerProfile, ServerTag, check_jumps},
    settings::{
        AppSettings, AppearanceSettings, ConnectionSettings, HistorySettings, TerminalSettings,
    },
    snippet::Snippet,
    sync::SyncPair,
    text_enum,
    tunnel::Tunnel,
    vpn::Vpn,
};
use crate::error::{AppError, AppResult, ErrorCode};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use ts_rs::TS;

const VERSION: u32 = 2;
/// What versions before VPNs can read. They would reach servers behind one directly.
const VERSION_WITHOUT_VPNS: u32 = 1;
const MIN_PASSPHRASE: usize = 12;

text_enum!(
    /// What the user ticks, in the order of the page.
    BackupSection {
        Servers => "servers",
        Releases => "releases",
        Ranchers => "ranchers",
        Vpns => "vpns",
        Snippets => "snippets",
        Tunnels => "tunnels",
        Watch => "watch",
        Hosts => "hosts",
        Look => "look",
    }
);

impl BackupSection {
    pub const ALL: [Self; 9] = [
        Self::Servers,
        Self::Releases,
        Self::Ranchers,
        Self::Vpns,
        Self::Snippets,
        Self::Tunnels,
        Self::Watch,
        Self::Hosts,
        Self::Look,
    ];
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RancherMark {
    pub rancher_id: RancherId,
    #[serde(flatten)]
    pub mark: NamespaceMark,
}

/// How the app looks and behaves, apart from security, which no file may change.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Look {
    pub appearance: AppearanceSettings,
    pub terminal: TerminalSettings,
    pub connection: ConnectionSettings,
    pub history: HistorySettings,
}

impl Look {
    pub fn of(settings: &AppSettings) -> Self {
        Self {
            appearance: settings.appearance.clone(),
            terminal: settings.terminal.clone(),
            connection: settings.connection.clone(),
            history: settings.history.clone(),
        }
    }
}

/// What the user set up, wherever it is: on this computer, in a file, or about to be saved.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Belongings {
    pub groups: Vec<ServerGroup>,
    pub tags: Vec<ServerTag>,
    pub vpns: Vec<Vpn>,
    pub destinations: Vec<Destination>,
    pub servers: Vec<ServerProfile>,
    pub on_connect: Vec<OnConnect>,
    pub apps: Vec<ReleaseApp>,
    pub ranchers: Vec<Rancher>,
    pub marks: Vec<RancherMark>,
    pub snippets: Vec<Snippet>,
    pub tunnels: Vec<Tunnel>,
    pub sync_pairs: Vec<SyncPair>,
    pub log_sets: Vec<LogSet>,
    pub chats: Vec<Chat>,
    pub notify: Option<NotifySettings>,
    pub hosts: Vec<HostTrustRecord>,
    pub logins: Vec<SavedLogin>,
    pub look: Option<Look>,
}

fn is_plain<T: Default + PartialEq>(value: Option<&T>) -> bool {
    value.is_none_or(|value| *value == T::default())
}

impl Belongings {
    pub fn count(&self, section: BackupSection) -> usize {
        match section {
            BackupSection::Servers => self.servers.len(),
            BackupSection::Releases => self.apps.len(),
            BackupSection::Ranchers => self.ranchers.len(),
            BackupSection::Vpns => self.vpns.len() + self.destinations.len(),
            BackupSection::Snippets => self.snippets.len(),
            BackupSection::Tunnels => self.tunnels.len() + self.sync_pairs.len(),
            BackupSection::Watch => self.log_sets.len() + self.chats.len(),
            BackupSection::Hosts => self.hosts.len(),
            BackupSection::Look => usize::from(!is_plain(self.look.as_ref())),
        }
    }

    /// Leaves out what wasn't ticked.
    pub fn only(mut self, sections: &[BackupSection]) -> Self {
        for section in BackupSection::ALL {
            if sections.contains(&section) {
                continue;
            }
            match section {
                BackupSection::Servers => {
                    self.groups.clear();
                    self.tags.clear();
                    self.servers.clear();
                    self.on_connect.clear();
                }
                BackupSection::Releases => {
                    self.apps.clear();
                    self.logins.clear();
                }
                BackupSection::Ranchers => {
                    self.ranchers.clear();
                    self.marks.clear();
                }
                BackupSection::Vpns => {
                    self.vpns.clear();
                    self.destinations.clear();
                }
                BackupSection::Snippets => self.snippets.clear(),
                BackupSection::Tunnels => {
                    self.tunnels.clear();
                    self.sync_pairs.clear();
                }
                BackupSection::Watch => {
                    self.log_sets.clear();
                    self.chats.clear();
                    self.notify = None;
                }
                BackupSection::Hosts => self.hosts.clear(),
                BackupSection::Look => self.look = None,
            }
        }
        self
    }

    /// Where the secrets of everything in here are, with the id of what each belongs to.
    pub fn secret_refs(&self) -> Vec<(String, String)> {
        let servers = self.servers.iter().filter_map(|one| {
            // A private key stays where it is, and so does what opens it.
            let reference = one.credential_ref.clone()?;
            (one.auth_method != AuthMethod::PrivateKey).then(|| (one.id.to_string(), reference))
        });
        let ranchers = self
            .ranchers
            .iter()
            .filter_map(|one| Some((one.id.to_string(), one.token_ref.clone()?)));
        let chats = self
            .chats
            .iter()
            .map(|one| (one.id.to_string(), one.secret_ref.clone()));
        let logins = self
            .logins
            .iter()
            .map(|one| (one.id.to_string(), one.secret_ref.clone()));
        servers.chain(ranchers).chain(chats).chain(logins).collect()
    }

    /// Every place in the vault that something in here points to.
    pub fn references(&self) -> Vec<String> {
        let servers = self
            .servers
            .iter()
            .filter_map(|one| one.credential_ref.clone());
        let ranchers = self.ranchers.iter().filter_map(|one| one.token_ref.clone());
        let chats = self.chats.iter().map(|one| one.secret_ref.clone());
        let logins = self.logins.iter().map(|one| one.secret_ref.clone());
        let vpns = self
            .vpns
            .iter()
            .flat_map(|one| [one.key_ref.clone(), one.password_ref.clone()])
            .flatten();
        let all = servers.chain(ranchers).chain(chats).chain(logins);
        all.chain(vpns).collect()
    }

    fn mentions_vpns(&self) -> bool {
        !self.vpns.is_empty()
            || self.servers.iter().any(|one| one.vpn_id.is_some())
            || self.ranchers.iter().any(|one| one.vpn_id.is_some())
            || self.hosts.iter().any(|one| one.vpn_id.is_some())
    }
}

/// A password, token or link, for the item with this id.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CarriedSecret {
    pub owner: String,
    #[serde(serialize_with = "expose")]
    pub value: Secret,
}

/// Only for what is encrypted right afterwards.
fn expose<S: Serializer>(secret: &Secret, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(secret.expose())
}

/// What is inside the encrypted file.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupFile {
    pub version: u32,
    pub made_at: i64,
    #[serde(flatten)]
    pub holds: Belongings,
    pub secrets: Vec<CarriedSecret>,
}

pub fn unusable() -> AppError {
    AppError::new(
        ErrorCode::BackupInvalid,
        "This isn't a backup that Nex Remote can use.",
    )
}

impl BackupFile {
    pub fn new(holds: Belongings, secrets: Vec<CarriedSecret>, made_at: i64) -> Self {
        Self {
            version: if holds.mentions_vpns() {
                VERSION
            } else {
                VERSION_WITHOUT_VPNS
            },
            made_at,
            holds,
            secrets,
        }
    }

    pub fn read(json: &[u8]) -> AppResult<Self> {
        #[derive(Deserialize)]
        struct Version {
            version: u32,
        }
        let Version { version } = serde_json::from_slice(json).map_err(|_| unusable())?;
        if version > VERSION {
            return Err(AppError::new(
                ErrorCode::BackupInvalid,
                "This file comes from a newer version of Nex Remote. Update first.",
            ));
        }
        let mut file: Self = serde_json::from_slice(json).map_err(|error| {
            tracing::warn!(%error, "backup file rejected");
            unusable()
        })?;
        file.holds = file.holds.checked()?;
        Ok(file)
    }
}

impl Belongings {
    /// Holds a file to the rules for what the user types.
    fn checked(mut self) -> AppResult<Self> {
        for server in &mut self.servers {
            // A key file's place may only make sense on the computer it comes from.
            let mut input = server_input(server);
            input.auth_method = match input.auth_method {
                AuthMethod::PrivateKey => AuthMethod::Agent,
                method => method,
            };
            let input = input.validated()?;
            (server.name, server.hostname) = (input.name, input.hostname);
            (server.username, server.terminal_type) = (input.username, input.terminal_type);
            (server.notes, server.tag_ids) = (input.notes, input.tag_ids);
            server.vpn_id = input.vpn_id;
        }
        self.vpns = each(self.vpns, |mut one| {
            (one.content, _) = one.content.validated(None)?;
            Ok(one)
        })?;
        self.destinations = each(self.destinations, |mut one| {
            one.content = one.content.validated()?;
            Ok(one)
        })?;
        self.on_connect = each(self.on_connect, OnConnect::validated)?;
        self.snippets = each(self.snippets, |mut one| {
            one.content = one.content.validated()?;
            Ok(one)
        })?;
        self.tunnels = each(self.tunnels, |mut one| {
            one.content = one.content.validated()?;
            Ok(one)
        })?;
        self.sync_pairs = each(self.sync_pairs, |mut one| {
            one.content = one.content.validated()?;
            Ok(one)
        })?;
        self.log_sets = each(self.log_sets, |one| {
            let checked = LogSet::new(&one.name, one.places)?;
            Ok(LogSet {
                id: one.id,
                ..checked
            })
        })?;
        self.apps = each(self.apps, |app| {
            let share_id = app.share_id.clone();
            let mut checked = app_input(&app)?.validated(app.id)?;
            checked.share_id = share_id.filter(|id| uuid::Uuid::parse_str(id).is_ok());
            Ok(checked)
        })?;
        if self.look.is_some() || self.notify.is_some() {
            let Look {
                appearance,
                terminal,
                connection,
                history,
            } = self.look.clone().unwrap_or_default();
            let settings = AppSettings {
                appearance,
                terminal,
                connection,
                history,
                notify: self.notify.clone().unwrap_or_default(),
                ..AppSettings::default()
            };
            settings.validated()?;
        }
        Ok(self)
    }
}

fn each<T>(items: Vec<T>, check: impl Fn(T) -> AppResult<T>) -> AppResult<Vec<T>> {
    items.into_iter().map(check).collect()
}

fn server_input(server: &ServerProfile) -> ServerInput {
    let server = server.clone();
    ServerInput {
        group_id: server.group_id,
        name: server.name,
        environment: server.environment,
        is_pinned: server.is_pinned,
        keeps_work: server.keeps_work,
        hostname: server.hostname,
        port: server.port,
        username: server.username,
        auth_method: server.auth_method,
        identity_path: server.identity_path,
        jump_server_id: server.jump_server_id,
        vpn_id: server.vpn_id,
        connect_timeout: server.connect_timeout,
        keepalive_interval: server.keepalive_interval,
        terminal_type: server.terminal_type,
        notes: server.notes,
        tag_ids: server.tag_ids,
    }
}

fn app_input(app: &ReleaseApp) -> AppResult<ReleaseAppInput> {
    let json = serde_json::to_value(app).map_err(|_| AppError::internal())?;
    serde_json::from_value(json).map_err(|_| unusable())
}

/* The passphrase */

/// From 0 to 4. The UI shows it with the same rules.
pub fn passphrase_strength(passphrase: &str) -> usize {
    let length = passphrase.chars().count();
    let has = |test: fn(char) -> bool| passphrase.chars().any(test);
    let words = passphrase.split_whitespace().count();
    usize::from(length >= MIN_PASSPHRASE)
        + usize::from(length >= 16)
        + usize::from(has(|c| !c.is_alphanumeric()) || words >= 4)
        + usize::from(length >= 20 || (has(|c| c.is_ascii_digit()) && has(char::is_alphabetic)))
}

pub fn check_passphrase(passphrase: &Secret) -> AppResult<()> {
    let text = passphrase.expose();
    if text.chars().count() < MIN_PASSPHRASE || passphrase_strength(text) < 2 {
        return Err(AppError::validation("Choose a stronger passphrase."));
    }
    Ok(())
}

/* Joining a file with this computer */

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum BackupChoice {
    Mine,
    File,
    /// Only for servers.
    Both,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ClashKind {
    Server,
    Vpn,
    Destination,
    App,
    Mark,
    Snippet,
    Tunnel,
    Sync,
    LogSet,
    Chat,
    Notify,
    Look,
}

text_enum!(
    /// What differs. The UI names it.
    ClashField {
        Address => "address",
        Jump => "jump",
        Vpn => "vpn",
        SignIn => "signIn",
        Key => "key",
        Environment => "environment",
        Notes => "notes",
        Commands => "commands",
        Command => "command",
        Route => "route",
        Folder => "folder",
        Server => "server",
        RunAs => "runAs",
        Branch => "branch",
        Image => "image",
        TagRule => "tagRule",
        Steps => "steps",
        Environments => "environments",
    }
);

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClashChange {
    pub field: ClashField,
    /// The environment of a release setup that has several.
    pub part: Option<String>,
    /// Empty when there is nothing.
    pub here: String,
    pub file: String,
}

/// Something that is on this computer and in the file, but not the same.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackupClash {
    pub id: String,
    pub kind: ClashKind,
    pub name: String,
    /// Empty when the difference isn't one that fits in a line.
    pub changes: Vec<ClashChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackupCount {
    pub section: BackupSection,
    pub added: usize,
    pub same: usize,
    pub different: usize,
}

/// What is left for the user afterwards, by name.
#[derive(Debug, Clone, PartialEq, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackupTodo {
    /// Servers whose key file isn't on this computer.
    pub keys: Vec<String>,
    /// Servers that ask for their password on the first connection.
    pub passwords: Vec<String>,
    pub tokens: Vec<String>,
    pub chats: Vec<String>,
    /// Release setups whose commands have to be read before the first run.
    pub reviews: Vec<String>,
    /// Folder pairs whose folder isn't on this computer.
    pub folders: Vec<String>,
    /// Servers that run commands by themselves on connecting.
    pub commands: Vec<String>,
    /// VPNs that need their file or key again.
    pub vpns: Vec<String>,
    /// Servers, Ranchers and destinations whose VPN is neither here nor in the file.
    pub without_vpn: Vec<String>,
    /// Left out, because a server or Rancher they use is neither here nor in the file.
    pub skipped: Vec<String>,
    /// Hosts with another fingerprint here. The one on this computer stays.
    pub hosts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BackupPreview {
    #[ts(type = "number")]
    pub made_at: i64,
    pub counts: Vec<BackupCount>,
    pub clashes: Vec<BackupClash>,
    pub todo: BackupTodo,
}

/// What an import adds, to take out again when it is undone.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Added {
    pub groups: Vec<GroupId>,
    pub tags: Vec<TagId>,
    pub vpns: Vec<VpnId>,
    pub destinations: Vec<DestinationId>,
    pub servers: Vec<ServerId>,
    /// Commands on connect of servers that were here before.
    pub on_connect: Vec<ServerId>,
    pub apps: Vec<ReleaseAppId>,
    pub ranchers: Vec<RancherId>,
    pub marks: Vec<RancherMark>,
    pub snippets: Vec<SnippetId>,
    pub tunnels: Vec<TunnelId>,
    pub sync_pairs: Vec<SyncPairId>,
    pub log_sets: Vec<LogSetId>,
    pub chats: Vec<ChatId>,
    pub hosts: Vec<TrustRecordId>,
    pub logins: Vec<SavedLoginId>,
}

/// The result of joining: what to save, and how to go back.
#[derive(Debug, Clone)]
pub struct Merge {
    pub save: Belongings,
    pub before: Belongings,
    pub added: Added,
    pub secrets: HashMap<String, Secret>,
    pub preview: BackupPreview,
}

type Names = HashMap<String, String>;

/// Finds what the file and this computer both have under different ids, by name.
struct Pairs {
    names: Names,
    taken: HashSet<String>,
}

impl Pairs {
    fn add<T, I: ToString + PartialEq>(
        &mut self,
        file: &[T],
        here: &[T],
        id: impl Fn(&T) -> I,
        is_same: impl Fn(&T, &T, &Names) -> bool,
    ) {
        for one in here {
            if file.iter().any(|other| id(other) == id(one)) {
                self.taken.insert(id(one).to_string());
            }
        }
        for one in file {
            if here.iter().any(|other| id(other) == id(one)) {
                continue;
            }
            let twin = here.iter().find(|other| {
                !self.taken.contains(&id(other).to_string()) && is_same(one, other, &self.names)
            });
            if let Some(twin) = twin {
                self.taken.insert(id(twin).to_string());
                self.names.insert(id(one).to_string(), id(twin).to_string());
            }
        }
    }
}

fn is_named(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

/// Changes ids wherever they stand. They are unique, so no other text can be meant.
fn rename(value: &mut Value, names: &Names) {
    match value {
        Value::String(text) => {
            if let Some(name) = names.get(text) {
                text.clone_from(name);
            }
        }
        Value::Array(items) => items.iter_mut().for_each(|item| rename(item, names)),
        Value::Object(fields) => fields.values_mut().for_each(|item| rename(item, names)),
        _ => {}
    }
}

/// The groups with parents before their children. Those that lead nowhere move to the top.
fn in_order(mut groups: Vec<ServerGroup>, here: &[ServerGroup]) -> Vec<ServerGroup> {
    let mut ordered: Vec<ServerGroup> = Vec::with_capacity(groups.len());
    while !groups.is_empty() {
        let is_ready = |group: &ServerGroup| {
            group.parent_id.is_none_or(|parent| {
                let is_parent = |one: &ServerGroup| one.id == parent;
                ordered.iter().any(is_parent) || here.iter().any(is_parent)
            })
        };
        let (ready, rest): (Vec<_>, Vec<_>) = groups.into_iter().partition(is_ready);
        groups = rest;
        if ready.is_empty() {
            groups[0].parent_id = None;
        }
        ordered.extend(ready);
    }
    ordered
}

struct Sorted<T> {
    new: Vec<T>,
    /// Here first.
    different: Vec<(T, T)>,
    same: Vec<T>,
}

fn sort<T: Clone>(
    file: Vec<T>,
    here: &[T],
    is_one: impl Fn(&T, &T) -> bool,
    is_same: impl Fn(&T, &T) -> bool,
) -> Sorted<T> {
    let mut sorted = Sorted {
        new: Vec::new(),
        different: Vec::new(),
        same: Vec::new(),
    };
    for one in file {
        match here.iter().find(|other| is_one(other, &one)) {
            None => sorted.new.push(one),
            Some(other) if is_same(other, &one) => sorted.same.push(other.clone()),
            Some(other) => sorted.different.push((other.clone(), one)),
        }
    }
    sorted
}

struct Joining<'a> {
    choices: &'a HashMap<String, BackupChoice>,
    save: Belongings,
    before: Belongings,
    added: Added,
    clashes: Vec<BackupClash>,
    todo: BackupTodo,
    counts: HashMap<BackupSection, (usize, usize, usize)>,
}

impl Joining<'_> {
    fn count<T>(&mut self, section: BackupSection, sorted: &Sorted<T>) {
        let (added, same, different) = self.counts.entry(section).or_default();
        *added += sorted.new.len();
        *same += sorted.same.len();
        *different += sorted.different.len();
    }

    /// Notes a difference and says what the user chose. Until then, this computer's stays.
    fn clash(
        &mut self,
        id: &impl ToString,
        kind: ClashKind,
        name: &str,
        changes: Vec<ClashChange>,
    ) -> BackupChoice {
        let id = id.to_string();
        let choice = self.choices.get(&id).copied().unwrap_or(BackupChoice::Mine);
        self.clashes.push(BackupClash {
            id,
            kind,
            name: name.to_owned(),
            changes,
        });
        choice
    }

    /// For items that are saved whole, one by one.
    #[allow(clippy::too_many_arguments)]
    fn join<T: Clone, I: ToString + PartialEq>(
        &mut self,
        section: BackupSection,
        kind: ClashKind,
        (file, here): (Vec<T>, &[T]),
        id: impl Fn(&T) -> I,
        name: impl Fn(&T) -> String,
        is_same: impl Fn(&T, &T) -> bool,
        changes: impl Fn(&T, &T) -> Vec<ClashChange>,
        lists: impl Fn(&mut Belongings) -> &mut Vec<T>,
        added: impl Fn(&mut Added) -> &mut Vec<I>,
    ) {
        let sorted = sort(file, here, |a, b| id(a) == id(b), is_same);
        self.count(section, &sorted);
        for (mine, theirs) in sorted.different {
            let choice = self.clash(&id(&mine), kind, &name(&mine), changes(&mine, &theirs));
            if choice != BackupChoice::Mine {
                lists(&mut self.before).push(mine);
                lists(&mut self.save).push(theirs);
            }
        }
        for one in sorted.new {
            added(&mut self.added).push(id(&one));
            lists(&mut self.save).push(one);
        }
    }
}

struct Changes(Vec<ClashChange>);

impl Changes {
    fn add(&mut self, field: ClashField, part: Option<&str>, here: String, file: String) {
        if here != file {
            self.0.push(ClashChange {
                field,
                part: part.map(str::to_owned),
                here,
                file,
            });
        }
    }
}

fn address(server: &ServerProfile) -> String {
    let host = if server.hostname.contains(':') {
        format!("[{}]", server.hostname)
    } else {
        server.hostname.clone()
    };
    let port = match server.port {
        22 => String::new(),
        port => format!(":{port}"),
    };
    format!("{}@{host}{port}", server.username)
}

fn step_text(step: &Step) -> String {
    match step {
        Step::Pull => "pull".into(),
        Step::Push => "push".into(),
        Step::Build { command, .. } | Step::Command { command, .. } => command.clone(),
        Step::Ask { message } => message.clone(),
        Step::Deploy { targets, .. } => {
            let place = |target: &DeployTarget| {
                format!("{}/{}", target.workload.namespace, target.workload.name)
            };
            let places: Vec<_> = targets.iter().map(place).collect();
            format!("deploy {}", places.join(", "))
        }
    }
}

/// The steps that are not the same on both sides.
fn step_texts(here: &[Step], file: &[Step]) -> (String, String) {
    let start = here.iter().zip(file).take_while(|(a, b)| a == b).count();
    let (here, file) = (&here[start..], &file[start..]);
    let ends = here.iter().rev().zip(file.iter().rev());
    let end = ends.take_while(|(a, b)| a == b).count();
    let text = |steps: &[Step]| {
        let lines: Vec<_> = steps[..steps.len() - end].iter().map(step_text).collect();
        lines.join("\n")
    };
    (text(here), text(file))
}

fn app_changes(
    here: &ReleaseApp,
    file: &ReleaseApp,
    server_name: impl Fn(ServerId) -> String,
) -> Vec<ClashChange> {
    let mut changes = Changes(Vec::new());
    let server = |app: &ReleaseApp| app.server_id.map(&server_name).unwrap_or_default();
    changes.add(ClashField::Server, None, server(here), server(file));
    let account = |run_as: &Option<RunAs>| {
        run_as
            .as_ref()
            .map_or_else(String::new, |one| one.user.clone())
    };
    changes.add(
        ClashField::RunAs,
        None,
        account(&here.run_as),
        account(&file.run_as),
    );
    let names = |tracks: &[Track]| {
        let names: Vec<_> = tracks.iter().map(|track| track.name.as_str()).collect();
        names.join(", ")
    };
    changes.add(
        ClashField::Environments,
        None,
        names(&here.tracks),
        names(&file.tracks),
    );
    for track in &file.tracks {
        let Some(mine) = here.tracks.iter().find(|one| one.id == track.id) else {
            continue;
        };
        let part = Some(track.name.as_str()).filter(|name| !name.is_empty());
        let mut add = |field, here: &str, file: &str| {
            changes.add(field, part, here.to_owned(), file.to_owned());
        };
        add(ClashField::Folder, &mine.folder, &track.folder);
        add(ClashField::Branch, &mine.branch, &track.branch);
        add(ClashField::Image, &mine.image, &track.image);
        add(
            ClashField::TagRule,
            mine.tag_rule.as_str(),
            track.tag_rule.as_str(),
        );
        let (here, file) = step_texts(&mine.steps, &track.steps);
        add(ClashField::Steps, &here, &file);
    }
    changes.0
}

fn app_places(app: &ReleaseApp) -> (HashSet<ServerId>, HashSet<RancherId>) {
    let steps = || app.tracks.iter().flat_map(|track| &track.steps);
    let servers = steps().filter_map(|step| match step {
        Step::Build { server_id, .. } | Step::Command { server_id, .. } => *server_id,
        _ => None,
    });
    let ranchers = steps()
        .flat_map(Step::targets)
        .map(|target| target.workload.rancher_id);
    (servers.chain(app.server_id).collect(), ranchers.collect())
}

/// Joins a file with what is on this computer. The same input gives the same answer, so what the
/// user was shown is what is saved.
pub fn merge(
    file: BackupFile,
    here: &Belongings,
    choices: &HashMap<String, BackupChoice>,
) -> AppResult<Merge> {
    let BackupFile {
        made_at,
        mut holds,
        secrets,
        ..
    } = file;

    /* The same things under one id */
    let mut pairs = Pairs {
        names: Names::new(),
        taken: HashSet::new(),
    };
    holds.groups = in_order(holds.groups, &[]);
    pairs.add(
        &holds.groups,
        &here.groups,
        |one| one.id,
        |one, other, names| {
            let parent = one.parent_id.map(|id| {
                let id = id.to_string();
                names.get(&id).cloned().unwrap_or(id)
            });
            is_named(&one.name, &other.name) && parent == other.parent_id.map(|id| id.to_string())
        },
    );
    pairs.add(
        &holds.tags,
        &here.tags,
        |one| one.id,
        |one, other, _| is_named(&one.name, &other.name),
    );
    pairs.add(
        &holds.vpns,
        &here.vpns,
        |one| one.id,
        |one, other, _| is_named(&one.content.name, &other.content.name),
    );
    pairs.add(
        &holds.servers,
        &here.servers,
        |one| one.id,
        |one, other, _| is_named(&one.name, &other.name),
    );
    pairs.add(
        &holds.ranchers,
        &here.ranchers,
        |one| one.id,
        |one, other, _| one.address == other.address,
    );
    pairs.add(
        &holds.snippets,
        &here.snippets,
        |one| one.id,
        |one, other, _| is_named(&one.content.name, &other.content.name),
    );
    pairs.add(
        &holds.tunnels,
        &here.tunnels,
        |one| one.id,
        |one, other, _| is_named(&one.content.route.name, &other.content.route.name),
    );
    pairs.add(
        &holds.sync_pairs,
        &here.sync_pairs,
        |one| one.id,
        |one, other, _| is_named(&one.content.name, &other.content.name),
    );
    pairs.add(
        &holds.log_sets,
        &here.log_sets,
        |one| one.id,
        |one, other, _| is_named(&one.name, &other.name),
    );
    pairs.add(
        &holds.chats,
        &here.chats,
        |one| one.id,
        |one, other, _| one.service == other.service && is_named(&one.name, &other.name),
    );
    pairs.add(
        &holds.apps,
        &here.apps,
        |one| one.id,
        |one, other, _| {
            (one.share_id.is_some() && one.share_id == other.share_id)
                || is_named(&one.name, &other.name)
        },
    );
    for app in &holds.apps {
        let id = app.id.to_string();
        let id = pairs.names.get(&id).cloned().unwrap_or(id);
        if let Some(mine) = here.apps.iter().find(|one| one.id.to_string() == id) {
            pairs.add(
                &app.tracks,
                &mine.tracks,
                |one| one.id,
                |one, other, _| is_named(&one.name, &other.name),
            );
        }
    }
    let names = pairs.names;
    let mut json = serde_json::to_value(&holds).map_err(|_| AppError::internal())?;
    rename(&mut json, &names);
    let holds: Belongings = serde_json::from_value(json).map_err(|_| unusable())?;
    let mut secrets: HashMap<String, Secret> = secrets
        .into_iter()
        .map(|one| {
            (
                names.get(&one.owner).cloned().unwrap_or(one.owner),
                one.value,
            )
        })
        .collect();

    let mut joining = Joining {
        choices,
        save: Belongings::default(),
        before: Belongings::default(),
        added: Added::default(),
        clashes: Vec::new(),
        todo: BackupTodo::default(),
        counts: HashMap::new(),
    };

    /* VPNs, before what goes through them */
    let mut vpns = holds.vpns;
    for vpn in &mut vpns {
        // Nothing secret goes to another gateway than the one it was given for.
        let mine = here.vpns.iter().find(|one| one.id == vpn.id);
        if let Some(mine) = mine.filter(|mine| mine.content.connects_like(&vpn.content)) {
            vpn.key_ref.clone_from(&mine.key_ref);
            vpn.password_ref.clone_from(&mine.password_ref);
            vpn.trust.clone_from(&mine.trust);
        }
    }
    joining.join(
        BackupSection::Vpns,
        ClashKind::Vpn,
        (vpns, &here.vpns),
        |one| one.id,
        |one| one.content.name.clone(),
        |a, b| a.content == b.content,
        |a, b| {
            let mut changes = Changes(Vec::new());
            let gateway = |one: &Vpn| format!("{}:{}", one.content.gateway, one.content.port);
            changes.add(ClashField::Address, None, gateway(a), gateway(b));
            changes.0
        },
        |all| &mut all.vpns,
        |added| &mut added.vpns,
    );
    let vpn_names: HashMap<VpnId, String> = here
        .vpns
        .iter()
        .chain(&joining.save.vpns)
        .map(|one| (one.id, one.content.name.clone()))
        .collect();
    let vpn_name = |id: VpnId| vpn_names.get(&id).cloned().unwrap_or_else(|| "?".into());
    joining.join(
        BackupSection::Vpns,
        ClashKind::Destination,
        (holds.destinations, &here.destinations),
        |one| one.id,
        |one| one.content.name.clone(),
        |a, b| a.content == b.content,
        |a, b| {
            let mut changes = Changes(Vec::new());
            let route = |one: &Destination| {
                let DestinationInput {
                    host,
                    port,
                    local_port,
                    ..
                } = &one.content;
                let here = local_port.map(|port| format!("127.0.0.1:{port} "));
                format!("{}{host}:{port}", here.unwrap_or_default())
            };
            changes.add(ClashField::Route, None, route(a), route(b));
            let vpn = |one: &Destination| vpn_name(one.content.vpn_id);
            changes.add(ClashField::Vpn, None, vpn(a), vpn(b));
            changes.0
        },
        |all| &mut all.destinations,
        |added| &mut added.destinations,
    );

    /* Servers, with what belongs to them */
    let groups = sort(
        in_order(holds.groups, &here.groups),
        &here.groups,
        |a, b| a.id == b.id,
        |_, _| true,
    );
    let tags = sort(holds.tags, &here.tags, |a, b| a.id == b.id, |_, _| true);
    joining.added.groups = groups.new.iter().map(|one| one.id).collect();
    joining.added.tags = tags.new.iter().map(|one| one.id).collect();
    joining.save.groups = groups.new;
    joining.save.tags = tags.new;
    let group_ids: HashSet<_> = here
        .groups
        .iter()
        .chain(&joining.save.groups)
        .map(|one| one.id)
        .collect();
    let tag_ids: HashSet<_> = here
        .tags
        .iter()
        .chain(&joining.save.tags)
        .map(|one| one.id)
        .collect();
    let mut all_servers: HashMap<ServerId, ServerProfile> = here
        .servers
        .iter()
        .map(|one| (one.id, one.clone()))
        .collect();
    let mut names: HashMap<ServerId, String> = here
        .servers
        .iter()
        .map(|one| (one.id, one.name.clone()))
        .collect();
    let mut servers = holds.servers;
    for server in &mut servers {
        server.group_id = server.group_id.filter(|id| group_ids.contains(id));
        server.tag_ids.retain(|id| tag_ids.contains(id));
        names.insert(server.id, server.name.clone());
        all_servers
            .entry(server.id)
            .or_insert_with(|| server.clone());
    }
    let server_name = |id: ServerId| names.get(&id).cloned().unwrap_or_default();
    let commands_of = |all: &[OnConnect], id: ServerId| {
        let found = all.iter().find(|one| one.server_id == id).cloned();
        found.filter(|one| !one.commands.is_empty())
    };
    let is_same_server = |a: &ServerProfile, b: &ServerProfile| {
        server_changes(a, b, server_name, vpn_name).is_empty()
            && a.connect_timeout == b.connect_timeout
            && a.keepalive_interval == b.keepalive_interval
            && a.terminal_type == b.terminal_type
            && a.keeps_work == b.keeps_work
            && commands_of(&here.on_connect, a.id) == commands_of(&holds.on_connect, b.id)
    };
    let sorted = sort(servers, &here.servers, |a, b| a.id == b.id, is_same_server);
    joining.count(BackupSection::Servers, &sorted);
    let mut taken_names: Vec<String> = here.servers.iter().map(|one| one.name.clone()).collect();
    for (mine, theirs) in sorted.different {
        let (own, new) = (
            commands_of(&here.on_connect, mine.id),
            commands_of(&holds.on_connect, mine.id),
        );
        let mut changes = Changes(server_changes(&mine, &theirs, server_name, vpn_name));
        let lines = |one: &Option<OnConnect>| {
            one.as_ref()
                .map_or_else(String::new, |one| one.commands.join("\n"))
        };
        changes.add(ClashField::Commands, None, lines(&own), lines(&new));
        match joining.clash(&mine.id, ClashKind::Server, &mine.name, changes.0) {
            BackupChoice::Mine => {}
            BackupChoice::File => {
                if own != new {
                    match own {
                        Some(own) => joining.before.on_connect.push(own),
                        None => joining.added.on_connect.push(mine.id),
                    }
                    joining.save.on_connect.push(new.unwrap_or(OnConnect {
                        server_id: mine.id,
                        commands: Vec::new(),
                        after_reconnect: false,
                        in_splits: false,
                    }));
                }
                // A password never goes to another place than the one it was given for.
                let is_there = address(&mine) == address(&theirs) && mine.vpn_id == theirs.vpn_id;
                let kept = (is_there && mine.auth_method == theirs.auth_method)
                    .then(|| mine.credential_ref.clone())
                    .flatten();
                let server = ServerProfile {
                    group_id: mine.group_id,
                    is_pinned: mine.is_pinned,
                    tag_ids: mine.tag_ids.clone(),
                    created_at: mine.created_at,
                    credential_ref: kept,
                    ..theirs
                };
                all_servers.insert(server.id, server.clone());
                joining.before.servers.push(mine);
                joining.save.servers.push(server);
            }
            BackupChoice::Both => {
                let id = ServerId::new();
                let secret = secrets.remove(&mine.id.to_string());
                if let Some(secret) = secret {
                    secrets.insert(id.to_string(), secret);
                }
                if let Some(new) = new {
                    joining.save.on_connect.push(OnConnect {
                        server_id: id,
                        ..new
                    });
                }
                let server = ServerProfile {
                    id,
                    name: free_name(&theirs.name, &taken_names),
                    ..theirs
                };
                taken_names.push(server.name.clone());
                all_servers.insert(id, server.clone());
                joining.added.servers.push(id);
                joining.save.servers.push(server);
            }
        }
    }
    for server in sorted.same {
        // The file may know a password that this computer doesn't.
        if server.credential_ref.is_none() && secrets.contains_key(&server.id.to_string()) {
            joining.before.servers.push(server.clone());
            joining.save.servers.push(server);
        }
    }
    for server in sorted.new {
        if let Some(new) = commands_of(&holds.on_connect, server.id) {
            joining.save.on_connect.push(new);
        }
        joining.added.servers.push(server.id);
        joining.save.servers.push(server);
    }
    for server in &joining.save.servers {
        let jump_of = |id: ServerId| match all_servers.get(&id) {
            Some(server) => Ok(server.jump_server_id),
            None => Err(unusable()),
        };
        check_jumps(server.id, server.jump_server_id, jump_of)?;
    }

    /* Rancher */
    let known = sort(
        holds.ranchers,
        &here.ranchers,
        |a, b| a.id == b.id,
        |_, _| true,
    );
    joining.count(BackupSection::Ranchers, &known);
    for rancher in known.same {
        if rancher.token_ref.is_none() && secrets.contains_key(&rancher.id.to_string()) {
            joining.before.ranchers.push(rancher.clone());
            joining.save.ranchers.push(rancher);
        }
    }
    joining.added.ranchers = known.new.iter().map(|one| one.id).collect();
    joining.save.ranchers.extend(known.new);
    let rancher_ids: HashSet<_> = here
        .ranchers
        .iter()
        .chain(&joining.save.ranchers)
        .map(|one| one.id)
        .collect();
    let mark_id = |one: &RancherMark| {
        let NamespaceMark {
            cluster, namespace, ..
        } = &one.mark;
        format!("{}/{cluster}/{namespace}", one.rancher_id)
    };
    let mut marks = holds.marks;
    marks.retain(|one| rancher_ids.contains(&one.rancher_id));
    let marks = sort(
        marks,
        &here.marks,
        |a, b| mark_id(a) == mark_id(b),
        |a, b| a == b,
    );
    for (mine, theirs) in marks.different {
        let mut changes = Changes(Vec::new());
        changes.add(
            ClashField::Environment,
            None,
            mine.mark.environment.as_str().into(),
            theirs.mark.environment.as_str().into(),
        );
        let name = mine.mark.namespace.clone();
        let choice = joining.clash(&mark_id(&mine), ClashKind::Mark, &name, changes.0);
        joining.counts.entry(BackupSection::Ranchers).or_default().2 += 1;
        if choice != BackupChoice::Mine {
            joining.before.marks.push(mine);
            joining.save.marks.push(theirs);
        }
    }
    joining.added.marks.clone_from(&marks.new);
    joining.save.marks.extend(marks.new);

    /* What uses servers and Ranchers */
    let has_server = |id: ServerId| all_servers.contains_key(&id);
    let mut skipped = Vec::new();
    let mut keep = |is_whole: bool, name: &str| {
        if !is_whole {
            skipped.push(name.to_owned());
        }
        is_whole
    };
    let mut apps = holds.apps;
    apps.retain(|app| {
        let (servers, ranchers) = app_places(app);
        let is_whole = servers.into_iter().all(has_server)
            && ranchers.iter().all(|id| rancher_ids.contains(id));
        keep(is_whole, &app.name)
    });
    let mut tunnels = holds.tunnels;
    tunnels.retain(|one| keep(has_server(one.content.server_id), &one.content.route.name));
    let mut sync_pairs = holds.sync_pairs;
    sync_pairs.retain(|one| keep(has_server(one.content.server_id), &one.content.name));
    let mut log_sets = holds.log_sets;
    log_sets.retain(|set| {
        let has_place = |place: &LogPlace| match place {
            LogPlace::Service { server_id, .. }
            | LogPlace::File { server_id, .. }
            | LogPlace::Container { server_id, .. } => has_server(*server_id),
            LogPlace::Pods { workload } => rancher_ids.contains(&workload.rancher_id),
        };
        keep(set.places.iter().all(has_place), &set.name)
    });
    joining.todo.skipped = skipped;

    let shared: HashSet<_> = here
        .apps
        .iter()
        .filter_map(|one| Some((one.share_id.clone()?, one.id)))
        .collect();
    for app in &mut apps {
        app.needs_review = true;
        let is_other = |id: &String| {
            shared
                .iter()
                .any(|(one, app_id)| one == id && *app_id != app.id)
        };
        if app.share_id.as_ref().is_some_and(is_other) {
            app.share_id = None;
        }
    }
    joining.join(
        BackupSection::Releases,
        ClashKind::App,
        (apps, &here.apps),
        |one| one.id,
        |one| one.name.clone(),
        |a, b| {
            is_named(&a.name, &b.name)
                && a.server_id == b.server_id
                && a.run_as == b.run_as
                && a.tracks == b.tracks
        },
        |a, b| app_changes(a, b, server_name),
        |all| &mut all.apps,
        |added| &mut added.apps,
    );
    joining.todo.reviews = joining
        .save
        .apps
        .iter()
        .map(|one| one.name.clone())
        .collect();
    joining.join(
        BackupSection::Snippets,
        ClashKind::Snippet,
        (holds.snippets, &here.snippets),
        |one| one.id,
        |one| one.content.name.clone(),
        |a, b| a.content == b.content,
        |a, b| {
            let mut changes = Changes(Vec::new());
            let text = |one: &Snippet| one.content.command_text.clone();
            changes.add(ClashField::Command, None, text(a), text(b));
            let notes = |one: &Snippet| one.content.description.clone().unwrap_or_default();
            changes.add(ClashField::Notes, None, notes(a), notes(b));
            changes.0
        },
        |all| &mut all.snippets,
        |added| &mut added.snippets,
    );
    joining.join(
        BackupSection::Tunnels,
        ClashKind::Tunnel,
        (tunnels, &here.tunnels),
        |one| one.id,
        |one| one.content.route.name.clone(),
        |a, b| a.content == b.content,
        |a, b| {
            let mut changes = Changes(Vec::new());
            let route = |one: &Tunnel| {
                let route = &one.content.route;
                let target = route.target.as_ref();
                let target = target.map(|to| format!(" {}:{}", to.host, to.port));
                format!(
                    "{} {}{}",
                    route.kind.as_str(),
                    route.listen_port,
                    target.unwrap_or_default()
                )
            };
            changes.add(ClashField::Route, None, route(a), route(b));
            let server = |one: &Tunnel| server_name(one.content.server_id);
            changes.add(ClashField::Server, None, server(a), server(b));
            changes.0
        },
        |all| &mut all.tunnels,
        |added| &mut added.tunnels,
    );
    for pair in &mut sync_pairs {
        let mine = here.sync_pairs.iter().find(|one| one.id == pair.id);
        pair.last_synced_at = mine.and_then(|one| one.last_synced_at);
    }
    joining.join(
        BackupSection::Tunnels,
        ClashKind::Sync,
        (sync_pairs, &here.sync_pairs),
        |one| one.id,
        |one| one.content.name.clone(),
        |a, b| a == b,
        |a, b| {
            let mut changes = Changes(Vec::new());
            changes.add(
                ClashField::Folder,
                None,
                a.local_path.clone(),
                b.local_path.clone(),
            );
            let place = |one: &SyncPair| {
                let server = server_name(one.content.server_id);
                format!("{server}:{}", one.content.remote_path)
            };
            changes.add(ClashField::Server, None, place(a), place(b));
            changes.0
        },
        |all| &mut all.sync_pairs,
        |added| &mut added.sync_pairs,
    );
    joining.join(
        BackupSection::Watch,
        ClashKind::LogSet,
        (log_sets, &here.log_sets),
        |one| one.id,
        |one| one.name.clone(),
        |a, b| a.places == b.places,
        |_, _| Vec::new(),
        |all| &mut all.log_sets,
        |added| &mut added.log_sets,
    );
    let mut chats = holds.chats;
    for chat in &mut chats {
        let mine = here.chats.iter().find(|one| one.id == chat.id);
        chat.secret_ref = mine.map_or_else(
            || format!("chat/{}", chat.id),
            |mine| mine.secret_ref.clone(),
        );
    }
    joining.join(
        BackupSection::Watch,
        ClashKind::Chat,
        (chats, &here.chats),
        |one| one.id,
        |one| one.name.clone(),
        |a, b| a == b,
        |_, _| Vec::new(),
        |all| &mut all.chats,
        |added| &mut added.chats,
    );

    /* Settings. What was never changed here gives way without a question. */
    if let Some(theirs) = holds.notify {
        let mine = here.notify.clone().unwrap_or_default();
        let is_free = mine == NotifySettings::default();
        let is_taken = mine != theirs
            && (is_free
                || joining.clash(&"notify", ClashKind::Notify, "", Vec::new())
                    != BackupChoice::Mine);
        if is_taken {
            joining.before.notify = Some(mine);
            joining.save.notify = Some(theirs);
        }
    }
    if let Some(theirs) = holds.look {
        let mine = here.look.clone().unwrap_or_default();
        let is_free = mine == Look::default();
        let count = joining.counts.entry(BackupSection::Look).or_default();
        match (mine == theirs, is_free) {
            (true, _) => count.1 += 1,
            (_, true) => count.0 += 1,
            _ => count.2 += 1,
        }
        let is_taken = mine != theirs
            && (is_free
                || joining.clash(&"look", ClashKind::Look, "", Vec::new()) != BackupChoice::Mine);
        if is_taken {
            joining.before.look = Some(mine);
            joining.save.look = Some(theirs);
        }
    }

    /* Fingerprints. One that differs is never replaced: that is what a false server looks like. */
    for mut host in holds.hosts {
        let count = joining.counts.entry(BackupSection::Hosts).or_default();
        let mut known = here
            .hosts
            .iter()
            .filter(|one| one.hostname == host.hostname && one.port == host.port)
            .filter(|one| one.vpn_id == host.vpn_id);
        let twin = known.clone().find(|one| one.key == host.key);
        if twin.is_some_and(|one| one.status == host.status) {
            count.1 += 1;
        } else if twin.is_some() || known.any(|one| one.status != TrustStatus::Pending) {
            count.2 += 1;
            if !joining.todo.hosts.contains(&host.hostname) {
                joining.todo.hosts.push(host.hostname);
            }
        } else {
            count.0 += 1;
            host.id = TrustRecordId::new();
            host.server_id = host.server_id.filter(|id| has_server(*id));
            joining.added.hosts.push(host.id);
            joining.save.hosts.push(host);
        }
    }

    /* Answers that were kept. One given here stays. */
    for login in holds.logins {
        let is_known = here.logins.iter().any(|one| {
            one.id == login.id
                || (one.server_id == login.server_id
                    && one.asker == login.asker
                    && one.question == login.question)
        });
        let has_answer = secrets.contains_key(&login.id.to_string());
        if !is_known && has_answer && has_server(login.server_id) {
            joining.added.logins.push(login.id);
            joining.save.logins.push(login);
        }
    }

    let todo = &mut joining.todo;
    let lacks = |id: String| !secrets.contains_key(&id);
    for server in &joining.save.servers {
        let asks = matches!(
            server.auth_method,
            AuthMethod::Password | AuthMethod::KeyboardInteractive
        );
        if asks && server.credential_ref.is_none() && lacks(server.id.to_string()) {
            todo.passwords.push(server.name.clone());
        }
    }
    let commands = joining.save.on_connect.iter();
    let named = |id: ServerId| {
        let saved = joining.save.servers.iter().find(|one| one.id == id);
        saved.map_or_else(|| server_name(id), |one| one.name.clone())
    };
    todo.commands = commands
        .filter(|one| !one.commands.is_empty())
        .map(|one| named(one.server_id))
        .collect();
    for rancher in &joining.save.ranchers {
        if rancher.token_ref.is_none() && lacks(rancher.id.to_string()) {
            todo.tokens.push(rancher.address.as_str().to_owned());
        }
    }
    let needs_key = |one: &&Vpn| one.key_ref.is_none() && one.content.needs_key();
    let names = joining.save.vpns.iter().filter(needs_key);
    todo.vpns = names.map(|one| one.content.name.clone()).collect();
    let is_lost = |id: Option<VpnId>| id.is_some_and(|id| !vpn_names.contains_key(&id));
    for server in &joining.save.servers {
        if is_lost(server.vpn_id) {
            todo.without_vpn.push(server.name.clone());
        }
    }
    for rancher in &joining.save.ranchers {
        if is_lost(rancher.vpn_id) {
            todo.without_vpn.push(rancher.address.as_str().to_owned());
        }
    }
    for destination in &joining.save.destinations {
        if is_lost(Some(destination.content.vpn_id)) {
            todo.without_vpn.push(destination.content.name.clone());
        }
    }
    for chat in &joining.save.chats {
        if joining.added.chats.contains(&chat.id) && lacks(chat.id.to_string()) {
            todo.chats.push(chat.name.clone());
        }
    }

    let counts = BackupSection::ALL
        .into_iter()
        .filter_map(|section| {
            let (added, same, different) = *joining.counts.get(&section)?;
            (added + same + different > 0).then_some(BackupCount {
                section,
                added,
                same,
                different,
            })
        })
        .collect();
    Ok(Merge {
        save: joining.save,
        before: joining.before,
        added: joining.added,
        secrets,
        preview: BackupPreview {
            made_at,
            counts,
            clashes: joining.clashes,
            todo: joining.todo,
        },
    })
}

/// The first of "web 2", "web 3" that nothing else is called.
fn free_name(name: &str, taken: &[String]) -> String {
    let short: String = name.chars().take(110).collect();
    (2..)
        .map(|number| format!("{short} {number}"))
        .find(|name| !taken.iter().any(|one| is_named(one, name)))
        .unwrap_or(short)
}

fn server_changes(
    here: &ServerProfile,
    file: &ServerProfile,
    server_name: impl Fn(ServerId) -> String,
    vpn_name: impl Fn(VpnId) -> String,
) -> Vec<ClashChange> {
    let mut changes = Changes(Vec::new());
    let mut add = |field, text: &dyn Fn(&ServerProfile) -> String| {
        changes.add(field, None, text(here), text(file));
    };
    add(ClashField::Address, &address);
    add(ClashField::Jump, &|one| {
        one.jump_server_id.map(&server_name).unwrap_or_default()
    });
    add(ClashField::Vpn, &|one| {
        one.vpn_id.map(&vpn_name).unwrap_or_default()
    });
    add(ClashField::SignIn, &|one| one.auth_method.as_str().into());
    add(ClashField::Key, &|one| {
        one.identity_path.clone().unwrap_or_default()
    });
    add(ClashField::Environment, &|one| {
        one.environment.as_str().into()
    });
    add(ClashField::Notes, &|one| {
        one.notes.clone().unwrap_or_default()
    });
    changes.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::server::Environment;

    fn server(name: &str, hostname: &str) -> ServerProfile {
        ServerProfile {
            id: ServerId::new(),
            group_id: None,
            name: name.into(),
            environment: Environment::Staging,
            is_pinned: false,
            keeps_work: false,
            hostname: hostname.into(),
            port: 22,
            username: "deploy".into(),
            auth_method: AuthMethod::Password,
            credential_ref: None,
            identity_path: None,
            jump_server_id: None,
            vpn_id: None,
            connect_timeout: 15,
            keepalive_interval: 30,
            terminal_type: "xterm-256color".into(),
            notes: None,
            tag_ids: Vec::new(),
            created_at: 0,
            updated_at: 0,
        }
    }

    fn tunnel(server_id: ServerId, listen_port: u16) -> Tunnel {
        let json = serde_json::json!({
            "id": TunnelId::new(), "serverId": server_id, "name": "db", "kind": "local",
            "listenPort": listen_port, "target": { "host": "127.0.0.1", "port": 5432 },
            "startWithApp": false,
        });
        serde_json::from_value(json).unwrap()
    }

    fn join(file: &Belongings, here: &Belongings, choices: &[(ServerId, BackupChoice)]) -> Merge {
        let choices = choices
            .iter()
            .map(|(id, choice)| (id.to_string(), *choice))
            .collect();
        merge(BackupFile::new(file.clone(), Vec::new(), 0), here, &choices).unwrap()
    }

    #[test]
    fn the_same_things_are_found_by_name_and_everything_follows() {
        let (theirs, mine) = (server("Web", "10.0.0.1"), server("web", "10.0.0.1"));
        let mut inner = server("db", "10.0.0.2");
        inner.jump_server_id = Some(theirs.id);
        let file = Belongings {
            tunnels: vec![tunnel(theirs.id, 5432)],
            servers: vec![theirs, inner.clone()],
            ..Belongings::default()
        };
        let here = Belongings {
            servers: vec![mine.clone()],
            ..Belongings::default()
        };
        let merge = join(&file, &here, &[]);
        assert_eq!(merge.preview.clashes, []);
        assert_eq!(merge.added.servers, [inner.id]);
        assert_eq!(merge.save.servers[0].jump_server_id, Some(mine.id));
        assert_eq!(merge.save.tunnels[0].content.server_id, mine.id);
        let count = merge.preview.counts[0];
        assert_eq!((count.added, count.same, count.different), (1, 1, 0));
        assert_eq!(merge.preview.todo.passwords, ["db"]);
    }

    #[test]
    fn what_differs_stays_until_the_user_chooses() {
        let (theirs, mine) = (server("web", "10.0.0.19"), server("web", "10.0.0.11"));
        let file = Belongings {
            servers: vec![theirs],
            ..Belongings::default()
        };
        let here = Belongings {
            servers: vec![mine.clone()],
            ..Belongings::default()
        };
        let merge = join(&file, &here, &[]);
        assert_eq!(merge.save, Belongings::default());
        let change = &merge.preview.clashes[0].changes[0];
        assert_eq!(
            (change.here.as_str(), change.file.as_str()),
            ("deploy@10.0.0.11", "deploy@10.0.0.19")
        );
        let merge = join(&file, &here, &[(mine.id, BackupChoice::File)]);
        assert_eq!(merge.save.servers[0].id, mine.id);
        assert_eq!(merge.save.servers[0].hostname, "10.0.0.19");
        assert_eq!(merge.before.servers, std::slice::from_ref(&mine));
        let merge = join(&file, &here, &[(mine.id, BackupChoice::Both)]);
        assert_eq!(merge.save.servers[0].name, "web 2");
        assert_eq!(merge.added.servers, [merge.save.servers[0].id]);
        assert!(merge.before.servers.is_empty());
    }

    #[test]
    fn nothing_is_brought_in_without_its_server() {
        let file = Belongings {
            tunnels: vec![tunnel(ServerId::new(), 1)],
            ..Belongings::default()
        };
        let merge = join(&file, &Belongings::default(), &[]);
        assert_eq!(merge.save, Belongings::default());
        assert_eq!(merge.preview.todo.skipped, ["db"]);
    }

    #[test]
    fn a_fingerprint_that_differs_never_replaces_the_one_here() {
        let host = |key: u8, status| HostTrustRecord {
            id: TrustRecordId::new(),
            server_id: None,
            hostname: "h".into(),
            port: 22,
            vpn_id: None,
            key: crate::domain::host_trust::PresentedKey {
                algorithm: "ssh-ed25519".into(),
                fingerprint: format!("SHA256:{key}"),
                public_key: vec![key],
            },
            status,
            first_seen_at: 0,
            last_verified_at: None,
        };
        let with = |hosts: Vec<HostTrustRecord>| Belongings {
            hosts,
            ..Belongings::default()
        };
        let trusted = |key| host(key, TrustStatus::Trusted);
        let mine = with(vec![trusted(1)]);
        for file in [trusted(2), host(1, TrustStatus::Revoked)] {
            let merge = join(&with(vec![file]), &mine, &[]);
            assert_eq!(merge.save.hosts, []);
            assert_eq!(merge.preview.todo.hosts, ["h"]);
        }
        let revoked = with(vec![host(1, TrustStatus::Revoked)]);
        assert_eq!(join(&mine, &revoked, &[]).save.hosts, []);
        assert_eq!(join(&mine, &with(Vec::new()), &[]).save.hosts.len(), 1);
    }

    #[test]
    fn a_passphrase_has_to_be_long_and_not_too_simple() {
        let is_fine = |text: &str| check_passphrase(&Secret::new(text.into())).is_ok();
        assert!(!is_fine("Sh0rt!") && !is_fine("aaaaaaaaaaaa"));
        assert!(is_fine("correct horse battery") && is_fine("แมวดำนอนบนหลังคาบ้าน"));
        assert!(is_fine("tuesday-2041"));
    }
}
