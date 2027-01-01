//! Runs a command on a server for as long as it takes, and ends it when nobody waits any more.

use super::connections::ManagedConnection;
use crate::{
    application::{
        lifecycle::Lifecycle,
        ports::{ShellEvent, ShellWriter},
    },
    domain::{
        login::{Asked, RunAs, SwitchWith, asked},
        secret::Secret,
    },
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use std::{sync::Arc, time::Duration};
use tokio::time::Instant;

/// Folders that can't be entered end the command with this.
pub(super) const NO_FOLDER: u32 = 96;
const MARK: &str = "@@nex ";
/// Printed by the account that does the work, just before it begins.
const BEGIN: &str = "@@nex-begin";
/// Ctrl+C.
const INTERRUPT: u8 = 3;
const INTERRUPT_TIME: Duration = Duration::from_millis(500);
/// Silence after something that reads like a question.
const SURE_AFTER: Duration = Duration::from_millis(300);
const MAYBE_AFTER: Duration = Duration::from_secs(3);
const MAX_RECENT: usize = 8 * 1024;
/// The output of a program that was just killed may still be on its way.
const DRAIN: Duration = Duration::from_secs(2);
const KILL_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) enum Work {
    /// Read by the account's own shell, as if typed there.
    Typed(String),
    /// Written for `sh`. Runs with the programs that the account's own shell finds.
    BuiltIn(String),
}

pub(super) struct Order<'a> {
    pub folder: Option<&'a str>,
    pub work: &'a Work,
    /// Missing when the account that is signed in does it.
    pub run_as: Option<&'a RunAs>,
    /// For short work whose output is read by the app. Only changing the account asks anything.
    pub limit: Option<Duration>,
}

/// Follows a command and speaks for the user.
#[async_trait]
pub(super) trait Talk: Send {
    fn output(&mut self, data: &[u8]);
    /// Waits for something to type. `None` presses Ctrl+C. The question is missing while the
    /// command doesn't seem to ask anything. Dropped and called again whenever output comes.
    async fn answer(&mut self, asked: Option<&Asked>, is_switching: bool) -> Option<Secret>;
    /// The command went on without an answer.
    fn withdraw(&mut self);
    /// The account that does the work has been signed in to.
    fn switched(&mut self);
}

/// Quotes text for a shell. Unlike `shell_quote` it takes any text except a zero byte.
pub(super) fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\0', "").replace('\'', r"'\''"))
}

/// A folder that has passed `code_folder`, with `~` left for the shell to look up. It is the
/// home of the account that is signed in, whoever does the work.
pub(super) fn quoted_folder(folder: &str) -> String {
    match folder.strip_prefix('~') {
        Some("") => "\"$NEX_HOME\"".to_owned(),
        Some(rest) => format!("\"$NEX_HOME\"{}", quoted(rest)),
        None => quoted(folder),
    }
}

/// The work itself, for the `sh` of the account that does it. `$1` is the home of the account
/// that is signed in. Output goes through a pipe, so that programs print plain lines, while the
/// terminal stays theirs to ask on.
fn inner(order: &Order<'_>) -> String {
    let enter = order.folder.map_or_else(String::new, |folder| {
        format!("cd -- {} || exit {NO_FOLDER}\n", quoted_folder(folder))
    });
    // The account's profile sets PATH, and may change the folder.
    let (text, argument) = match order.work {
        Work::Typed(text) => (format!("{enter}{text}"), String::new()),
        Work::BuiltIn(text) => (
            "exec /bin/sh -c \"$1\"".to_owned(),
            quoted(&format!("{enter}{text}")),
        ),
    };
    let shell = match order.run_as {
        // The environment may still name the shell of the account that is signed in.
        Some(_) => "shell=$(getent passwd \"$(id -u)\" 2>/dev/null | cut -d: -f7)\n",
        None => "shell=\n",
    };
    let input = if order.limit.is_some() {
        "export GIT_TERMINAL_PROMPT=0\nexec </dev/null\n"
    } else {
        ""
    };
    format!(
        "echo '{BEGIN}'\n\
         export NEX_HOME=\"$1\"\n\
         {input}{shell}\
         shell=${{shell:-${{SHELL:-/bin/sh}}}}\n\
         case ${{shell##*/}} in bash|zsh|ksh|mksh|dash|ash|sh) ;; *) shell=/bin/sh ;; esac\n\
         login=-lc\n\
         \"$shell\" -lc : </dev/null >/dev/null 2>&1 || login=-c\n\
         exec 4>&1\n\
         code=$( {{ {{ \"$shell\" $login {} nex {argument} 2>&1 3>&- 4>&-; echo $? >&3; }} \
           | cat >&4 3>&-; }} 3>&1 )\n\
         exit \"${{code:-1}}\"\n",
        quoted(&text)
    )
}

