//! Runs a command on a server for as long as it takes, and ends it when nobody waits any more.

use super::connections::ManagedConnection;
use crate::{
    application::{lifecycle::Lifecycle, ports::ShellEvent},
    error::{AppError, AppResult, ErrorCode},
};
use std::{sync::Arc, time::Duration};

/// Folders that can't be entered end the command with this.
pub(super) const NO_FOLDER: u32 = 96;
const MARK: &str = "@@nex ";
/// The output of a program that was just killed may still be on its way.
const DRAIN: Duration = Duration::from_secs(2);
const KILL_TIMEOUT: Duration = Duration::from_secs(15);

pub(super) enum Work {
    /// Read by the account's own shell, as if typed there.
    Typed(String),
    /// Written for `sh`. Runs with the programs that the account's own shell finds.
    BuiltIn(String),
}

/// Quotes text for a shell. Unlike `shell_quote` it takes any text except a zero byte.
pub(super) fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\0', "").replace('\'', r"'\''"))
}

/// A folder that has passed `code_folder`, with `~` left for the shell to look up.
pub(super) fn quoted_folder(folder: &str) -> String {
    match folder.strip_prefix('~') {
        Some("") => "\"$HOME\"".to_owned(),
        Some(rest) => format!("\"$HOME\"{}", quoted(rest)),
        None => quoted(folder),
    }
}

/// What the server's `sh` reads. Its first line of output names the process.
fn script(work: &Work, folder: Option<&str>) -> String {
    let enter = folder.map_or_else(String::new, |folder| {
        format!("cd -- {} || exit {NO_FOLDER}\n", quoted_folder(folder))
    });
    // The account's profile sets PATH, and may change the folder.
    let (inner, argument) = match work {
        Work::Typed(text) => (format!("{enter}{text}"), String::new()),
        Work::BuiltIn(text) => (
            "exec /bin/sh -c \"$1\"".to_owned(),
            quoted(&format!("{enter}{text}")),
        ),
    };
    format!(
        "exec 2>&1\n\
         echo \"{MARK}$$\"\n\
         shell=${{SHELL:-/bin/sh}}\n\
         case ${{shell##*/}} in bash|zsh|ksh|mksh|dash|ash|sh) ;; *) shell=/bin/sh ;; esac\n\
         login=-lc\n\
         \"$shell\" -lc : </dev/null >/dev/null 2>&1 || login=-c\n\
         \"$shell\" $login {} nex {argument} </dev/null\n\
         exit $?\n",
        quoted(&inner)
    )
}

/// Ends the process and everything it started. `kill` gets no `--`, which dash does not know.
struct Killer {
    connection: Arc<ManagedConnection>,
    lifecycle: Lifecycle,
    process: Option<u32>,
}

impl Drop for Killer {
    fn drop(&mut self) {
        let Some(process) = self.process else {
            return;
        };
        let connection = self.connection.clone();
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
            let killed = connection.transport.run_script(&script, KILL_TIMEOUT).await;
            if let Err(error) = killed {
                tracing::warn!(code = ?error.code, "a command may still run on the server");
            }
        });
    }
}

/// Runs `work` and hands its output to `output` as it comes. Returns how it ended; the code is
/// missing when it was killed. Dropping the future ends the command on the server.
pub(super) async fn run(
    connection: &Arc<ManagedConnection>,
    lifecycle: &Lifecycle,
    folder: Option<&str>,
    work: &Work,
    mut output: impl FnMut(&[u8]),
) -> AppResult<Option<u32>> {
    let script = script(work, folder);
    let mut shell = connection.transport.start_script(&script).await?;
    let mut killer = Killer {
        connection: connection.clone(),
        lifecycle: lifecycle.clone(),
        process: None,
    };
    let mut first_line = Some(Vec::new());
    let mut code = None;
    let mut has_ended = false;
    loop {
        let next = shell.reader.next();
        let event = if has_ended {
            tokio::time::timeout(DRAIN, next).await.unwrap_or_default()
        } else {
            next.await
        };
        match event {
            Some(ShellEvent::Output(data)) => {
                let Some(line) = &mut first_line else {
                    output(&data);
                    continue;
                };
                line.extend_from_slice(&data);
                let Some(end) = line.iter().position(|byte| *byte == b'\n') else {
                    continue;
                };
                let text = String::from_utf8_lossy(&line[..end]);
                killer.process = text
                    .strip_prefix(MARK)
                    .and_then(|process| process.trim().parse().ok());
                let rest = line.split_off(end + 1);
                first_line = None;
                if !rest.is_empty() {
                    output(&rest);
                }
            }
            Some(ShellEvent::Exit(Some(status))) => {
                (code, has_ended) = (Some(status), true);
            }
            Some(ShellEvent::Exit(None)) => {
                has_ended = true;
                break;
            }
            None => break,
        }
    }
    shell.writer.close().await;
    if !has_ended && connection.transport.is_closed() {
        return Err(AppError::new(
            ErrorCode::SshConnectionLost,
            "The connection was lost. The command may still be running on the server.",
        ));
    }
    killer.process = None;
    if first_line.is_some() {
        // Something else than `sh` answered.
        return Err(AppError::new(
            ErrorCode::SshProtocol,
            "This account isn't allowed to run commands.",
        ));
    }
    Ok(code)
}

/// The same for short work whose output is read by the app.
pub(super) async fn capture(
    connection: &Arc<ManagedConnection>,
    lifecycle: &Lifecycle,
    folder: Option<&str>,
    work: &Work,
    timeout: Duration,
) -> AppResult<(String, Option<u32>)> {
    const MAX_BYTES: usize = 1024 * 1024;
    let mut text = Vec::new();
    let work = run(connection, lifecycle, folder, work, |data| {
        if text.len() < MAX_BYTES {
            text.extend_from_slice(data);
        }
    });
    let code = tokio::time::timeout(timeout, work).await.map_err(|_| {
        AppError::new(ErrorCode::SshTimeout, "The server took too long to answer.")
    })??;
    Ok((String::from_utf8_lossy(&text).into_owned(), code))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_escapes_its_quotes() {
        assert_eq!(quoted("it's"), r"'it'\''s'");
        assert_eq!(quoted_folder("~"), "\"$HOME\"");
        assert_eq!(quoted_folder("~/my app"), "\"$HOME\"'/my app'");
        assert_eq!(quoted_folder("/srv/$(id)"), "'/srv/$(id)'");
    }
}
