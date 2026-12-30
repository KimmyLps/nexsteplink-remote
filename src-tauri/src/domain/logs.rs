//! Reading many logs as one: where they are, when each line was written, and what it is about.

use super::{
    ids::{LogSetId, LogSourceId, ServerId},
    path::is_absolute_or_home,
    rancher::WorkloadKey,
    required_text,
};
use crate::error::{AppError, AppResult};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

pub const MAX_SOURCES: usize = 20;
/// Longer than any time window, so that a wrong clock can't hide a log for good.
pub const MAX_MINUTES: u32 = 24 * 60;
const MAX_LINE: usize = 4096;
const QUARTER: i64 = 15 * 60_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum LogPlace {
    /// A systemd unit.
    Service {
        server_id: ServerId,
        name: String,
    },
    File {
        server_id: ServerId,
        path: String,
    },
    Container {
        server_id: ServerId,
        name: String,
    },
    /// Every pod of a workload.
    Pods {
        workload: WorkloadKey,
    },
}

impl LogPlace {
    pub fn server_id(&self) -> Option<ServerId> {
        match self {
            Self::Service { server_id, .. }
            | Self::File { server_id, .. }
            | Self::Container { server_id, .. } => Some(*server_id),
            Self::Pods { .. } => None,
        }
    }

    /// What the user typed about it, or chose.
    pub fn label(&self) -> &str {
        match self {
            Self::Service { name, .. } | Self::Container { name, .. } => name,
            Self::File { path, .. } => path,
            Self::Pods { workload } => &workload.name,
        }
    }

    pub fn validated(self) -> AppResult<Self> {
        let is_name = |name: &str, extra: &str| {
            name.len() <= 255
                && name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_')
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || extra.contains(c))
        };
        match &self {
            Self::Service { name, .. } if !is_name(name, "_.-@:\\") => Err(AppError::validation(
                "Enter the name of a service, such as nginx.",
            )),
            Self::Container { name, .. } if !is_name(name, "_.-") => Err(AppError::validation(
                "Enter the name of a container, such as shop-app.",
            )),
            Self::File { path, .. } if !is_absolute_or_home(path) => Err(AppError::validation(
                "Enter the whole path of a file, such as /var/log/syslog.",
            )),
            Self::Pods { workload } => Ok(Self::Pods {
                workload: workload.clone().validated()?,
            }),
            _ => Ok(self),
        }
    }
}

pub fn check_places(places: Vec<LogPlace>) -> AppResult<Vec<LogPlace>> {
    if places.len() > MAX_SOURCES {
        return Err(AppError::validation("Choose at most 20 sources."));
    }
    let mut checked: Vec<LogPlace> = Vec::new();
    for place in places {
        let place = place.validated()?;
        if !checked.contains(&place) {
            checked.push(place);
        }
    }
    Ok(checked)
}

/// Sources that are read together, by a name of the user's own.
#[derive(Debug, Clone, PartialEq, Serialize, TS, Deserialize)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LogSet {
    pub id: LogSetId,
    pub name: String,
    pub places: Vec<LogPlace>,
}