/// What the server's `sh` reads. Its first line of output names the process.
fn script(order: &Order<'_>) -> String {
    let inner = quoted(&inner(order));
    let start = match order.run_as {
        None => format!("/bin/sh -c {inner} nex \"$HOME\"\n"),
        Some(RunAs { with, user }) => {
            let user = quoted(user);
            // `su -c` alone would take the terminal away from the work.
            let su = "how=-c\n\
                      su --help 2>&1 | grep -q -- --session-command && how=--session-command\n";
            match with {
                SwitchWith::Sudo => {
                    format!("sudo -H -u {user} -- /bin/sh -c {inner} nex \"$HOME\"\n")
                }
                SwitchWith::SudoSu => {
                    format!("{su}sudo su -s /bin/sh \"$how\" {inner} {user} nex \"$HOME\"\n")
                }
                SwitchWith::Su => {
                    format!("{su}su -s /bin/sh \"$how\" {inner} {user} nex \"$HOME\"\n")
                }
            }
        }
    };
    // Without the echo, nothing that is typed can end up in the output.
    format!(
        "exec 2>&1\n\
         stty -echo -opost 2>/dev/null\n\
         echo \"{MARK}$$\"\n\
         {start}\
         exit $?\n"
    )
}

/// Ends the process and everything it started. `kill` gets no `--`, which dash does not know.
struct Killer {
    connection: Arc<ManagedConnection>,
    lifecycle: Lifecycle,
    writer: Arc<dyn ShellWriter>,
    process: Option<u32>,
}

impl Drop for Killer {
    fn drop(&mut self) {
        let Some(process) = self.process else {
            return;
        };
        let (connection, writer) = (self.connection.clone(), self.writer.clone());
        let script = format!(
            "group() {{\n\
               found=$(ps -o pgid= -p \"$1\" 2>/dev/null | tr -d ' ')\n\
               [ -n \"$found\" ] || found=$(sed 's/.*) //' \"/proc/$1/stat\" 2>/dev/null | cut -d' ' -f3)\n\
               echo \"$found\"\n\
             }}\n\
             target=$(group {process})\n\
             [ -n \"$target\" ] && [ \"$target\" -gt 1 ] && [ \"$target\" != \"$(group $$)\" ] || exit 0\n\
             kill -TERM \"-$target\" || exit 0\n\
             for _ in 1 2 3 4 5 6 7 8; do\n\
               sleep 1\n\
               kill -0 \"-$target\" 2>/dev/null || exit 0\n\
             done\n\
             kill -KILL \"-$target\"\n"
        );
        self.lifecycle.spawn(async move {
            // Another account's processes can't be killed from here. The terminal reaches them:
            // first with Ctrl+C, and then by going away.
            let _ = writer.write(vec![INTERRUPT]).await;
            tokio::time::sleep(INTERRUPT_TIME).await;
            writer.close().await;
            let killed = connection.transport.run_script(&script, KILL_TIMEOUT).await;
            if let Err(error) = killed {
                tracing::warn!(code = ?error.code, "a command may still run on the server");
            }
        });
    }
}

/// How far the server has come.
enum Stage {
    /// Its first line is still to come.
    Starting(Vec<u8>),
    /// Signing in to the account that does the work. Holds what was said about it.
    Switching(Vec<u8>),
    Working,
}

fn not_allowed() -> AppError {
    AppError::new(
        ErrorCode::SshProtocol,
        "This account isn't allowed to run commands.",
    )
}

/// The account that does the work can't be used. The last thing said tells why.
fn switch_failed(said: &[u8]) -> AppError {
    let said = String::from_utf8_lossy(said);
    let reason = said
        .lines()
        .map(|line| line.chars().filter(|c| !c.is_control()).collect::<String>())
        .rfind(|line| !line.trim().is_empty() && asked(line).is_none());
    AppError::new(
        ErrorCode::ReleaseSwitchFailed,
        // Nothing said leaves it empty; the code tells what happened.
        reason.map_or_else(String::new, |reason| {
            reason.trim().chars().take(300).collect()
        }),
    )
}

/// The question that the output since the last answer ends with, and how long to wait before
/// taking it for one.
fn pending_question(recent: &[u8], is_switching: bool) -> Option<(Asked, Duration)> {
    let text = String::from_utf8_lossy(recent);
    let asked = asked(&text);
    if is_switching {
        // Nothing but the sign-in talks here, in whatever language.
        let last = text.rsplit('\n').next().unwrap_or_default().trim();
        let text = asked.map_or_else(|| last.chars().take(300).collect(), |asked| asked.text);
        let asked = Asked {
            text,
            is_secret: true,
            is_sure: true,
        };
        return (!asked.text.is_empty()).then_some((asked, SURE_AFTER));
    }
    let asked = asked?;
    let after = if asked.is_sure {
        SURE_AFTER
    } else {
        MAYBE_AFTER
    };
    Some((asked, after))
}

