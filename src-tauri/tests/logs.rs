//! Reading logs over a real OpenSSH server, and from pods.
#![cfg(unix)]

#[path = "support/openssh.rs"]
mod openssh_support;
mod support;

use nex_remote_lib::domain::{ids::*, logs::*, secret::Secret, server::*};
use openssh_support::OpenSsh;
use std::{fs, io::Write, os::unix::fs::PermissionsExt, path::PathBuf};
use support::*;

const PASSWORD: &str = "Correct horse 1";

struct Page {
    app: TestApp,
    ssh: OpenSsh,
    server: ServerId,
}

impl Page {
    async fn start() -> Self {
        let app = TestApp::start().await;
        let ssh = OpenSsh::start();
        fs::create_dir(ssh.dir.path().join("bin")).unwrap();
        let key = ssh.key();
        let server = app
            .add_server(ssh.port, AuthMethod::PrivateKey, Some(&key))
            .await;
        app.trust(server, None).await;
        Self { app, ssh, server }
    }

    fn program(&self, name: &str, script: &str) {
        let path = self.ssh.dir.path().join("bin").join(name);
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn path(&self, name: &str) -> PathBuf {
        self.ssh.dir.path().join(name)
    }

    fn file(&self, name: &str) -> LogPlace {
        LogPlace::File {
            server_id: self.server,
            path: self.path(name).to_str().unwrap().to_owned(),
        }
    }

    fn append(&self, name: &str, text: &str) {
        let mut file = fs::OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.path(name))
            .unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn show(&self, places: Vec<LogPlace>) {
        self.app.state.logs.show(places, 60).unwrap();
    }

    fn look(&self, text: &str) -> LogPage {
        self.app.state.logs.query(&query(text))
    }

    fn texts(&self, text: &str) -> Vec<String> {
        self.look(text)
            .lines
            .into_iter()
            .map(|line| line.text)
            .collect()
    }
}

fn query(text: &str) -> LogQuery {
    LogQuery {
        text: text.into(),
        level: LogLevel::Normal,
        minutes: 60,
        hidden: Vec::new(),
        names: Vec::new(),
        until: None,
        around: None,
        limit: 200,
    }
}

fn now() -> i64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.unwrap().as_millis() as i64
}

/// Seconds ago, as if the clock was in another zone.
fn local(ago: i64, zone_hours: i64) -> String {
    utc_text(now() - ago * 1000 + zone_hours * 3_600_000)[..19].replace('T', " ")
}

#[tokio::test]
async fn many_logs_are_read_as_one_in_the_order_of_time() {
    let page = Page::start().await;
    // One program writes in UTC and the other in the time of Bangkok, and neither says so.
    page.append("laravel.log", &format!(
        "[{}] production.INFO: old\n[{}] production.ERROR: pay req=7f3a failed\n#0 {{main}}\n[{}] production.INFO: third\n",
        local(7200, 0), local(30, 0), local(1, 0),
    ));
    page.append(
        "nginx.log",
        &format!(
            "{} [notice] 1#1: second req=7f3a\n{} [warn] 1#1: fourth\n",
            local(20, 7).replace('-', "/"),
            local(0, 7).replace('-', "/"),
        ),
    );
    page.program("journalctl", &format!(
        "#!/bin/sh\ncase \"$*\" in *' -f '*) ;; *) exit 0;; esac\necho '{}.000000 web php[1]: before all'\nexec sleep 60\n",
        now() / 1000 - 40,
    ));
    // The real one knows that there is no such service here.
    page.program("systemctl", "#!/bin/sh\necho LoadState=loaded\n");
    let service = LogPlace::Service {
        server_id: page.server,
        name: "php-fpm".into(),
    };
    page.show(vec![
        page.file("laravel.log"),
        page.file("nginx.log"),
        service,
    ]);
    eventually("all is read", || page.look("").total == 6).await;
    let texts = page.texts("");
    let order = [
        "before all",
        "production.ERROR",
        "#0 {main}",
        "second",
        "third",
        "fourth",
    ];
    for (text, part) in texts.iter().zip(order) {
        assert!(text.contains(part), "{texts:?}");
    }
    let all = page.look("");
    assert_eq!(
        (
            all.errors,
            all.bins.iter().map(|bin| bin.lines).sum::<usize>()
        ),
        (1, 6)
    );

    // Searching goes across all of them.
    assert_eq!(page.texts("REQ=7f3a").len(), 2);
    assert_eq!(page.texts("req=7f3a -second").len(), 1);
    assert_eq!(page.texts(r"/7f\d\w/").len(), 2);
    assert!(page.look("/7f(/").is_bad_pattern);
    let mut named = query("shop third");
    named.names = all
        .sources
        .iter()
        .map(|source| (source.id, "shop-server".into()))
        .collect();
    assert_eq!(page.app.state.logs.query(&named).total, 1);
    let mut warnings = query("");
    warnings.level = LogLevel::Warning;
    assert_eq!(page.app.state.logs.query(&warnings).total, 2);

    // The lines around one come from its own log.
    let error = page.look("production.ERROR").lines.remove(0);
    let around = page.app.state.logs.around(error.id);
    assert_eq!(around.len(), 3);
    assert!(around[2].text.contains("third"));

    // New lines arrive by themselves, and wait while the page is paused.
    let mut paused = query("");
    paused.until = Some(all.newest);
    page.append(
        "nginx.log",
        &format!("{} [notice] 1#1: fifth\n", local(0, 7).replace('-', "/")),
    );
    eventually("the new line is here", || page.look("").total == 7).await;
    let held = page.app.state.logs.query(&paused);
    assert_eq!((held.total, held.held), (6, 1));
    let (text, lines) = page.app.state.logs.text(&query("fifth"));
    assert!(lines == 1 && text.contains("nginx.log: ") && text.ends_with("fifth\n"));

    // Fewer sources keep what they have. The rest is ended on the server.
    page.show(vec![page.file("nginx.log")]);
    assert_eq!(page.look("").total, 3);
    page.app.state.logs.close();
    assert_eq!(page.look("").total, 0);
}

