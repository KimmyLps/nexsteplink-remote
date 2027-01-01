//! Editing files on a real OpenSSH server.
#![cfg(unix)]

#[path = "support/openssh.rs"]
mod openssh;
mod support;

use nex_remote_lib::{
    application::use_cases::{
        edits::{EditOutcome, EditSave, EditedFile},
        sessions::FileAccess,
    },
    domain::{secret::Secret, server::AuthMethod},
    error::ErrorCode,
};
use openssh::OpenSsh;
use std::{
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
};
use support::*;

struct Desk {
    app: TestApp,
    server: OpenSsh,
    access: FileAccess,
}

impl Desk {
    async fn new() -> Self {
        let server = OpenSsh::start();
        let app = TestApp::start().await;
        let id = app
            .add_server(server.port, AuthMethod::PrivateKey, Some(&server.key()))
            .await;
        app.trust(id, None).await;
        let opened = app
            .state
            .sessions
            .open_files(request(id, None))
            .await
            .unwrap();
        let access = app.state.sessions.file_access(opened.session_id).unwrap();
        Self {
            app,
            server,
            access,
        }
    }

    fn file(&self, name: &str, text: &str) -> PathBuf {
        let path = self.server.dir.path().join(name);
        fs::write(&path, text).unwrap();
        path
    }

    fn program(&self, name: &str, text: &str) {
        let bin = self.server.dir.path().join("bin");
        fs::create_dir_all(&bin).unwrap();
        let path = bin.join(name);
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    async fn open(&self, path: &Path) -> EditedFile {
        let path = path.to_str().unwrap();
        let edits = &self.app.state.edits;
        edits.open(&self.access, path, false, None).await.unwrap()
    }

    async fn save(
        &self,
        path: &Path,
        file: &EditedFile,
        text: &str,
        password: Option<&str>,
    ) -> Result<EditOutcome, ErrorCode> {
        let save = EditSave {
            text: text.to_owned(),
            has_windows_lines: file.has_windows_lines,
            seen: file.seen.clone(),
            as_root: password.is_some(),
            password: password.map(|typed| Secret::new(typed.to_owned())),
        };
        let edits = &self.app.state.edits;
        edits
            .save(&self.access, path.to_str().unwrap(), save)
            .await
            .map_err(|error| error.code)
    }
}

/// Where the earlier versions are, in the home that the server gives.
async fn kept(desk: &Desk, path: &Path) -> PathBuf {
    let name = std::process::Command::new("sh")
        .args(["-c", "printf %s \"$1\" | sha256sum | cut -c1-64", "sh"])
        .arg(path.canonicalize().unwrap())
        .output()
        .unwrap();
    let home = desk.server.dir.path();
    home.join(".local/state/nex-remote/files")
        .join(String::from_utf8(name.stdout).unwrap().trim())
}

#[tokio::test(flavor = "multi_thread")]
async fn saves_over_a_file_and_keeps_what_was_there() {
    let desk = Desk::new().await;
    let path = desk.file("it's a shop.conf", "one\r\ntwo\r\n");
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).unwrap();
    let link = desk.server.dir.path().join("enabled.conf");
    symlink(&path, &link).unwrap();

