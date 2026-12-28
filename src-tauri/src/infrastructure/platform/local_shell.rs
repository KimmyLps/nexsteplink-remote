use crate::{
    application::ports::{LocalShell, Shell, ShellEvent, ShellReader, ShellWriter, TerminalSize},
    error::{AppError, AppResult, ErrorCode},
};
use async_trait::async_trait;
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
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

pub struct NativeShell;

#[async_trait]
impl LocalShell for NativeShell {
    async fn open(&self, size: TerminalSize) -> AppResult<Shell> {
        tokio::task::spawn_blocking(move || spawn(size))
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

fn default_shell() -> CommandBuilder {
    #[cfg(windows)]
    let mut command = {
        let mut command = CommandBuilder::new("powershell.exe");
        command.arg("-NoLogo");
        command
    };
    #[cfg(not(windows))]
    let mut command = CommandBuilder::new_default_prog();
    if let Some(home) = std::env::home_dir() {
        command.cwd(home);
    }
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command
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

fn spawn(size: TerminalSize) -> Result<Shell, Box<dyn std::error::Error + Send + Sync>> {
    let pair = native_pty_system().openpty(pty_size(size))?;
    let mut child = pair.slave.spawn_command(default_shell())?;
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