impl LogSet {
    pub fn new(name: &str, places: Vec<LogPlace>) -> AppResult<Self> {
        let places = check_places(places)?;
        if places.is_empty() {
            return Err(AppError::validation("Add a source first."));
        }
        Ok(Self {
            id: LogSetId::new(),
            name: required_text("Name", name, 60)?,
            places,
        })
    }
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum LogState {
    Connecting,
    Reading,
    /// The account may not read it.
    Denied,
    /// There is no such thing on the server.
    Missing,
    /// The server has no `journalctl` or `docker`.
    NoProgram,
    /// The password of the account, to read as root.
    Asking {
        question: String,
        is_again: bool,
    },
    /// Reading as root didn't work out.
    NoRoot,
    /// The server has to be signed in to by hand first.
    SignIn,
    /// Tried again until it is back.
    Lost,
    /// A container that has stopped.
    Ended,
    Failed {
        error: AppError,
    },
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LogSource {
    pub id: LogSourceId,
    pub place: LogPlace,
    pub state: LogState,
    pub is_root: bool,
    /// The time from which nothing is missing, when there was more than the app reads.
    #[ts(type = "number | null")]
    pub complete_from: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LogLevel {
    Normal,
    Warning,
    Error,
}

/// What the page asks for. Everything is searched in Rust, so the page holds only what it shows.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LogQuery {
    pub text: String,
    pub level: LogLevel,
    pub minutes: u32,
    pub hidden: Vec<LogSourceId>,
    /// What the page calls each source, which can be searched for too.
    pub names: Vec<(LogSourceId, String)>,
    /// Nothing that arrived after this line, while the page is paused.
    #[ts(type = "number | null")]
    pub until: Option<u64>,
    /// The line to show, instead of the newest.
    #[ts(type = "number | null")]
    pub around: Option<u64>,
    pub limit: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LogLine {
    /// Goes up as lines arrive.
    #[ts(type = "number")]
    pub id: u64,
    pub source_id: LogSourceId,
    #[ts(type = "number")]
    pub at: i64,
    pub level: LogLevel,
    /// The pod, where a source has several.
    pub origin: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LogBin {
    pub lines: usize,
    pub errors: usize,
    /// The first line in it.
    #[ts(type = "number | null")]
    pub first: Option<u64>,
}

#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LogPage {
    pub sources: Vec<LogSource>,
    pub lines: Vec<LogLine>,
    pub total: usize,
    pub errors: usize,
    /// Matching lines before and after those that are here.
    pub earlier: usize,
    pub later: usize,
    /// Arrived since the page was paused.
    pub held: usize,
    #[ts(type = "number")]
    pub newest: u64,
    #[ts(type = "number")]
    pub from: i64,
    #[ts(type = "number")]
    pub to: i64,
    pub bins: Vec<LogBin>,
    /// The pattern between the slashes isn't complete, so every line is here.
    pub is_bad_pattern: bool,
}

/* When */

/// Days since 1970 of a date in the Gregorian calendar.
fn days(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

fn year_of(ms: i64) -> i64 {
    let mut year = 1970 + ms.div_euclid(86_400_000) / 366;
    while days(year + 1, 1, 1) * 86_400_000 <= ms {
        year += 1;
    }
    year
}

/// `2026-12-30T03:00:00.123Z`, which means the same everywhere.
pub fn utc_text(ms: i64) -> String {
    let (day, time) = (ms.div_euclid(86_400_000), ms.rem_euclid(86_400_000));
    let year = year_of(ms);
    let month = (2..=12)
        .take_while(|month| days(year, *month, 1) <= day)
        .last()
        .unwrap_or(1);
    let of_month = day - days(year, month, 1) + 1;
    let (seconds, ms) = (time / 1000, time % 1000);
    format!(
        "{year:04}-{month:02}-{of_month:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// When a line says it was written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Written {
    /// It names its zone, or comes from a program that always uses the same.
    Exactly(i64),
    /// As if in UTC, because the line doesn't say in which zone.
    Somewhere(i64),
}

impl Written {
    pub fn at(self, zone: i64) -> i64 {
        match self {
            Self::Exactly(at) => at,
            Self::Somewhere(at) => at - zone,
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn number(&mut self, digits: usize) -> Option<i64> {
        let part = self.0.get(..digits)?;
        if !part.iter().all(u8::is_ascii_digit) {
            return None;
        }
        self.0 = &self.0[digits..];
        Some(
            part.iter()
                .fold(0, |sum, digit| sum * 10 + i64::from(digit - b'0')),
        )
    }

    fn skip(&mut self, any: &[u8]) -> Option<u8> {
        let first = *self.0.first()?;
        any.contains(&first).then(|| {
            self.0 = &self.0[1..];
            first
        })
    }

    fn month(&mut self) -> Option<i64> {
        const NAMES: &[u8] = b"JanFebMarAprMayJunJulAugSepOctNovDec";
        let part = self.0.get(..3)?;
        let at = NAMES.chunks(3).position(|name| name == part)?;
        self.0 = &self.0[3..];
        Some(at as i64 + 1)
    }

    /// `HH:MM:SS`, with a fraction if there is one, in milliseconds.
    fn time(&mut self) -> Option<i64> {
        let hour = self.number(2)?;
        self.skip(b":")?;
        let minute = self.number(2)?;
        self.skip(b":")?;
        let second = self.number(2)?;
        if hour > 23 || minute > 59 || second > 60 {
            return None;
        }
        let mut ms = 0;
        let is_fraction = matches!(self.0, [b'.' | b',', digit, ..] if digit.is_ascii_digit());
        if is_fraction {
            self.0 = &self.0[1..];
            let mut worth = 100;
            while let Some(digit) = self.number(1) {
                ms += digit * worth;
                worth /= 10;
            }
        }
        Some(((hour * 60 + minute) * 60 + second) * 1000 + ms)
    }

    /// `Z`, `+07:00` or `+0700`, in milliseconds.
    fn zone(&mut self) -> Option<i64> {
        if self.skip(b"Z").is_some() {
            return Some(0);
        }
        let sign = if self.skip(b"+-")? == b'-' { -1 } else { 1 };
        let hours = self.number(2)?;
        self.skip(b":");
        let minutes = self.number(2)?;
        Some(sign * (hours * 60 + minutes) * 60_000)
    }
}

fn date(year: i64, month: i64, day: i64) -> Option<i64> {
    ((1..=12).contains(&month) && (1..=31).contains(&day))
        .then(|| days(year, month, day) * 86_400_000)
}

/// `2026-12-30T10:00:00.123+07:00`, `2026-12-30 10:00:00,123` or `2026/12/30 10:00:00`.
fn iso(text: &[u8]) -> Option<(Written, usize)> {
    let mut reader = Reader(text);
    let year = reader.number(4)?;
    let between = reader.skip(b"-/")?;
    let month = reader.number(2)?;
    reader.skip(&[between])?;
    let date = date(year, month, reader.number(2)?)?;
    reader.skip(b"T ")?;
    let at = date + reader.time()?;
    let length = text.len() - reader.0.len();
    let mut zone = Reader(reader.0);
    // Some put a space before it.
    if matches!(zone.0, [b' ', b'+' | b'-', digit, ..] if digit.is_ascii_digit()) {
        zone.0 = &zone.0[1..];
    }
    Some(match zone.zone() {
        Some(offset) => (Written::Exactly(at - offset), text.len() - zone.0.len()),
        None => (Written::Somewhere(at), length),
    })
}

/// `30/Dec/2026:10:00:00 +0700`, as web servers write it.
fn web(text: &[u8]) -> Option<Written> {
    let mut reader = Reader(text);
    let day = reader.number(2)?;
    reader.skip(b"/")?;
    let month = reader.month()?;
    reader.skip(b"/")?;
    let date = date(reader.number(4)?, month, day)?;
    reader.skip(b":")?;
    let at = date + reader.time()?;
    reader.skip(b" ")?;
    Some(Written::Exactly(at - reader.zone()?))
}

/// `Dec 30 10:00:00`, which leaves out the year.
fn syslog(text: &[u8], now: i64) -> Option<Written> {
    let mut reader = Reader(text);
    let month = reader.month()?;
    reader.skip(b" ")?;
    let day = if reader.skip(b" ").is_some() {
        reader.number(1)?
    } else {
        reader.number(2)?
    };
    reader.skip(b" ")?;
    let time = reader.time()?;
    let year = year_of(now);
    let at = date(year, month, day)? + time;
    // Written in December and read in January.
    Some(Written::Somewhere(if at > now + 2 * 86_400_000 {
        date(year - 1, month, day)? + time
    } else {
        at
    }))
}

/// Finds the time near the beginning of a line of a file.
pub fn written(text: &str, now: i64) -> Option<Written> {
    let bytes = text.as_bytes();
    if let Some(at) = syslog(bytes, now) {
        return Some(at);
    }
    let near = bytes.len().min(240);
    (0..near)
        // Only where a number begins.
        .filter(|&at| bytes[at].is_ascii_digit() && (at == 0 || !bytes[at - 1].is_ascii_digit()))
        .find_map(|at| {
            let rest = &bytes[at..];
            iso(rest).map(|(at, _)| at).or_else(|| web(rest))
        })
}

/// A time in front of every line, as Docker and Kubernetes add it.
pub fn stamped(line: &str) -> Option<(i64, &str)> {
    let (written, length) = iso(line.as_bytes())?;
    let text = line.get(length..)?;
    Some((written.at(0), text.strip_prefix(' ').unwrap_or(text)))
}

/// `1767063600.123456 host unit[1]: text`, as `journalctl -o short-unix` prints it.
pub fn journaled(line: &str) -> Option<(i64, &str)> {
    let (time, rest) = line.split_once(' ')?;
    let (seconds, part) = time.split_once('.')?;
    let seconds: i64 = seconds.parse().ok()?;
    let ms: i64 = part.get(..3)?.parse().ok()?;
    // The host is known, and the unit was chosen. What a unit runs may have other names.
    let (_, text) = rest.split_once(' ')?;
    Some((seconds * 1000 + ms, text))
}

/// The zone that a file is written in. Programs often use another one than the server does, but
/// the last line was written about when the file was last changed.
pub fn zone_of(last: &[&str], changed: i64, server: i64) -> i64 {
    let last = last
        .iter()
        .rev()
        .find_map(|line| match written(line, changed)? {
            Written::Somewhere(at) => Some(at),
            Written::Exactly(_) => None,
        });
    let Some(at) = last else { return server };
    let zone = (at - changed + QUARTER / 2).div_euclid(QUARTER) * QUARTER;
    let is_close = (at - changed - zone).abs() <= 2 * 60_000;
    if is_close && zone.abs() <= 14 * 3_600_000 {
        zone
    } else {
        server
    }
}

/// `+0700`, as `date +%z` prints it.
pub fn read_zone(text: &str) -> i64 {
    Reader(text.as_bytes()).zone().unwrap_or(0)
}

/* What */

/// Drops colours and control characters, and the end of very long lines.
pub fn clean_line(raw: &[u8]) -> String {
    let text = String::from_utf8_lossy(&raw[..raw.len().min(MAX_LINE)]);
    let mut clean = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(one) = chars.next() {
        match one {
            '\u{1b}' if chars.peek() == Some(&'[') => {
                chars.next();
                while chars.next().is_some_and(|c| !('@'..='~').contains(&c)) {}
            }
            '\t' => clean.push_str("    "),
            one if one.is_control() => {}
            one => clean.push(one),
        }
    }
    if raw.len() > MAX_LINE {
        clean.push('…');
    }
    clean
}

fn has_word(text: &[u8], word: &[u8]) -> bool {
    let is_part = |c: Option<&u8>| c.is_some_and(u8::is_ascii_alphabetic);
    text.windows(word.len()).enumerate().any(|(at, part)| {
        part.eq_ignore_ascii_case(word)
            && !is_part(at.checked_sub(1).and_then(|at| text.get(at)))
            && !is_part(text.get(at + word.len()))
    })
}

/// How bad it sounds. Nobody writes levels the same way, so this reads what most logs say.
pub fn level_of(text: &str) -> LogLevel {
    let bytes = text.as_bytes();
    let start = &bytes[..bytes.len().min(400)];
    // `"GET / HTTP/1.1" 502 0`: a web server's answer says more than the words in the address.
    if let Some(at) = text.find("\" ").filter(|_| text.contains(" HTTP/"))
        && let Some(status) = bytes.get(at + 2..at + 5)
        && status.iter().all(u8::is_ascii_digit)
    {
        return match status[0] {
            b'5' => LogLevel::Error,
            b'4' => LogLevel::Warning,
            _ => LogLevel::Normal,
        };
    }
    let says = |words: &[&str]| words.iter().any(|word| has_word(start, word.as_bytes()));
    // `error=null` and `0 errors` are good news.
    if says(&[
        "error",
        "err",
        "fatal",
        "panic",
        "critical",
        "crit",
        "emerg",
        "alert",
        "exception",
        "failed",
        "traceback",
        "segfault",
    ]) && !says_none(text)
    {
        LogLevel::Error
    } else if says(&["warn", "warning", "deprecated"]) {
        LogLevel::Warning
    } else {
        LogLevel::Normal
    }
}

fn says_none(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    [
        "error=null",
        "error=nil",
        "error\":null",
        "error\": null",
        "error=\"\"",
        "no error",
        "without error",
        "0 error",
        "0 failed",
    ]
    .iter()
    .any(|words| text.contains(words))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-12-30 03:00:00 UTC.
    const AT: i64 = 1_798_599_600_000;
    const SEVEN: i64 = 7 * 3_600_000;

    #[test]
    fn times_are_found_in_the_forms_that_programs_write() {
        for (line, zone) in [
            ("2026-12-30T10:00:00+07:00 hello", 0),
            ("2026-12-30T03:00:00Z hello", SEVEN),
            ("[2026-12-30 10:00:00] production.ERROR: no", SEVEN),
            ("[2026-12-30 03:00:00] production.INFO: utc", 0),
            (
                "2026/12/30 10:00:00 [error] 12#12: *1 connect() failed",
                SEVEN,
            ),
            (
                "10.0.0.1 - - [30/Dec/2026:10:00:00 +0700] \"GET / HTTP/1.1\" 200 5",
                0,
            ),
            ("Dec 30 10:00:00 web sshd[1]: hello", SEVEN),
            (
                "{\"level\":\"info\",\"time\":\"2026-12-30T03:00:00.000Z\"}",
                SEVEN,
            ),
            ("2026-12-30 10:00:00,000 INFO worker", SEVEN),
        ] {
            assert_eq!(written(line, AT).map(|at| at.at(zone)), Some(AT), "{line}");
        }
        let fraction = written("2026-12-30T03:00:00.123456789Z", AT).unwrap();
        assert_eq!(fraction, Written::Exactly(AT + 123));
        for line in ["hello", "at 2026-13-45 10:00:00", "id 12345678901234", ""] {
            assert_eq!(written(line, AT), None, "{line}");
        }
        // Read shortly after new year.
        let new_year = AT + 3 * 86_400_000;
        let december = written("Dec 30 03:00:00 web x", new_year).unwrap();
        assert_eq!(december.at(0), AT);
    }

    #[test]
    fn a_time_reads_back_as_it_was_written() {
        for at in [0, AT, AT + 123, 951_782_400_000, 1_735_689_599_999] {
            let text = utc_text(at);
            assert_eq!(written(&text, AT), Some(Written::Exactly(at)), "{text}");
        }
        assert_eq!(utc_text(AT), "2026-12-30T03:00:00.000Z");
    }

    #[test]
    fn a_file_in_another_zone_than_the_server_is_noticed() {
        let laravel = ["[2026-12-30 03:00:00] production.ERROR: no", "#1 {main}"];
        assert_eq!(zone_of(&laravel, AT + 1500, SEVEN), 0);
        let nginx = ["2026/12/30 10:00:00 [error] 12#12"];
        assert_eq!(zone_of(&nginx, AT, SEVEN), SEVEN);
        // Touched by something else since.
        assert_eq!(zone_of(&nginx, AT + 5 * 60_000 + 7, 0), 0);
        assert_eq!(zone_of(&["hello"], AT, SEVEN), SEVEN);
        assert_eq!(
            (read_zone("+0700"), read_zone("-0330")),
            (SEVEN, -12_600_000)
        );
    }

    #[test]
    fn lines_lose_what_was_put_in_front() {
        assert_eq!(
            stamped("2026-12-30T03:00:00.5Z   at Shop.pay"),
            Some((AT + 500, "  at Shop.pay"))
        );
        assert_eq!(
            journaled("1798599600.250000 web nginx[12]: started"),
            Some((AT + 250, "nginx[12]: started"))
        );
        assert_eq!(journaled("    second line"), None);
        assert_eq!(clean_line(b"\x1b[31mred\x1b[0m\tx\r"), "red    x");
        assert!(clean_line("ก".repeat(3000).as_bytes()).ends_with('…'));
    }

    #[test]
    fn levels_come_from_the_words_and_the_answers_of_web_servers() {
        for (text, level) in [
            ("[error] 12#12: connect() failed", LogLevel::Error),
            ("production.ERROR: Class not found", LogLevel::Error),
            ("{\"level\":\"warn\",\"msg\":\"slow\"}", LogLevel::Warning),
            ("\"GET /errors HTTP/1.1\" 200 12", LogLevel::Normal),
            ("\"POST /pay HTTP/1.1\" 502 0", LogLevel::Error),
            ("done with 0 errors, error=null", LogLevel::Normal),
            ("mirror started", LogLevel::Normal),
        ] {
            assert_eq!(level_of(text), level, "{text}");
        }
    }

    #[test]
    fn only_real_names_reach_a_server() {
        let server_id = ServerId::new();
        let service = |name: &str| {
            LogPlace::Service {
                server_id,
                name: name.into(),
            }
            .validated()
        };
        assert!(service("php8.3-fpm").is_ok() && service("app@1.service").is_ok());
        assert!(service("-x").is_err() && service("a b").is_err() && service("").is_err());
        let file = |path: &str| {
            LogPlace::File {
                server_id,
                path: path.into(),
            }
            .validated()
        };
        assert!(file("/var/log/my app.log").is_ok() && file("~/app.log").is_ok());
        assert!(file("app.log").is_err() && file("/a\nb").is_err() && file("/").is_err());
    }
}
