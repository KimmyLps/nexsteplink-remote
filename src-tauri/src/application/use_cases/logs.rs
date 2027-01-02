//! Follows logs on many servers at once. The lines are kept in memory while the page is open, and
//! never written down.

use super::{
    connections::{ConnectionService, lock},
    rancher::RancherService,
    remote_run::{self, Order, Talk, Work, quoted, quoted_folder},
};
use crate::{
    application::{lifecycle::Lifecycle, ports::LogSetRepository},
    domain::{
        ids::*,
        login::{Asked, RunAs, SwitchWith},
        logs::*,
        now_ms,
        rancher::WorkloadKey,
        secret::Secret,
    },
    error::{AppError, AppResult, ErrorCode},
    events::{EventBody, EventBus},
};
use async_trait::async_trait;
use regex::{Regex, RegexBuilder, escape};
use std::{
    collections::{HashMap, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

const SCRIPT: &str = include_str!("scripts/logs.sh");
/// How far back a source is read, whatever the time window.
const BACKLOG: usize = 5000;
/// What one source may take in memory.
const MAX_LINES: usize = 10_000;
const MAX_BYTES: usize = 2 * 1024 * 1024;
const BINS: usize = 48;
const MAX_SHOWN: usize = 1000;
/// Lines before and after one that the user looks at.
const AROUND: usize = 4;
/// Many lines at once make one update of the page.
const BREATH: Duration = Duration::from_millis(400);
/// How often pods are asked for new lines.
const POLL: Duration = Duration::from_secs(3);
const FIRST_WAIT: Duration = Duration::from_secs(2);
const LONGEST_WAIT: Duration = Duration::from_secs(30);
const MAX_PATTERN: usize = 500;

struct Line {
    id: u64,
    at: i64,
    level: LogLevel,
    origin: Option<Arc<str>>,
    text: Box<str>,
}

struct Source {
    view: LogSource,
    lines: VecDeque<Line>,
    bytes: usize,
    answers: Option<mpsc::Sender<Option<Secret>>>,
    cancel: CancellationToken,
}

impl Source {
    fn push(&mut self, line: Line) {
        self.bytes += line.text.len();
        self.lines.push_back(line);
        while self.lines.len() > MAX_LINES || self.bytes > MAX_BYTES {
            let Some(line) = self.lines.pop_front() else {
                break;
            };
            self.bytes -= line.text.len();
            self.view.complete_from = Some(self.lines.front().map_or(line.at, |line| line.at));
        }
    }

    /// Whether a line that comes again after a break is here already.
    fn has(&self, at: i64, origin: Option<&str>, text: &str) -> bool {
        self.lines
            .iter()
            .rev()
            .take_while(|line| line.at >= at)
            .any(|line| {
                line.at == at && line.origin.as_deref() == origin && line.text.as_ref() == text
            })
    }
}

#[derive(Default)]
struct Open {
    sources: Vec<Source>,
    minutes: u32,
    newest: u64,
    /// Typed to read as root. Forgotten when the page closes.
    passwords: HashMap<ServerId, Secret>,
}

pub struct LogService {
    sets: Arc<dyn LogSetRepository>,
    connections: Arc<ConnectionService>,
    rancher: Arc<RancherService>,
    events: Arc<dyn EventBus>,
    lifecycle: Lifecycle,
    open: Mutex<Open>,
    is_telling: AtomicBool,
}

/// How a source stopped.
enum Ended {
    /// Nothing changes until the user does something.
    With(LogState),
    /// Worth another try.
    For(LogState),
}

impl LogService {
    pub fn new(
        sets: Arc<dyn LogSetRepository>,
        connections: Arc<ConnectionService>,
        rancher: Arc<RancherService>,
        events: Arc<dyn EventBus>,
        lifecycle: Lifecycle,
    ) -> Arc<Self> {
        Arc::new(Self {
            sets,
            connections,
            rancher,
            events,
            lifecycle,
            open: Mutex::default(),
            is_telling: AtomicBool::new(false),
        })
    }

    pub async fn sets(&self) -> AppResult<Vec<LogSet>> {
        self.sets.list().await
    }

    pub async fn save_set(&self, name: &str, places: Vec<LogPlace>) -> AppResult<LogSet> {
        let set = LogSet::new(name, places)?;
        self.sets.save(&set).await?;
        Ok(set)
    }

    pub async fn delete_set(&self, id: LogSetId) -> AppResult<()> {
        self.sets.delete(id).await
    }

    /* Which ones */

    /// Reads exactly these. Those that are read already go on, unless more time is wanted.
    pub fn show(self: &Arc<Self>, places: Vec<LogPlace>, minutes: u32) -> AppResult<()> {
        self.lifecycle.ensure_running()?;
        let places = check_places(places)?;
        let minutes = minutes.clamp(1, MAX_MINUTES);
        let mut begun = Vec::new();
        {
            let mut open = lock(&self.open);
            let has_enough = minutes <= open.minutes;
            open.minutes = if has_enough { open.minutes } else { minutes };
            let mut before = std::mem::take(&mut open.sources);
            for place in places {
                let old = before.iter().position(|source| source.view.place == place);
                let old = old.map(|at| before.swap_remove(at));
                let is_root = old.as_ref().is_some_and(|source| source.view.is_root);
                if let Some(source) = old {
                    if has_enough {
                        open.sources.push(source);
                        continue;
                    }
                    source.cancel.cancel();
                }
                let source = self.source(place, is_root);
                begun.push(source.view.id);
                open.sources.push(source);
            }
            for source in before {
                source.cancel.cancel();
            }
        }
        for id in begun {
            self.begin(id);
        }
        self.tell();
        Ok(())
    }

    /// Ends all reading and forgets every line.
    pub fn close(&self) {
        let open = std::mem::take(&mut *lock(&self.open));
        for source in open.sources {
            source.cancel.cancel();
        }
    }

    fn source(&self, place: LogPlace, is_root: bool) -> Source {
        Source {
            view: LogSource {
                id: LogSourceId::new(),
                place,
                state: LogState::Connecting,
                is_root,
                complete_from: None,
            },
            lines: VecDeque::new(),
            bytes: 0,
            answers: None,
            cancel: self.lifecycle.child_token(),
        }
    }

    /// Tries a source again, as root when the account may not read it.
    pub fn retry(self: &Arc<Self>, id: LogSourceId, as_root: bool) -> AppResult<()> {
        {
            let mut open = lock(&self.open);
            let open = &mut *open;
            let source = open.sources.iter_mut().find(|one| one.view.id == id);
            let source = source.ok_or_else(|| AppError::not_found("log source"))?;
            source.cancel.cancel();
            source.cancel = self.lifecycle.child_token();
            source.view.state = LogState::Connecting;
            source.view.is_root = as_root;
            source.answers = None;
        }
        self.begin(id);
        self.tell();
        Ok(())
    }

    /// The password for reading as root. `None` gives up.
    pub fn answer(&self, id: LogSourceId, password: Option<Secret>) -> AppResult<()> {
        let open = lock(&self.open);
        let source = open.sources.iter().find(|one| one.view.id == id);
        source
            .and_then(|source| source.answers.as_ref())
            .and_then(|answers| answers.try_send(password).ok())
            .ok_or_else(|| AppError::not_found("question"))
    }

    /* Reading */

    /// Changes a source that is still wanted.
    fn with<T>(
        &self,
        id: LogSourceId,
        cancel: &CancellationToken,
        change: impl FnOnce(&mut Source, &mut u64) -> T,
    ) -> Option<T> {
        let mut open = lock(&self.open);
        let open = &mut *open;
        let source = open.sources.iter_mut().find(|one| one.view.id == id);
        let source = source.filter(|_| !cancel.is_cancelled())?;
        Some(change(source, &mut open.newest))
    }

    fn set_state(self: &Arc<Self>, id: LogSourceId, cancel: &CancellationToken, state: LogState) {
        self.with(id, cancel, |source, _| {
            source.view.state = state;
            source.answers = None;
        });
        self.tell();
    }

    /// Says that something changed, at most a few times a second.
    fn tell(self: &Arc<Self>) {
        if self.is_telling.swap(true, Ordering::AcqRel) {
            return;
        }
        let service = self.clone();
        let stop = self.lifecycle.child_token();
        self.lifecycle.spawn(async move {
            let _ = tokio::time::timeout(BREATH, stop.cancelled()).await;
            service.is_telling.store(false, Ordering::Release);
            service.events.publish(EventBody::LogsUpdated);
        });
    }

    fn begin(self: &Arc<Self>, id: LogSourceId) {
        let (place, is_root, minutes, cancel) = {
            let open = lock(&self.open);
            let Some(source) = open.sources.iter().find(|one| one.view.id == id) else {
                return;
            };
            (
                source.view.place.clone(),
                source.view.is_root,
                open.minutes,
                source.cancel.clone(),
            )
        };
        let service = self.clone();
        self.lifecycle.spawn(async move {
            let follow = async {
                let mut wait = FIRST_WAIT;
                loop {
                    let began = tokio::time::Instant::now();
                    let ended = match &place {
                        LogPlace::Pods { workload } => {
                            service.follow_pods(id, &cancel, workload, minutes).await
                        }
                        _ => service.follow(id, &cancel, &place, is_root, minutes).await,
                    };
                    match ended {
                        Ended::With(state) => return service.set_state(id, &cancel, state),
                        Ended::For(state) => service.set_state(id, &cancel, state),
                    }
                    if began.elapsed() > LONGEST_WAIT {
                        wait = FIRST_WAIT;
                    }
                    tokio::time::sleep(wait).await;
                    wait = (wait * 2).min(LONGEST_WAIT);
                }
            };
            tokio::select! {
                biased;
                () = cancel.cancelled() => {}
                () = follow => {}
            }
        });
    }

    async fn follow(
        self: &Arc<Self>,
        id: LogSourceId,
        cancel: &CancellationToken,
        place: &LogPlace,
        is_root: bool,
        minutes: u32,
    ) -> Ended {
        let Some(server) = place.server_id() else {
            return Ended::With(LogState::Missing);
        };
        let connection = match self.connections.acquire_quietly(server).await {
            Ok(connection) => connection,
            Err(error) => return cannot_connect(error),
        };
        let since = now_ms() / 1000 - i64::from(minutes) * 60;
        let call = match place {
            LogPlace::Service { name, .. } => {
                format!("service {} {BACKLOG} {since}", quoted(name))
            }
            LogPlace::Container { name, .. } => {
                format!("container {} {BACKLOG} {since}", quoted(name))
            }
            LogPlace::File { path, .. } => format!("file {} {BACKLOG}", quoted_folder(path)),
            LogPlace::Pods { .. } => return Ended::With(LogState::Missing),
        };
        let run_as = is_root.then(|| RunAs {
            with: SwitchWith::Sudo,
            user: "root".into(),
        });
        let work = Work::BuiltIn(format!("{SCRIPT}\n{call}\n"));
        let order = Order {
            folder: None,
            work: &work,
            run_as: run_as.as_ref(),
            limit: None,
        };
        let known_to = self.with(id, cancel, |source, _| {
            source.lines.iter().map(|line| line.at).max()
        });
        let mut talk = LogTalk {
            service: self,
            id,
            cancel,
            server,
            place,
            oldest: since * 1000,
            known_to: known_to.flatten().unwrap_or(i64::MIN),
            rest: Vec::new(),
            stage: LogStage::Before,
            last: Vec::new(),
            zone: 0,
            changed: 0,
            count: 0,
            first_at: None,
            at: 0,
            said: String::new(),
            has_tried: false,
            typed: None,
        };
        let result = remote_run::run(&connection, &self.lifecycle, &order, &mut talk).await;
        match (result, talk.stage) {
            (Err(error), _) if error.code == ErrorCode::ReleaseSwitchFailed => {
                lock(&self.open).passwords.remove(&server);
                Ended::With(LogState::NoRoot)
            }
            (Err(error), _) if error.retryable => Ended::For(LogState::Lost),
            (Err(error), _) => Ended::With(LogState::Failed { error }),
            (Ok(_), LogStage::Refused(state)) => Ended::With(state),
            // The container has stopped, or the log's own program was restarted.
            (Ok(_), LogStage::Reading) if matches!(place, LogPlace::Container { .. }) => {
                Ended::For(LogState::Ended)
            }
            (Ok(_), LogStage::Reading | LogStage::Last) => Ended::For(LogState::Lost),
            (Ok(_), LogStage::Before) => Ended::With(LogState::Failed {
                error: AppError::new(ErrorCode::ReleaseCommandFailed, talk.said),
            }),
        }
    }

    /// Kubernetes is asked again and again, because Rancher ends a request that stays open.
    async fn follow_pods(
        self: &Arc<Self>,
        id: LogSourceId,
        cancel: &CancellationToken,
        workload: &WorkloadKey,
        minutes: u32,
    ) -> Ended {
        let mut since: HashMap<(String, String), i64> = HashMap::new();
        let mut is_first = true;
        let oldest = now_ms() - i64::from(minutes) * 60_000;
        loop {
            let pods = match self.rancher.pods(workload, None).await {
                Ok((_, pods)) => pods,
                Err(error) => return cannot_ask(error),
            };
            if is_first {
                self.set_state(id, cancel, LogState::Reading);
            }
            // Pods that are gone leave their lines behind.
            for pod in &pods {
                let short = pod
                    .name
                    .strip_prefix(&workload.name)
                    .map_or(pod.name.as_str(), |rest| rest.trim_start_matches('-'));
                for container in &pod.containers {
                    let origin: Arc<str> = if pod.containers.len() > 1 {
                        format!("{short} {}", container.name).into()
                    } else {
                        short.into()
                    };
                    let key = (pod.name.clone(), container.name.clone());
                    let from = since.get(&key).copied().unwrap_or(oldest);
                    let seconds = (now_ms() - from) / 1000 + 2;
                    let text = self
                        .rancher
                        .log_since(workload, &pod.name, &container.name, seconds, BACKLOG)
                        .await;
                    let text = match text {
                        Ok(text) => text,
                        // One that is still starting has no log.
                        Err(error)
                            if matches!(
                                error.code,
                                ErrorCode::RancherFailed | ErrorCode::NotFound
                            ) =>
                        {
                            continue;
                        }
                        Err(error) => return cannot_ask(error),
                    };
                    let lines: Vec<_> = text.lines().filter_map(stamped).collect();
                    if lines.len() >= BACKLOG
                        && let Some((at, _)) = lines.first()
                    {
                        self.is_complete_from(id, cancel, *at);
                    }
                    let mut newest = from;
                    for (at, text) in lines {
                        newest = newest.max(at);
                        let text = clean_line(text.as_bytes());
                        self.add(id, cancel, at, Some(&origin), text, at <= from);
                    }
                    since.insert(key, newest);
                }
            }
            is_first = false;
            tokio::time::sleep(POLL).await;
        }
    }

    fn is_complete_from(&self, id: LogSourceId, cancel: &CancellationToken, at: i64) {
        self.with(id, cancel, |source, _| {
            let known = source.view.complete_from.unwrap_or(at);
            source.view.complete_from = Some(known.max(at));
        });
    }

    fn add(
        self: &Arc<Self>,
        id: LogSourceId,
        cancel: &CancellationToken,
        at: i64,
        origin: Option<&Arc<str>>,
        text: String,
        may_be_known: bool,
    ) {
        let is_new = self.with(id, cancel, |source, newest| {
            if may_be_known && source.has(at, origin.map(AsRef::as_ref), &text) {
                return false;
            }
            *newest += 1;
            source.push(Line {
                id: *newest,
                at,
                level: level_of(&text),
                origin: origin.cloned(),
                text: text.into(),
            });
            true
        });
        if is_new == Some(true) {
            self.tell();
        }
    }

    /* Looking */

    pub fn query(&self, query: &LogQuery) -> LogPage {
        let open = lock(&self.open);
        let search = Search::new(&query.text);
        let to = now_ms();
        let from = to - i64::from(query.minutes.clamp(1, MAX_MINUTES)) * 60_000;
        let mut found: Vec<(&Source, &Line)> = Vec::new();
        let mut held = 0;
        for source in &open.sources {
            if query.hidden.contains(&source.view.id) {
                continue;
            }
            let name = query.names.iter().find(|(id, _)| *id == source.view.id);
            let name = name.map_or("", |(_, name)| name);
            let about = format!("{name} {}", source.view.place.label());
            let search = search.for_source(&about);
            for line in &source.lines {
                if line.at < from || line.level < query.level || !search.fits(line) {
                    continue;
                }
                if query.until.is_some_and(|until| line.id > until) {
                    held += 1;
                } else {
                    found.push((source, line));
                }
            }
        }
        found.sort_by_key(|(_, line)| (line.at, line.id));
        // Clocks differ a little, and a log may be from the future.
        let to = found.last().map_or(to, |(_, line)| line.at.max(to));
        let width = ((to - from) / BINS as i64).max(1);
        let mut bins = vec![LogBin::default(); BINS];
        let mut errors = 0;
        for (_, line) in &found {
            let at = ((line.at - from) / width).clamp(0, BINS as i64 - 1) as usize;
            let bin = &mut bins[at];
            bin.lines += 1;
            bin.first.get_or_insert(line.id);
            if line.level == LogLevel::Error {
                bin.errors += 1;
                errors += 1;
            }
        }
        let limit = query.limit.clamp(1, MAX_SHOWN);
        let end = query
            .around
            .and_then(|id| found.iter().position(|(_, line)| line.id == id))
            .map_or(found.len(), |at| (at + limit / 2).min(found.len()));
        let start = end.saturating_sub(limit);
        LogPage {
            sources: open.sources.iter().map(|one| one.view.clone()).collect(),
            lines: found[start..end]
                .iter()
                .map(|(source, line)| shown(source, line))
                .collect(),
            total: found.len(),
            errors,
            earlier: start,
            later: found.len() - end,
            held,
            newest: open.newest,
            from,
            to,
            bins,
            is_bad_pattern: search.is_bad,
        }
    }

    /// The lines next to one, in its own log.
    pub fn around(&self, id: u64) -> Vec<LogLine> {
        let open = lock(&self.open);
        for source in &open.sources {
            if let Some(line) = source.lines.iter().find(|line| line.id == id) {
                let mut near: Vec<_> = source
                    .lines
                    .iter()
                    .filter(|one| one.origin == line.origin)
                    .collect();
                near.sort_by_key(|line| (line.at, line.id));
                let at = near.iter().position(|line| line.id == id).unwrap_or(0);
                let end = (at + AROUND + 1).min(near.len());
                return near[at.saturating_sub(AROUND)..end]
                    .iter()
                    .map(|line| shown(source, line))
                    .collect();
            }
        }
        Vec::new()
    }

    /// Every line that matches, for a file.
    pub fn text(&self, query: &LogQuery) -> (String, usize) {
        let mut query = query.clone();
        (query.limit, query.around) = (usize::MAX, None);
        let names: HashMap<_, _> = query.names.iter().cloned().collect();
        let open = lock(&self.open);
        let search = Search::new(&query.text);
        let from = now_ms() - i64::from(query.minutes.clamp(1, MAX_MINUTES)) * 60_000;
        let mut found = Vec::new();
        for source in &open.sources {
            if query.hidden.contains(&source.view.id) {
                continue;
            }
            let name = names.get(&source.view.id).map_or("", String::as_str);
            let place = source.view.place.label();
            let search = search.for_source(&format!("{name} {place}"));
            let lines = source.lines.iter().filter(|line| {
                line.at >= from
                    && line.level >= query.level
                    && query.until.is_none_or(|until| line.id <= until)
                    && search.fits(line)
            });
            found.extend(lines.map(|line| (line.at, line.id, name, place, line)));
        }
        found.sort_by_key(|(at, id, ..)| (*at, *id));
        let mut text = String::new();
        for (at, _, name, place, line) in &found {
            let origin = line.origin.as_deref().unwrap_or_default();
            let who = [*name, *place, origin].join(" ");
            text.push_str(&format!(
                "{} {}: {}\n",
                utc_text(*at),
                who.trim(),
                line.text
            ));
        }
        (text, found.len())
    }
}

fn shown(source: &Source, line: &Line) -> LogLine {
    LogLine {
        id: line.id,
        source_id: source.view.id,
        at: line.at,
        level: line.level,
        origin: line.origin.as_deref().map(str::to_owned),
        text: line.text.to_string(),
    }
}

fn cannot_connect(error: AppError) -> Ended {
    match error.code {
        ErrorCode::SshCredentialRequired
        | ErrorCode::SshAuthFailed
        | ErrorCode::SshHostKeyUnknown
        | ErrorCode::SshHostKeyChanged
        | ErrorCode::SshHostKeyRevoked
        | ErrorCode::VpnSignInNeeded
        | ErrorCode::VpnExpired => Ended::With(LogState::SignIn),
        _ if error.retryable => Ended::For(LogState::Lost),
        _ => Ended::With(LogState::Failed { error }),
    }
}

fn cannot_ask(error: AppError) -> Ended {
    if error.retryable {
        Ended::For(LogState::Lost)
    } else {
        Ended::With(LogState::Failed { error })
    }
}

/* Searching */

/// Every word has to be there, `-word` must not, and `/…/` is a pattern.
struct Search {
    wanted: Vec<Regex>,
    unwanted: Vec<Regex>,
    is_pattern: bool,
    is_bad: bool,
}

/// The same, without the words that the name of the source has already.
struct SourceSearch<'a> {
    wanted: Vec<&'a Regex>,
    unwanted: &'a [Regex],
    is_out: bool,
}

fn pattern(text: &str) -> Option<Regex> {
    RegexBuilder::new(text)
        .case_insensitive(true)
        .size_limit(1024 * 1024)
        .build()
        .ok()
}

impl Search {
    fn new(text: &str) -> Self {
        let text: String = text.trim().chars().take(MAX_PATTERN).collect();
        let mut search = Self {
            wanted: Vec::new(),
            unwanted: Vec::new(),
            is_pattern: false,
            is_bad: false,
        };
        let inner = text
            .strip_prefix('/')
            .and_then(|text| text.strip_suffix('/'))
            .filter(|inner| !inner.is_empty());
        if let Some(inner) = inner {
            search.is_pattern = true;
            match pattern(inner) {
                Some(found) => search.wanted.push(found),
                None => search.is_bad = true,
            }
            return search;
        }
        for word in text.split_whitespace() {
            match word.strip_prefix('-') {
                Some("") => {}
                Some(word) => search.unwanted.extend(pattern(&escape(word))),
                None => search.wanted.extend(pattern(&escape(word))),
            }
        }
        search
    }

    fn for_source(&self, about: &str) -> SourceSearch<'_> {
        SourceSearch {
            wanted: self
                .wanted
                .iter()
                .filter(|word| self.is_pattern || !word.is_match(about))
                .collect(),
            unwanted: &self.unwanted,
            is_out: self.unwanted.iter().any(|word| word.is_match(about)),
        }
    }
}

