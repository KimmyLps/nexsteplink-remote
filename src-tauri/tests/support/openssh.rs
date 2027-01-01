#![allow(dead_code)]

//! A private OpenSSH server for the current user.

use std::{
    fs,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::Duration,
};
use tempfile::TempDir;

pub struct OpenSsh {
    pub port: u16,
    pub dir: TempDir,
    process: Child,
}

pub fn keygen(path: &Path, passphrase: &str) {
    let status = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", passphrase, "-f"])
        .arg(path)
        .status()
        .expect("ssh-keygen is needed for these tests");
    assert!(status.success());
}

fn sshd() -> PathBuf {
    ["/usr/sbin/sshd", "/usr/local/sbin/sshd"]
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.exists())
        .expect("an OpenSSH server is needed for these tests")
}

fn spawn(dir: &Path, port: u16) -> Child {
    let mut command = Command::new(sshd());
    command
        .args(["-D", "-f", "/dev/null", "-p", &port.to_string(), "-h"])
        .arg(dir.join("host"));
    for option in [
        "ListenAddress=127.0.0.1".to_owned(),
        format!("AuthorizedKeysFile={}", dir.join("authorized").display()),
        "StrictModes=no".into(),
        "PidFile=none".into(),
        "PermitRootLogin=yes".into(),
        "Subsystem=sftp internal-sftp".into(),
        // Programs that a test puts there are found before the real ones. The home keeps the
        // account's own shell settings from changing that.
        format!(
            "SetEnv=HOME={} {}PATH={}:{}",
            dir.display(),
            // Without one, the old bash of macOS takes letters apart.
            if cfg!(target_os = "macos") {
                "LC_ALL=en_US.UTF-8 "
            } else {
                ""
            },
            dir.join("bin").display(),
            std::env::var("PATH").unwrap()
        ),
    ] {
        command.args(["-o", &option]);
    }
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    for _ in 0..500 {
        if TcpStream::connect(("127.0.0.1", port)).is_ok() {
            return child;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let _ = child.kill();
    let _ = child.wait();
    panic!("sshd did not start");
}

impl OpenSsh {
    pub fn start() -> Self {
        let dir = TempDir::new().unwrap();
        let path = dir.path();
        keygen(&path.join("host"), "");
        keygen(&path.join("user"), "");
        keygen(&path.join("locked"), "open sesame");
        let keys =
            ["user.pub", "locked.pub"].map(|name| fs::read_to_string(path.join(name)).unwrap());
        fs::write(path.join("authorized"), keys.concat()).unwrap();
        let port = TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        Self {
            process: spawn(path, port),
            port,
            dir,
        }
    }

    pub fn key(&self) -> PathBuf {
        self.dir.path().join("user")
    }

    /// Comes back on the same port with a different identity.
    pub fn change_host_key(&mut self) {
        self.stop();
        for name in ["host", "host.pub"] {
            fs::rename(
                self.dir.path().join(name),
                self.dir.path().join(format!("old-{name}")),
            )
            .unwrap();
        }
        keygen(&self.dir.path().join("host"), "");
        self.process = spawn(self.dir.path(), self.port);
    }

    pub fn restore_old_host_key(&mut self) {
        self.stop();
        fs::rename(
            self.dir.path().join("old-host"),
            self.dir.path().join("host"),
        )
        .unwrap();
        self.process = spawn(self.dir.path(), self.port);
    }

    fn stop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

impl Drop for OpenSsh {
    fn drop(&mut self) {
        self.stop();
    }
}
