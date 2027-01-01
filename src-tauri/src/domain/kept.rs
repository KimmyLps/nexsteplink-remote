//! Terminals that go on at the server while nobody is connected, and how tmux's control mode
//! talks about them.

use super::ids::KeptId;
use base64::{Engine, engine::general_purpose::STANDARD as BASE64};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

const MAX_LABEL: usize = 200;
/// What tmux is asked about the state of a terminal, in the order of `Snapshot::read`.
const STATE: &str = "NEX #{alternate_on} #{cursor_x} #{cursor_y} #{pane_width} #{cursor_flag} \
#{keypad_cursor_flag} #{keypad_flag} #{wrap_flag} #{mouse_standard_flag} #{mouse_button_flag} \
#{mouse_any_flag} #{mouse_sgr_flag} #{scroll_region_upper} #{scroll_region_lower} #{pane_height} \
#{pane_id} #{alternate_saved_x} #{alternate_saved_y}";

/// How a terminal was opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Keeping {
    /// It ends with its connection, as chosen.
    Off,
    New,
    /// New, but the system ends it when the account signs out.
    Brief,
    /// The one that was there before.
    Back,
    /// Not kept, because of what the server has.
    NoTmux,
    OldTmux,
    Failed,
}

/// Work on a server that no terminal here shows.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LeftWork {
    pub id: KeptId,
    /// What was typed, if the app saw it, or what the server says is running.
    pub command: Option<String>,
    pub folder: String,
    pub is_running: bool,
    /// How long it has run.
    pub seconds: Option<u32>,
    /// Another window or computer shows it.
    pub is_attached: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeepCheck {
    pub can_keep: bool,
    /// The version that is there, even if it is too old.
    pub version: Option<String>,
    /// The command that installs tmux, for the user to run.
    pub install: Option<String>,
    /// The system ends everything an account runs when it signs out.
    pub ends_at_logout: bool,
}

/// What to do with a kept terminal that is closed.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", tag = "kind", content = "label")]
#[ts(export)]
pub enum Ending {
    /// Ends it, unless something still runs that the app doesn't know of.
    Idle,
    Stop,
    /// Lets it go on, named after its command.
    Leave(String),
}

/// A terminal's text and state, for a screen that missed some of its output.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct Snapshot {
    /// The terminal was there before this connection.
    pub is_back: bool,
    /// The size the server had it in, which may not be that of the window yet.
    pub columns: u16,
    pub rows: u16,
    /// The usual screen with what scrolled off it. Lines that wrapped are whole.
    pub text: String,
    /// The screen of a program that draws its own.
    pub drawn: Option<String>,
    /// Puts the cursor where it was on the usual screen, for when that program ends.
    pub behind: String,
    /// Sequences that put the cursor and the modes where the server has them.
    pub state: String,
}

pub fn session_name(id: KeptId) -> String {
    format!("nex-{id}")
}

/// A label travels as plain letters, because versions of tmux differ in what they do to others.
pub fn label_of(command: &str) -> String {
    let line = command.lines().next().unwrap_or_default().trim();
    let short: String = line
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_LABEL)
        .collect();
    BASE64.encode(short)
}

pub fn read_check(output: &str) -> KeepCheck {
    let mut check = KeepCheck::default();
    for line in output.lines().filter_map(|line| line.strip_prefix("NEX ")) {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = (!rest.trim().is_empty()).then(|| rest.trim().to_owned());
        match word {
            "ready" => (check.can_keep, check.version) = (true, rest),
            "old" => check.version = rest,
            "ends" => check.ends_at_logout = true,
            "install" => check.install = rest,
            _ => {}
        }
    }
    check
}