    let mut file = desk.open(&link).await;
    assert_eq!(file.text, "one\ntwo\n");
    assert!(file.has_windows_lines && !file.needs_root);
    assert_eq!(
        file.real_path,
        path.canonicalize().unwrap().to_str().unwrap()
    );
    for turn in 0..11 {
        let text = format!("one\n{turn}\n");
        let Ok(EditOutcome::Saved { seen, versions }) = desk.save(&link, &file, &text, None).await
        else {
            panic!("not saved")
        };
        (file.seen, file.versions) = (seen, versions);
    }
    assert_eq!(fs::read_to_string(&path).unwrap(), "one\r\n10\r\n");
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink());
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o640);

    // The ten newest are left, for nobody else to read.
    assert_eq!(file.versions.len(), 10);
    let edits = &desk.app.state.edits;
    let link = link.to_str().unwrap();
    let newest = edits.version(&desk.access, link, file.versions[0]).await;
    assert_eq!(newest.unwrap(), "one\n9\n");
    let oldest = edits.version(&desk.access, link, file.versions[9]).await;
    assert_eq!(oldest.unwrap(), "one\n0\n");
    let folder = kept(&desk, &path).await;
    let left: Vec<_> = fs::read_dir(&folder).unwrap().flatten().collect();
    assert_eq!(left.len(), 10);
    assert!(
        left.iter()
            .all(|copy| copy.metadata().unwrap().mode() & 0o777 == 0o600)
    );
    let beside = fs::read_dir(desk.server.dir.path()).unwrap().flatten();
    assert!(
        beside
            .map(|entry| entry.file_name())
            .all(|name| !name.to_string_lossy().starts_with(".nex"))
    );
    fs::remove_dir_all(folder).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn saves_nothing_over_what_somebody_else_wrote() {
    let desk = Desk::new().await;
    let path = desk.file("deploy.sh", "one\n");
    let file = desk.open(&path).await;
    fs::write(&path, "theirs\n").unwrap();
    let Ok(EditOutcome::Moved { text, seen, .. }) = desk.save(&path, &file, "mine\n", None).await
    else {
        panic!("saved")
    };
    assert_eq!(text, "theirs\n");
    assert_eq!(fs::read_to_string(&path).unwrap(), "theirs\n");
    // Another name for the same file goes on naming the same file.
    let other = desk.server.dir.path().join("other.sh");
    fs::hard_link(&path, &other).unwrap();
    let file = EditedFile { seen, ..file };
    let saved = desk.save(&path, &file, "mine\n", None).await;
    assert!(matches!(saved, Ok(EditOutcome::Saved { .. })));
    assert_eq!(fs::read_to_string(&other).unwrap(), "mine\n");
    fs::remove_dir_all(kept(&desk, &path).await).unwrap();

    fs::write(&path, b"\0\x01").unwrap();
    let edits = &desk.app.state.edits;
    let access = &desk.access;
    let open = |path: PathBuf| async move {
        edits
            .open(access, path.to_str().unwrap(), false, None)
            .await
            .unwrap_err()
            .code
    };
    assert_eq!(open(path.clone()).await, ErrorCode::EditNotText);
    let big = desk.file("big.log", &"x".repeat(2 * 1024 * 1024 + 1));
    assert_eq!(open(big).await, ErrorCode::EditTooBig);
    let gone = desk.server.dir.path().join("gone");
    assert_eq!(open(gone).await, ErrorCode::SftpNotFound);
}

#[tokio::test(flavor = "multi_thread")]
async fn asks_sudo_with_the_password_that_was_typed() {
    let desk = Desk::new().await;
    desk.program("sudo", include_str!("support/sudo.sh"));
    fs::write(desk.server.dir.path().join("password"), "open sesame").unwrap();
    desk.program(
        "nginx",
        "#!/bin/sh\n\
         dir=$(dirname \"$0\")/..\n\
         [ \"$1\" = -s ] && { echo \"$2\" >>\"$dir/reloads\"; exit; }\n\
         grep -q ';$' \"$dir/shop.conf\" && { echo ok; exit 0; }\n\
         echo \"nginx: [emerg] directive \\\"listen\\\" is not terminated by \\\";\\\" in $dir/shop.conf:1\"\n\
         exit 1\n",
    );
    desk.program("systemctl", "#!/bin/sh\nexit 3\n");
    let path = desk.file("shop.conf", "listen 80;\n");
    let file = desk.open(&path).await;
    assert!(file.has_nginx);
    let edits = &desk.app.state.edits;
    // A test that runs as root needs no sudo.
    let is_root = username() == "root";
    if !is_root {
        for (typed, code) in [
            ("", ErrorCode::SudoPasswordNeeded),
            ("wrong", ErrorCode::SudoPasswordWrong),
        ] {
            let refused = desk.save(&path, &file, "listen 80\n", Some(typed)).await;
            assert_eq!(refused.unwrap_err(), code);
            assert_eq!(fs::read_to_string(&path).unwrap(), "listen 80;\n");
        }
        let error = edits.check_nginx(&desk.access, None).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::SudoPasswordNeeded);
    }
    let saved = desk
        .save(&path, &file, "listen 80\n", Some("open sesame"))
        .await;
    assert!(matches!(saved, Ok(EditOutcome::Saved { .. })));
    assert_eq!(fs::read_to_string(&path).unwrap(), "listen 80\n");

    // The same password does for what follows.
    let check = edits.check_nginx(&desk.access, None).await.unwrap();
    assert!(!check.is_fine);
    assert_eq!(check.line, Some(1));
    let error = edits.reload_nginx(&desk.access, None).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NginxFailed);
    let reloads = desk.server.dir.path().join("reloads");
    assert!(!reloads.exists());
    fs::write(&path, "listen 80;\n").unwrap();
    edits.reload_nginx(&desk.access, None).await.unwrap();
    assert_eq!(fs::read_to_string(reloads).unwrap(), "reload\n");

    let read = edits
        .open(&desk.access, path.to_str().unwrap(), true, None)
        .await
        .unwrap();
    assert_eq!(read.text, "listen 80;\n");
    assert!(read.needs_root);
    fs::remove_dir_all(kept(&desk, &path).await).unwrap();
}
