use crate::{
    application::ports::{LocalShell, Shell, ShellEvent, ShellReader, ShellWriter, TerminalSize},
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    thread,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;

const CHUNK_BYTES: usize = 16 * 1024;
const QUEUED_CHUNKS: usize = 16;
/// How long to wait for trailing output after the shell exits. A background process can
/// hold the terminal open indefinitely.
const DRAIN: Duration = Duration::from_millis(500);

#[cfg(not(windows))]
const BASH_REPORT: &str = include_str!("scripts/report.bash");
#[cfg(not(windows))]
const ZSH_REPORT: &str = include_str!("scripts/report.zsh");
#[cfg(windows)]
const POWERSHELL_REPORT: &str = include_str!("scripts/report.ps1");

pub struct NativeShell {
    /// Where zsh finds the file that makes it report. The user's own files are never changed.
    zsh_dir: PathBuf,
}

impl NativeShell {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            zsh_dir: data_dir.join("zsh"),
        }
    }
}

#[async_trait]
impl LocalShell for NativeShell {
    async fn open(&self, size: TerminalSize, reports: bool) -> AppResult<Shell> {
        let zsh_dir = reports.then(|| self.zsh_dir.clone());
        tokio::task::spawn_blocking(move || spawn(size, zsh_dir))
            .await
            .map_err(|_| AppError::internal())?
            .map_err(|error| {
                tracing::warn!(%error, "local shell could not start");
                AppError::new(
                    ErrorCode::Internal,
                    "Your default shell couldn't be started.",
                )
            })
    }
}

/// With a folder for zsh's file, the shell also reports results and folders.
fn default_shell(zsh_dir: Option<PathBuf>) -> CommandBuilder {
    #[cfg(windows)]
    let mut command = {
        let mut command = CommandBuilder::new("powershell.exe");
        command.arg("-NoLogo");
        if zsh_dir.is_some() {
            command.args(["-NoExit", "-Command", POWERSHELL_REPORT]);
        }
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let mut command = CommandBuilder::new_default_prog();
        if let Some(zsh_dir) = zsh_dir {
            add_reports(&mut command, &zsh_dir);
        }
        command
    };
    if let Some(home) = std::env::home_dir() {
        command.cwd(home);
    }
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command
}

#[cfg(not(windows))]
fn add_reports(command: &mut CommandBuilder, zsh_dir: &Path) {
    let shell = command.get_shell();
    match shell.rsplit('/').next() {
        Some("bash") => {
            let own = command
                .get_env("PROMPT_COMMAND")
                .and_then(|value| value.to_str())
                .map(|value| format!(";{value}"))
                .unwrap_or_default();
            command.env("PROMPT_COMMAND", format!("{}{own}", BASH_REPORT.trim()));
        }
        Some("zsh") => {
            let written = std::fs::create_dir_all(zsh_dir)
                .and_then(|()| std::fs::write(zsh_dir.join(".zshenv"), ZSH_REPORT));
            if let Err(error) = written {
                tracing::warn!(%error, "zsh will not report results");
                return;
            }
            if let Some(own) = command.get_env("ZDOTDIR").map(ToOwned::to_owned) {
                command.env("NEX_ZDOTDIR", own);
            }
            command.env("ZDOTDIR", zsh_dir);
        }
        // Others, such as fish 4, report by themselves or not at all.
        _ => {}
    }
}

fn pty_size(size: TerminalSize) -> PtySize {
    PtySize {
        rows: size.rows,
        cols: size.columns,
        pixel_width: 0,
        pixel_height: 0,
    }
}

type Master = Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>;

fn spawn(
    size: TerminalSize,
    zsh_dir: Option<PathBuf>,
) -> Result<Shell, Box<dyn std::error::Error + Send + Sync>> {
    let pair = native_pty_system().openpty(pty_size(size))?;
    let mut child = pair.slave.spawn_command(default_shell(zsh_dir))?;
    drop(pair.slave);
    let killer = child.clone_killer();
    let mut output = pair.master.try_clone_reader()?;
    let mut input = pair.master.take_writer()?;
    let master: Master = Arc::new(Mutex::new(Some(pair.master)));

    // The bounded queue makes the shell wait when the terminal can't keep up.
    let (events, receiver) = mpsc::channel(QUEUED_CHUNKS);
    let chunks = events.clone();
    let reading = thread::Builder::new()
        .name("local-shell-output".into())
        .spawn(move || {
            let mut buffer = vec![0; CHUNK_BYTES];
            while let Ok(count) = output.read(&mut buffer) {
                if count == 0
                    || chunks
                        .blocking_send(ShellEvent::Output(buffer[..count].to_vec()))
                        .is_err()
                {
                    break;
                }
            }
        })?;
    let held = master.clone();
    thread::Builder::new()
        .name("local-shell-exit".into())
        .spawn(move || {
            let code = child
                .wait()
                .ok()
                .filter(|status| status.signal().is_none())
                .map(|status| status.exit_code());
            // Windows only ends the output stream once the pseudo console is closed.
            held.lock().unwrap_or_else(PoisonError::into_inner).take();
            let deadline = Instant::now() + DRAIN;
            while !reading.is_finished() && Instant::now() < deadline {
                thread::sleep(Duration::from_millis(5));
            }
            let _ = events.blocking_send(ShellEvent::Exit(code));
        })?;
    let (keys, mut queue) = mpsc::channel::<Vec<u8>>(QUEUED_CHUNKS);
    thread::Builder::new()
        .name("local-shell-input".into())
        .spawn(move || {
            while let Some(data) = queue.blocking_recv() {
                if input.write_all(&data).and_then(|()| input.flush()).is_err() {
                    break;
                }
            }
        })?;
    Ok(Shell {
        reader: Box::new(Reader {
            receiver,
            ended: false,
        }),
        writer: Arc::new(Writer {
            keys,
            master,
            killer: Mutex::new(killer),
        }),
    })
}

struct Reader {
    receiver: mpsc::Receiver<ShellEvent>,
    ended: bool,
}

#[async_trait]
impl ShellReader for Reader {
    async fn next(&mut self) -> Option<ShellEvent> {
        if self.ended {
            return None;
        }
        let event = self.receiver.recv().await;
        self.ended = matches!(event, Some(ShellEvent::Exit(_)) | None);
        event
    }
}

struct Writer {
    keys: mpsc::Sender<Vec<u8>>,
    master: Master,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
}

#[async_trait]
impl ShellWriter for Writer {
    async fn write(&self, data: Vec<u8>) -> AppResult<()> {
        self.keys
            .send(data)
            .await
            .map_err(|_| AppError::not_found("terminal"))
    }

    async fn resize(&self, size: TerminalSize) -> AppResult<()> {
        let master = self.master.lock().unwrap_or_else(PoisonError::into_inner);
        match master.as_ref() {
            Some(master) => master
                .resize(pty_size(size))
                .map_err(|_| AppError::internal()),
            None => Ok(()),
        }
    }

    async fn close(&self) {
        // Fails when the shell has already exited, which is fine.
        let _ = self
            .killer
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .kill();
    }
}
