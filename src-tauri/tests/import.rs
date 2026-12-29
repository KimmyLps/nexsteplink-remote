mod support;

use nex_remote_lib::{
    application::use_cases::imports::{ImportChoice, ImportFormat, ImportRow},
    domain::{
        ids::ServerId,
        import::{ImportObstacle, SkipReason},
        on_connect::OnConnect,
        server::{AuthMethod, ServerInput},
        tunnel::TunnelKind,
    },
    error::ErrorCode,
};
use std::fs;
use support::*;

fn choice(row: &ImportRow) -> ImportChoice {
    ImportChoice {
        server: ServerInput {
            name: row.name.clone(),
            hostname: row.hostname.clone(),
            username: row.username.clone().unwrap_or_default(),
            identity_path: row.identity_path.clone(),
            ..server_input(row.port, row.auth_method, None)
        },
        folder: row.folder.clone(),
        commands: row.commands.clone(),
        tunnels: row.tunnels.clone(),
        jump: row.jump,
    }
}

#[tokio::test]
async fn openssh_servers_come_over_with_their_commands_and_tunnels() {
    let app = TestApp::start().await;
    let imports = &app.state.imports;
    assert!(imports.sources().await.unwrap().is_empty());
    let missing = imports.read(ImportFormat::SshConfig).await.unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);

    let ssh = app.dir.path().join("home/.ssh");
    fs::create_dir_all(ssh.join("conf.d")).unwrap();
    fs::write(ssh.join("shop"), "").unwrap();
    fs::write(
        ssh.join("config"),
        "Include conf.d/*.conf\nHost db\n  HostName DB.internal\n  RemoteCommand cd /srv\n  \
         LocalForward 5433 localhost:5432\nHost inner\n  ProxyJump db\n\
         Host lost\n  ProxyJump odd\nHost odd\n  ProxyCommand nc %h %p\nHost *\n  IdentityFile ~/.ssh/gone\n",
    )
    .unwrap();
    fs::write(
        ssh.join("conf.d/a.conf"),
        "Host shop\n  User deploy\n  IdentityFile %d/.ssh/shop.pub\n",
    )
    .unwrap();
    fs::write(ssh.join("conf.d/.hidden.conf"), "Host hidden\n").unwrap();

    let sources = imports.sources().await.unwrap();
    assert_eq!(sources.len(), 1);
    let preview = imports.read(sources[0].format).await.unwrap();
    let [shop, db, inner, lost, _odd] = &preview.servers[..] else {
        panic!("{preview:?}")
    };
    assert!(shop.identity_found && shop.identity_path.as_ref().unwrap().ends_with("shop"));
    assert_eq!(shop.auth_method, AuthMethod::PrivateKey);
    assert_eq!(db.username.as_deref(), Some("local-user"));
    assert!(!db.identity_found && db.identity_path.is_some());
    assert_eq!((inner.obstacle, inner.jump), (None, Some(1)));
    assert_eq!(lost.obstacle, Some(ImportObstacle::JumpHost));
    assert_eq!(preview.skipped[0].reason, SkipReason::Pattern);

    // `inner` comes before the server it needs, as it may in a file.
    let mut chosen = vec![choice(shop), choice(inner), choice(db)];
    chosen[1].jump = Some(9);
    let error = imports.add(chosen.clone()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    chosen[1].jump = Some(1);
    let error = imports.add(chosen.clone()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ValidationFailed);
    chosen[1].jump = Some(2);
    let mut ids = imports.add(chosen).await.unwrap();
    let inner = ids.remove(1);
    let catalog = app.state.catalog.load().await.unwrap();
    let saved = catalog.servers.iter().find(|server| server.id == inner);
    assert_eq!(saved.unwrap().jump_server_id, Some(ids[1]));
    let on_connect = app.state.library.on_connect().await.unwrap();
    assert_eq!(
        (on_connect[0].server_id, &on_connect[0].commands[..]),
        (ids[1], &["cd /srv".to_owned()][..])
    );
    let tunnels = app.state.tunnels.list().await.unwrap();
    let route = &tunnels[0].content.route;
    assert_eq!((route.kind, route.listen_port), (TunnelKind::Local, 5433));
    assert_eq!(tunnels[0].content.server_id, ids[1]);

    let again = imports.read(ImportFormat::SshConfig).await.unwrap();
    let existing: Vec<Option<ServerId>> = again.servers.iter().map(|row| row.existing).collect();
    assert_eq!(existing[..3], [Some(ids[0]), Some(ids[1]), Some(inner)]);

    // Commands and tunnels go with their server, once nothing is reached through it.
    let error = app.state.delete_server(ids[1]).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict);
    app.state.delete_server(inner).await.unwrap();
    app.state.delete_server(ids[1]).await.unwrap();
    assert!(app.state.library.on_connect().await.unwrap().is_empty());
    assert!(app.state.tunnels.list().await.unwrap().is_empty());
}