pub fn read_list(output: &str) -> Vec<LeftWork> {
    let mut all: Vec<LeftWork> = Vec::new();
    for line in output.lines() {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let rest = rest.trim();
        if word == "session" {
            // Without a known id, its lines would be taken for those of the one before.
            let Ok(id) = KeptId::parse(rest) else {
                break;
            };
            all.push(LeftWork {
                id,
                command: None,
                folder: String::new(),
                is_running: false,
                seconds: None,
                is_attached: false,
            });
            continue;
        }
        let Some(one) = all.last_mut() else { continue };
        match word {
            "attached" => one.is_attached = true,
            "label" => {
                let label = BASE64
                    .decode(rest)
                    .ok()
                    .and_then(|label| String::from_utf8(label).ok());
                one.command = label.filter(|label| !label.is_empty());
            }
            "folder" => rest.clone_into(&mut one.folder),
            "runs" => {
                one.is_running = true;
                if one.command.is_none() && !rest.is_empty() {
                    one.command = Some(rest.into());
                }
            }
            "seconds" => one.seconds = rest.parse().ok(),
            _ => {}
        }
    }
    all
}

/* Control mode */

#[derive(Debug, Clone, PartialEq)]
pub enum ControlEvent {
    Output(Vec<u8>),
    Snapshot(Snapshot),
    /// tmux stopped sending, because this side is too far behind.
    Paused(String),
    /// tmux let go of this connection, while the terminal goes on.
    Detached,
    Ended,
}

enum Reply {
    State(String),
    Text(String),
}

/// Reads what tmux sends in control mode. Output is left out until the snapshot that holds it.
pub struct ControlReader {
    buffer: Vec<u8>,
    /// The lines of the answer that is arriving, once one is.
    answer: Option<Vec<Vec<u8>>>,
    expected: Option<Reply>,
    is_back: bool,
    is_waiting: bool,
    pane: String,
}

impl ControlReader {
    pub fn new(is_back: bool) -> Self {
        Self {
            buffer: Vec::new(),
            answer: None,
            expected: None,
            is_back,
            is_waiting: true,
            pane: String::new(),
        }
    }

    pub fn read(&mut self, data: &[u8]) -> Vec<ControlEvent> {
        let mut events = Vec::new();
        let searched = self.buffer.len();
        self.buffer.extend_from_slice(data);
        let mut start = 0;
        while let Some(end) = self.buffer[start.max(searched)..]
            .iter()
            .position(|&byte| byte == b'\n')
            .map(|at| at + start.max(searched))
        {
            let line = self.buffer[start..end].to_vec();
            start = end + 1;
            self.line(line, &mut events);
        }
        self.buffer.drain(..start);
        events
    }

    fn line(&mut self, line: Vec<u8>, events: &mut Vec<ControlEvent>) {
        if let Some(answer) = &mut self.answer {
            let is_end = line.starts_with(b"%end ");
            if !is_end && !line.starts_with(b"%error ") {
                answer.push(line);
                return;
            }
            let answer = self.answer.take().unwrap_or_default();
            events.extend(self.answered(answer));
            return;
        }
        let (word, rest) = match line.iter().position(|&byte| byte == b' ') {
            Some(at) => (&line[..at], &line[at + 1..]),
            None => (&line[..], &[][..]),
        };
        match word {
            b"%begin" => self.answer = Some(Vec::new()),
            b"%output" => self.output(rest, b" ", events),
            b"%extended-output" => self.output(rest, b" : ", events),
            b"%pause" => {
                self.is_waiting = true;
                events.push(ControlEvent::Paused(
                    String::from_utf8_lossy(rest).trim().into(),
                ));
            }
            // Without a reason, the terminal ended.
            b"%exit" if rest.starts_with(b"too far") || rest.starts_with(b"detached") => {
                events.push(ControlEvent::Detached);
            }
            b"%exit" => events.push(ControlEvent::Ended),
            _ => {}
        }
    }

    fn output(&mut self, rest: &[u8], before: &[u8], events: &mut Vec<ControlEvent>) {
        let Some(at) = rest.windows(before.len()).position(|part| part == before) else {
            return;
        };
        if self.is_waiting || !rest.starts_with(self.pane.as_bytes()) {
            return;
        }
        let data = unescape(&rest[at + before.len()..]);
        match events.last_mut() {
            Some(ControlEvent::Output(last)) => last.extend(data),
            _ => events.push(ControlEvent::Output(data)),
        }
    }