/// Does the work and lets `talk` follow it. Returns how it ended; the code is missing when it was
/// killed. Dropping the future ends the command on the server.
pub(super) async fn run(
    connection: &Arc<ManagedConnection>,
    lifecycle: &Lifecycle,
    order: &Order<'_>,
    talk: &mut dyn Talk,
) -> AppResult<Option<u32>> {
    let script = script(order);
    let mut shell = connection.transport.start_script(&script).await?;
    let mut killer = Killer {
        connection: connection.clone(),
        lifecycle: lifecycle.clone(),
        writer: shell.writer.clone(),
        process: None,
    };
    let mut stage = Stage::Starting(Vec::new());
    let mut code = None;
    let mut has_ended = false;
    // Output since the last answer.
    let mut recent = Vec::new();
    let mut coming: Option<(Asked, Instant)> = None;
    let mut question: Option<Asked> = None;
    let mut deadline = order.limit.map(|limit| Instant::now() + limit);
    loop {
        let is_switching = matches!(stage, Stage::Switching(_));
        let is_started = !matches!(stage, Stage::Starting(_));
        let ask_at = coming.as_ref().map(|(_, at)| *at);
        let end_at = if has_ended {
            Some(Instant::now() + DRAIN)
        } else {
            deadline.filter(|_| question.is_none())
        };
        let at =
            |time: Option<Instant>| tokio::time::sleep_until(time.unwrap_or_else(Instant::now));
        let event = tokio::select! {
            biased;
            event = shell.reader.next() => event,
            () = at(ask_at), if ask_at.is_some() && !has_ended => {
                question = coming.take().map(|(asked, _)| asked);
                continue;
            }
            answer = talk.answer(question.as_ref(), is_switching), if is_started && !has_ended => {
                let keys = match answer {
                    Some(answer) => {
                        let line = answer.expose().replace(['\n', '\r'], "");
                        format!("{line}\n").into_bytes()
                    }
                    None => vec![INTERRUPT],
                };
                shell.writer.write(keys).await?;
                (coming, question) = (None, None);
                recent.clear();
                deadline = order.limit.map(|limit| Instant::now() + limit);
                continue;
            }
            () = at(end_at), if end_at.is_some() => {
                if has_ended {
                    None
                } else {
                    return Err(AppError::new(
                        ErrorCode::SshTimeout,
                        "The server took too long to answer.",
                    ));
                }
            }
        };
        let mut data = match event {
            Some(ShellEvent::Output(data)) => data,
            Some(ShellEvent::Exit(Some(status))) => {
                (code, has_ended) = (Some(status), true);
                continue;
            }
            Some(ShellEvent::Snapshot(_)) => continue,
            Some(ShellEvent::Exit(None)) => {
                has_ended = true;
                break;
            }
            None => break,
        };
        if let Stage::Starting(line) = &mut stage {
            line.append(&mut data);
            // The account's own settings may print something first.
            let process = loop {
                let Some(end) = line.iter().position(|byte| *byte == b'\n') else {
                    break None;
                };
                let rest = line.split_off(end + 1);
                let text = String::from_utf8_lossy(line);
                let process = text.strip_prefix(MARK);
                let process = process.and_then(|process| process.trim().parse().ok());
                *line = rest;
                if process.is_some() {
                    data = std::mem::take(line);
                    break process;
                }
            };
            let Some(process) = process else {
                continue;
            };
            killer.process = Some(process);
            stage = Stage::Switching(Vec::new());
        }
        if let Stage::Switching(said) = &mut stage {
            said.append(&mut data);
            let begin = format!("{BEGIN}\n").into_bytes();
            if let Some(at) = said.windows(begin.len()).position(|part| part == begin) {
                data = said.split_off(at + begin.len());
                recent.clear();
                stage = Stage::Working;
                talk.switched();
            } else {
                recent.clone_from(said);
            }
        }
        if matches!(stage, Stage::Working) && !data.is_empty() {
            talk.output(&data);
            recent.extend_from_slice(&data);
        }
        if recent.len() > MAX_RECENT {
            recent.drain(..recent.len() - MAX_RECENT / 2);
        }
        if question.take().is_some() {
            // It went on without an answer.
            talk.withdraw();
        }
        let is_switching = matches!(stage, Stage::Switching(_));
        coming = pending_question(&recent, is_switching)
            .map(|(asked, after)| (asked, Instant::now() + after));
    }
    shell.writer.close().await;
    if !has_ended && connection.transport.is_closed() {
        return Err(AppError::new(
            ErrorCode::SshConnectionLost,
            "The connection was lost. The command may still be running on the server.",
        ));
    }
    killer.process = None;
    match stage {
        Stage::Starting(_) => Err(not_allowed()),
        Stage::Switching(said) => {
            talk.output(&said);
            Err(switch_failed(&said))
        }
        Stage::Working => Ok(code),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_escapes_its_quotes() {
        assert_eq!(quoted("it's"), r"'it'\''s'");
        assert_eq!(quoted_folder("~"), "\"$NEX_HOME\"");
        assert_eq!(quoted_folder("~/my app"), "\"$NEX_HOME\"'/my app'");
        assert_eq!(quoted_folder("/srv/$(id)"), "'/srv/$(id)'");
    }
}