#[tokio::test]
async fn mobaxterm_folders_become_groups_and_one_bad_server_stops_all() {
    let app = TestApp::start().await;
    let asia = app.state.catalog.save_group(None, "asia".into(), None, 0);
    let asia = asia.await.unwrap();
    let file = app.dir.path().join("export.mxtsessions");
    fs::write(
        &file,
        "[Bookmarks]\r\nSubRep=\r\nImgNum=42\r\n[Bookmarks_1]\r\nSubRep=Asia\\Web\r\nImgNum=41\r\n\
         one=#109#0%10.0.0.1%22%root%%-1%-1%#x\r\ntwo=#109#0%10.0.0.2%22%<default>%%-1%-1%#x\r\n",
    )
    .unwrap();
    let imports = &app.state.imports;
    let preview = imports.read_file(file).await.unwrap();
    assert_eq!(preview.source.format, ImportFormat::Mobaxterm);
    let mut choices: Vec<_> = preview.servers.iter().map(choice).collect();

    // The second has no user yet.
    let error = imports.add(choices.clone()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ValidationFailed);
    assert!(error.message.starts_with("two: "), "{}", error.message);
    let catalog = app.state.catalog.load().await.unwrap();
    assert_eq!((catalog.servers.len(), catalog.groups.len()), (0, 1));

    choices[1].server.username = "kim".into();
    imports.add(choices).await.unwrap();
    let catalog = app.state.catalog.load().await.unwrap();
    assert_eq!(catalog.groups.len(), 2);
    let web = catalog.groups.iter().find(|group| group.name == "Web");
    let web = web.unwrap();
    assert_eq!(web.parent_id, Some(asia.id));
    assert!(
        catalog
            .servers
            .iter()
            .all(|server| server.group_id == Some(web.id))
    );

    let binary = app.dir.path().join("binary");
    fs::write(&binary, [0, 1, 2]).unwrap();
    let error = imports.read_file(binary).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ImportUnreadable);
}

#[tokio::test]
async fn commands_on_connecting_are_kept_per_server() {
    let app = TestApp::start().await;
    let server = app.add_server(22, AuthMethod::Agent, None).await;
    let value = |commands: &[&str]| OnConnect {
        server_id: server,
        commands: commands.iter().map(|&command| command.into()).collect(),
        after_reconnect: true,
        in_splits: false,
    };
    let library = &app.state.library;
    library
        .save_on_connect(value(&["cd /srv", " "]))
        .await
        .unwrap();
    library
        .save_on_connect(value(&["cd /srv", "ls"]))
        .await
        .unwrap();
    assert_eq!(
        library.on_connect().await.unwrap(),
        [value(&["cd /srv", "ls"])]
    );
    let unknown = OnConnect {
        server_id: ServerId::new(),
        ..value(&["ls"])
    };
    let error = library.save_on_connect(unknown).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}