impl SourceSearch<'_> {
    fn fits(&self, line: &Line) -> bool {
        let is_in = |word: &Regex| {
            word.is_match(&line.text) || line.origin.as_ref().is_some_and(|one| word.is_match(one))
        };
        !self.is_out
            && self.wanted.iter().all(|word| is_in(word))
            && !self.unwanted.iter().any(is_in)
    }
}

/* What a server says */

enum LogStage {
    Before,
    /// The end of a file, which tells the zone it is written in.
    Last,
    Reading,
    Refused(LogState),
}

struct LogTalk<'a> {
    service: &'a Arc<LogService>,
    id: LogSourceId,
    cancel: &'a CancellationToken,
    server: ServerId,
    place: &'a LogPlace,
    /// Lines from before this don't matter.
    oldest: i64,
    /// Lines up to here may be here already, from before the connection was lost.
    known_to: i64,
    rest: Vec<u8>,
    stage: LogStage,
    last: Vec<String>,
    zone: i64,
    changed: i64,
    count: usize,
    first_at: Option<i64>,
    /// When the line before was written, for lines that don't say.
    at: i64,
    said: String,
    has_tried: bool,
    typed: Option<mpsc::Receiver<Option<Secret>>>,
}

impl LogTalk<'_> {
    fn line(&mut self, raw: &[u8]) {
        match self.stage {
            LogStage::Before => {
                let text = clean_line(raw);
                let Some(state) = text.strip_prefix("@@nex-log ") else {
                    if self.said.len() < 300 && !text.is_empty() {
                        self.said = text.chars().take(300).collect();
                    }
                    return;
                };
                let mut words = state.split(' ');
                self.stage = match words.next() {
                    Some("ok") => {
                        let now = words.next().and_then(|now| now.parse::<i64>().ok());
                        self.zone = read_zone(words.next().unwrap_or_default());
                        let changed = words.next().and_then(|at| at.parse::<i64>().ok());
                        self.changed = changed.or(now).unwrap_or_default() * 1000;
                        self.at = self.changed;
                        if matches!(self.place, LogPlace::File { .. }) {
                            LogStage::Last
                        } else {
                            self.reading();
                            LogStage::Reading
                        }
                    }
                    Some("denied") => LogStage::Refused(LogState::Denied),
                    Some("program") => LogStage::Refused(LogState::NoProgram),
                    _ => LogStage::Refused(LogState::Missing),
                };
            }
            LogStage::Last => {
                let text = clean_line(raw);
                if let Some(line) = text.strip_prefix("@@nex-last ") {
                    self.last.push(line.to_owned());
                } else if text == "@@nex-begin-log" {
                    let last: Vec<_> = self.last.iter().map(String::as_str).collect();
                    self.zone = zone_of(&last, self.changed, self.zone);
                    self.last = Vec::new();
                    self.reading();
                    self.stage = LogStage::Reading;
                }
            }
            LogStage::Reading => self.log(raw),
            LogStage::Refused(_) => {}
        }
    }

    fn reading(&self) {
        self.service
            .set_state(self.id, self.cancel, LogState::Reading);
    }

    fn log(&mut self, raw: &[u8]) {
        let text = clean_line(raw);
        self.count += 1;
        let (at, text) = match self.place {
            LogPlace::Service { .. } => journaled(&text),
            LogPlace::Container { .. } => stamped(&text),
            _ => written(&text, now_ms()).map(|at| (at.at(self.zone), text.as_str())),
        }
        .unwrap_or_else(|| {
            // A new line without a time has just been written.
            let is_new = matches!(self.place, LogPlace::File { .. }) && self.count > BACKLOG;
            (if is_new { now_ms() } else { self.at }, text.as_str())
        });
        self.at = at;
        // It is read from its newest lines, so earlier ones are missing.
        if self.count == 1 {
            self.first_at = Some(at);
        }
        if self.count == BACKLOG
            && let Some(first) = self.first_at.filter(|first| *first > self.oldest)
        {
            self.service.is_complete_from(self.id, self.cancel, first);
        }
        if at < self.oldest || text.is_empty() {
            return;
        }
        let may_be_known = at <= self.known_to && self.count <= BACKLOG;
        self.service.add(
            self.id,
            self.cancel,
            at,
            None,
            text.to_owned(),
            may_be_known,
        );
    }
}