#[tokio::test]
async fn a_source_that_cannot_be_read_says_why() {
    let page = Page::start().await;
    page.program("docker", "#!/bin/sh\ncase \"$1 $6\" in\n'inspect gone') echo 'Error: No such container: gone' >&2; exit 1;;\n'inspect shut') echo 'permission denied while trying to connect' >&2; exit 1;;\n'inspect '*) echo abc;;\n'logs '*) echo \"$(date -u +%Y-%m-%dT%H:%M:%S.123456789Z) hello from the app\"; exec sleep 60;;\nesac\n");
    page.program("journalctl", "#!/bin/sh\necho 'Hint: You are currently not seeing messages from other users and the system.' >&2\n");
    let server_id = page.server;
    let container = |name: &str| LogPlace::Container {
        server_id,
        name: name.into(),
    };
    let service = LogPlace::Service {
        server_id,
        name: "nginx".into(),
    };
    page.show(vec![
        page.file("nothing.log"),
        container("gone"),
        container("shut"),
        service,
        container("app"),
    ]);
    let state = |at: usize| page.look("").sources[at].state.clone();
    eventually("all have answered", || {
        !(0..5).any(|at| matches!(state(at), LogState::Connecting)) && page.look("").total == 1
    })
    .await;
    assert!(matches!(state(0), LogState::Missing));
    assert!(matches!(state(1), LogState::Missing));
    assert!(matches!(state(2), LogState::Denied));
    assert!(matches!(state(3), LogState::Denied));
    assert!(matches!(state(4), LogState::Reading));
    assert_eq!(page.texts(""), ["hello from the app"]);
}

#[tokio::test]
async fn a_file_is_read_as_root_after_the_password() {
    let page = Page::start().await;
    page.program("sudo", include_str!("support/sudo.sh"));
    fs::write(page.path("password"), PASSWORD).unwrap();
    page.append("secret.log", &format!("{} INFO hello\n", local(5, 0)));
    page.show(vec![page.file("secret.log")]);
    let source = || page.look("").sources.remove(0);
    let logs = &page.app.state.logs;
    logs.retry(source().id, true).unwrap();
    let asks = |again: bool| move |state: LogState| matches!(state, LogState::Asking { is_again, .. } if is_again == again);
    eventually("it asks", || asks(false)(source().state)).await;
    logs.answer(source().id, Some(Secret::new("wrong".into())))
        .unwrap();
    eventually("it asks again", || asks(true)(source().state)).await;
    logs.answer(source().id, Some(Secret::new(PASSWORD.into())))
        .unwrap();
    eventually("it is read", || matches!(source().state, LogState::Reading)).await;
    eventually("the line is here", || page.look("hello").total == 1).await;

    // The next one on the same server doesn't ask, until the page is closed.
    page.append("other.log", &format!("{} INFO again\n", local(5, 0)));
    page.show(vec![page.file("secret.log"), page.file("other.log")]);
    logs.retry(page.look("").sources[1].id, true).unwrap();
    eventually("both are read", || page.look("again").total == 1).await;
}

#[tokio::test]
async fn sets_of_sources_are_kept_without_any_lines() {
    let page = Page::start().await;
    let logs = &page.app.state.logs;
    let places = vec![page.file("a.log"), page.file("a.log"), page.file("b.log")];
    let set = logs.save_set(" Shop ", places).await.unwrap();
    assert_eq!((set.name.as_str(), set.places.len()), ("Shop", 2));
    assert_eq!(logs.sets().await.unwrap(), std::slice::from_ref(&set));
    assert!(logs.save_set("Empty", Vec::new()).await.is_err());
    logs.delete_set(set.id).await.unwrap();
    assert!(logs.sets().await.unwrap().is_empty());
}