    fn answered(&mut self, lines: Vec<Vec<u8>>) -> Option<ControlEvent> {
        match self.expected.take() {
            None => {
                let first = lines.first()?;
                if self.is_waiting && first.starts_with(b"NEX ") {
                    self.expected = Some(Reply::State(String::from_utf8_lossy(first).into()));
                }
                None
            }
            Some(Reply::State(state)) => {
                // The text that the next answer belongs to goes along with the state.
                self.expected = Some(Reply::Text(format!("{state}\n{}", joined(&lines))));
                None
            }
            Some(Reply::Text(known)) => {
                let (state, text) = known.split_once('\n')?;
                let (snapshot, pane) = Snapshot::read(state, text, joined(&lines), self.is_back)?;
                self.pane = format!("{pane} ");
                self.is_waiting = false;
                // From here on, nothing is new to this screen.
                self.is_back = true;
                Some(ControlEvent::Snapshot(snapshot))
            }
        }
    }
}

fn joined(lines: &[Vec<u8>]) -> String {
    String::from_utf8_lossy(&lines.join(&b"\r\n"[..])).into_owned()
}

/// Control characters and backslashes arrive as three octal digits.
fn unescape(data: &[u8]) -> Vec<u8> {
    let mut plain = Vec::with_capacity(data.len());
    let mut at = 0;
    while at < data.len() {
        let digits = data.get(at + 1..at + 4);
        match digits {
            Some(&[a @ b'0'..=b'3', b @ b'0'..=b'7', c @ b'0'..=b'7']) if data[at] == b'\\' => {
                plain.push((a - b'0') * 64 + (b - b'0') * 8 + (c - b'0'));
                at += 4;
            }
            _ => {
                plain.push(data[at]);
                at += 1;
            }
        }
    }
    plain
}

impl Snapshot {
    /// `saved` is the usual screen while a program draws its own, without what scrolled off.
    fn read(state: &str, text: &str, saved: String, is_back: bool) -> Option<(Self, String)> {
        let fields: Vec<&str> = state.split(' ').skip(1).collect();
        let number = |at: usize| fields.get(at)?.parse::<u16>().ok();
        let is_on = |at: usize| fields.get(at).is_some_and(|flag| *flag == "1");
        let switch =
            |is_on: bool, mode: &str| format!("\x1b[?{mode}{}", if is_on { 'h' } else { 'l' });
        let pane = fields.get(15)?.trim().to_owned();
        let (x, y, width) = (number(1)?, number(2)?, number(3)?);
        let (top, bottom, height) = (number(12)?, number(13)?, number(14)?);
        let is_drawn = is_on(0);
        let mut modes = String::from("\x1b[m");
        modes += &if top == 0 && bottom + 1 >= height {
            "\x1b[r".to_owned()
        } else {
            format!("\x1b[{};{}r", top + 1, bottom + 1)
        };
        modes += &switch(is_on(5), "1");
        modes += if is_on(6) { "\x1b=" } else { "\x1b>" };
        modes += &switch(is_on(7), "7");
        // The last of these that is on counts.
        modes += "\x1b[?1000l\x1b[?1002l\x1b[?1003l";
        for (at, mode) in [(8, "1000"), (9, "1002"), (10, "1003")] {
            if is_on(at) {
                modes += &switch(true, mode);
            }
        }
        // Older versions don't say how the mouse is told, and programs rarely want another way.
        let is_unknown = fields.get(11).is_none_or(|flag| flag.is_empty());
        let has_mouse = is_on(8) || is_on(9) || is_on(10);
        modes += &switch(is_on(11) || (is_unknown && has_mouse), "1006");
        modes += &switch(is_on(4), "25");
        // A full line keeps the cursor behind its end, where no position can put it.
        modes += &format!("\x1b[{};{}H", y + 1, x.min(width.saturating_sub(1)) + 1);
        let behind = match (number(16), number(17)) {
            (Some(x), Some(y)) if is_drawn => format!("\x1b[{};{}H", y + 1, x + 1),
            _ => String::new(),
        };
        let (text, drawn) = if is_drawn {
            let height = usize::from(height);
            let mut lines: Vec<&str> = text.split("\r\n").collect();
            let drawn = lines.split_off(lines.len().saturating_sub(height));
            lines.push(&saved);
            (lines.join("\r\n"), Some(drawn.join("\r\n")))
        } else {
            (text.to_owned(), None)
        };
        let snapshot = Self {
            is_back,
            columns: width,
            rows: height,
            text,
            drawn,
            behind,
            state: modes,
        };
        Some((snapshot, pane))
    }
}