#[async_trait]
impl Talk for LogTalk<'_> {
    fn output(&mut self, data: &[u8]) {
        self.rest.extend_from_slice(data);
        let all = std::mem::take(&mut self.rest);
        let mut lines = all.split(|byte| *byte == b'\n').peekable();
        while let Some(line) = lines.next() {
            if lines.peek().is_none() {
                // The rest of a very long line isn't worth keeping.
                self.rest = line[..line.len().min(MAX_BYTES / 8)].to_vec();
            } else {
                self.line(line);
            }
        }
    }

    async fn answer(&mut self, asked: Option<&Asked>, is_switching: bool) -> Option<Secret> {
        let Some(asked) = asked.filter(|_| is_switching) else {
            // Lines that look like questions are only lines.
            return std::future::pending().await;
        };
        if self.typed.is_none() {
            let known = lock(&self.service.open)
                .passwords
                .get(&self.server)
                .cloned();
            if let Some(known) = known.filter(|_| !self.has_tried) {
                self.has_tried = true;
                return Some(known);
            }
            let (sender, typed) = mpsc::channel(1);
            self.typed = Some(typed);
            self.service.with(self.id, self.cancel, |source, _| {
                source.view.state = LogState::Asking {
                    question: asked.text.clone(),
                    is_again: self.has_tried,
                };
                source.answers = Some(sender);
            });
            self.service.tell();
        }
        let typed = self.typed.as_mut()?.recv().await.flatten();
        self.typed = None;
        self.has_tried = true;
        self.service
            .set_state(self.id, self.cancel, LogState::Connecting);
        if let Some(password) = &typed {
            let mut open = lock(&self.service.open);
            open.passwords.insert(self.server, password.clone());
        }
        typed
    }

    fn withdraw(&mut self) {}

    fn switched(&mut self) {}
}