/// Asks for a snapshot. In one line, so that no output comes between its parts.
pub fn ask_for_snapshot(history: u32) -> String {
    format!(
        "display-message -p '{STATE}' ; capture-pane -p -e -J -S -{history} ; capture-pane -p -e -J -a -q\n"
    )
}

/// Older versions can't send single bytes, only keys.
pub fn sends_bytes(version: &str) -> bool {
    at_least(version, 3, 0)
}

pub fn can_pause(version: &str) -> bool {
    at_least(version, 3, 2)
}

fn at_least(version: &str, major: u32, minor: u32) -> bool {
    let mut numbers = version
        .split(|c: char| !c.is_ascii_digit())
        .map(|number| number.parse::<u32>());
    // One built from source says no number, and is newer than any that do.
    let Some(Ok(first)) = numbers.next() else {
        return true;
    };
    let second = numbers.next().and_then(Result::ok).unwrap_or(0);
    (first, second) >= (major, minor)
}

/// The commands that type `data`. Split, because a line can only be so long.
pub fn typing(data: &[u8], as_bytes: bool) -> String {
    const KEYS: usize = 200;
    use std::fmt::Write;
    let mut commands = String::new();
    let mut add = |keys: &mut dyn Iterator<Item = u32>, flag: &str, prefix: &str| {
        let mut count = 0;
        for key in keys {
            if count % KEYS == 0 {
                commands += if count > 0 {
                    "\nsend-keys"
                } else {
                    "send-keys"
                };
                commands += flag;
            }
            let _ = write!(commands, " {prefix}{key:02x}");
            count += 1;
        }
        if count > 0 {
            commands.push('\n');
        }
    };
    if as_bytes {
        add(&mut data.iter().map(|&byte| byte.into()), " -H", "");
    } else {
        let text = String::from_utf8_lossy(data);
        add(&mut text.chars().map(u32::from), "", "0x");
    }
    commands
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE_LINE: &str = "NEX 0 3 1 80 1 0 0 1 0 0 0 0 0 23 24 %0";

    fn feed(reader: &mut ControlReader, text: &str) -> Vec<ControlEvent> {
        // In pieces, as a network may deliver it.
        text.as_bytes()
            .chunks(7)
            .flat_map(|piece| reader.read(piece))
            .collect()
    }

    #[test]
    fn output_starts_after_the_snapshot_that_holds_it() {
        let mut reader = ControlReader::new(true);
        let events = feed(
            &mut reader,
            &format!(
                "%begin 1 2 0\n%end 1 2 0\n%session-changed $0 nex\n%output %0 early\n\
                 %begin 1 3 1\n{STATE_LINE}\n%end 1 3 1\n%begin 1 4 1\n$ make\nok\n$ \n%end 1 4 1\n\
                 %begin 1 5 1\n\n%end 1 5 1\n\
                 %output %0 a\\015\\012\\033[31m\\134\n%output %9 other\n"
            ),
        );
        let [
            ControlEvent::Snapshot(snapshot),
            ControlEvent::Output(_),
            ..,
        ] = &events[..]
        else {
            panic!("{events:?}");
        };
        assert!(snapshot.is_back && snapshot.drawn.is_none());
        assert_eq!(snapshot.text, "$ make\r\nok\r\n$ ");
        assert!(snapshot.state.ends_with("\x1b[?25h\x1b[2;4H"));
        let output: Vec<u8> = events[1..]
            .iter()
            .flat_map(|event| match event {
                ControlEvent::Output(data) => data.clone(),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(output, b"a\r\n\x1b[31m\\");
    }

    #[test]
    fn answers_may_hold_lines_that_look_like_others() {
        let mut reader = ControlReader::new(false);
        let events = feed(
            &mut reader,
            &format!(
                "%begin 1 3 1\n{STATE_LINE}\n%end 1 3 1\n%begin 1 4 1\n%output %0 x\n%exit\n%end 1 4 1\n\
                 %begin 1 5 1\n%end 1 5 1\n"
            ),
        );
        let [ControlEvent::Snapshot(snapshot)] = &events[..] else {
            panic!("{events:?}");
        };
        assert_eq!(snapshot.text, "%output %0 x\r\n%exit");
    }

    #[test]
    fn a_drawn_screen_is_told_from_the_text_behind_it() {
        let state = "NEX 1 0 0 80 0 1 1 1 0 1 0 1 0 1 2 %3 4 1";
        let (snapshot, pane) =
            Snapshot::read(state, "old\r\nvim\r\n~", "$ vim\r\n".into(), true).unwrap();
        assert_eq!(pane, "%3");
        assert_eq!(snapshot.text, "old\r\n$ vim\r\n");
        assert_eq!(snapshot.drawn.as_deref(), Some("vim\r\n~"));
        assert_eq!(snapshot.behind, "\x1b[2;5H");
        for part in [
            "\x1b[?1h",
            "\x1b=",
            "\x1b[?1002h",
            "\x1b[?1006h",
            "\x1b[?25l",
        ] {
            assert!(snapshot.state.contains(part), "{part:?}");
        }
    }

    #[test]
    fn a_pause_waits_for_the_next_snapshot() {
        let mut reader = ControlReader::new(false);
        let whole = format!(
            "%begin 1 3 1\n{STATE_LINE}\n%end 1 3 1\n%begin 1 4 1\na\n%end 1 4 1\n%begin 1 5 1\n%end 1 5 1\n"
        );
        assert_eq!(feed(&mut reader, &whole).len(), 1);
        assert_eq!(
            feed(
                &mut reader,
                "%extended-output %0 12 : x : y\n%pause %0\n%extended-output %0 1 : lost\n"
            ),
            [
                ControlEvent::Output(b"x : y".into()),
                ControlEvent::Paused("%0".into())
            ]
        );
        assert!(matches!(
            feed(&mut reader, &whole)[..],
            [ControlEvent::Snapshot(Snapshot { is_back: true, .. })]
        ));
        assert_eq!(
            feed(&mut reader, "%exit too far behind\n%exit\n"),
            [ControlEvent::Detached, ControlEvent::Ended]
        );
    }

    #[test]
    fn typing_is_bytes_or_keys() {
        assert_eq!(
            typing("aก\r".as_bytes(), true),
            "send-keys -H 61 e0 b8 81 0d\n"
        );
        assert_eq!(
            typing("aก\r".as_bytes(), false),
            "send-keys 0x61 0xe01 0x0d\n"
        );
        assert_eq!(typing(b"", true), "");
        let long = typing(&[b'x'; 401], true);
        assert_eq!(long.lines().count(), 3);
        assert!(long.lines().all(|line| line.starts_with("send-keys -H 78")));
    }

    #[test]
    fn versions_are_compared() {
        assert!(!sends_bytes("2.9a") && sends_bytes("3.0a") && !can_pause("3.1c"));
        assert!(can_pause("3.2") && can_pause("10.1") && can_pause("") && can_pause("3.6-rc"));
    }

    #[test]
    fn checks_and_lists_are_read() {
        let check =
            read_check("Welcome\nNEX old 1.8\nNEX ends\nNEX install sudo yum install tmux\n");
        assert!(!check.can_keep && check.ends_at_logout);
        assert_eq!(check.version.as_deref(), Some("1.8"));
        assert_eq!(check.install.as_deref(), Some("sudo yum install tmux"));
        assert_eq!(read_check("NEX none\nNEX install \n"), KeepCheck::default());

        let (one, two) = (KeptId::new(), KeptId::new());
        let label = label_of("./migrate.sh --all\nmore");
        let list = read_list(&format!(
            "session {one}\nlabel {label}\nfolder /srv/shop\nruns bash ./migrate.sh\nseconds 75\n\
             session {two}\nattached\nlabel \nfolder /root\n"
        ));
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].command.as_deref(), Some("./migrate.sh --all"));
        assert!(list[0].is_running && list[0].seconds == Some(75) && !list[0].is_attached);
        assert!(!list[1].is_running && list[1].is_attached && list[1].command.is_none());
    }
}
