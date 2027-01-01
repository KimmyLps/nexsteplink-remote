mod support;

use nex_remote_lib::{
    application::{config::CoreConfig, use_cases::catalog::SecretUpdate},
    domain::{
        ids::*,
        monitoring::MonitoringPreference,
        server::{AuthMethod, DeletedGroup, ServerGroup, ServerPlace},
        snippet::SnippetInput,
        workspace::{TabConfig, TabType, WorkspaceTab},
    },
    error::ErrorCode,
};
use std::fs;
use support::*;

fn snippet(command: &str) -> SnippetInput {
    SnippetInput {
        name: "Disk".into(),
        description: None,
        command_text: command.into(),
        category: None,
        is_favorite: true,
    }
}

#[tokio::test]
async fn related_writes_roll_back_together() {
    let app = TestApp::start().await;
    let mut input = server_input(22, AuthMethod::Agent, None);
    input.tag_ids = vec![TagId::new()];
    let error = app
        .state
        .catalog
        .create_server(input, SecretUpdate::Keep)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert!(app.state.catalog.load().await.unwrap().servers.is_empty());
}

#[tokio::test]
async fn groups_organise_servers_and_deleting_one_keeps_them() {
    let app = TestApp::start().await;
    let catalog = &app.state.catalog;
    let group = async |name: &str, parent| {
        catalog
            .save_group(None, name.into(), parent, 0)
            .await
            .unwrap()
    };
    let asia = group("Asia", None).await;
    let web = group("Web", None).await;
    let inner = group("web", Some(asia.id)).await;
    let refused = [
        (Some(asia.id), "Asia", Some(inner.id)),
        (None, "asia", None),
        (Some(inner.id), "Web", None),
    ];
    for (id, name, parent) in refused {
        let result = catalog.save_group(id, name.into(), parent, 0).await;
        assert!(result.is_err(), "{name}");
    }

    let mut input = server_input(22, AuthMethod::Agent, None);
    input.group_id = Some(web.id);
    let saved = catalog.create_server(input, SecretUpdate::Keep).await;
    let server_id = saved.unwrap().server.id;
    let place = |group_id| ServerPlace {
        server_id,
        group_id,
    };
    catalog
        .place_servers(vec![place(Some(asia.id))])
        .await
        .unwrap();
    let missing = catalog.place_servers(vec![place(None), place(Some(GroupId::new()))]);
    assert_eq!(missing.await.unwrap_err().code, ErrorCode::NotFound);

    let before = catalog.load().await.unwrap();
    assert_eq!(before.servers[0].group_id, Some(asia.id));
    let deleted = catalog.delete_group(asia.id).await.unwrap();
    let after = catalog.load().await.unwrap();
    assert_eq!(after.servers[0].group_id, None);
    let moved = after.groups.iter().find(|group| group.id == inner.id);
    let moved = moved.unwrap();
    assert_eq!((moved.name.as_str(), moved.parent_id), ("web (2)", None));

    catalog.restore_group(deleted.clone()).await.unwrap();
    let restored = catalog.load().await.unwrap();
    assert_eq!(restored.groups, before.groups);
    assert_eq!(restored.servers[0].group_id, Some(asia.id));

    // Undoing must not make a loop out of groups that moved since.
    let nested = catalog.delete_group(inner.id).await.unwrap();
    catalog
        .save_group(Some(asia.id), "Asia".into(), Some(web.id), 0)
        .await
        .unwrap();
    let looping = DeletedGroup {
        subgroups: vec![ServerGroup {
            parent_id: Some(inner.id),
            ..web
        }],
        ..nested
    };
    assert!(catalog.restore_group(looping).await.is_err());
}

#[tokio::test]
async fn tags_are_unique_and_can_be_assigned_to_many_servers() {
    let app = TestApp::start().await;
    let catalog = &app.state.catalog;
    let tag = catalog
        .save_tag(None, "Caf\u{e9}".into(), Some("#B42318".into()))
        .await
        .unwrap();
    for (id, name) in [
        (None, "CAF\u{c9}"),
        (None, " "),
        (Some(TagId::new()), "other"),
    ] {
        assert!(catalog.save_tag(id, name.into(), None).await.is_err());
    }
    let mut servers = Vec::new();
    for port in [22, 23, 24] {
        let input = server_input(port, AuthMethod::Agent, None);
        let saved = catalog.create_server(input, SecretUpdate::Keep).await;
        servers.push(saved.unwrap().server.id);
    }
    let tagged = async || {
        let servers = catalog.load().await.unwrap().servers;
        let tagged = servers
            .iter()
            .filter(|server| server.tag_ids == vec![tag.id]);
        tagged.count()
    };
    catalog
        .assign_tag(tag.id, &servers[..1], true)
        .await
        .unwrap();
    catalog.assign_tag(tag.id, &servers, true).await.unwrap();
    assert_eq!(tagged().await, 3);
    catalog
        .assign_tag(tag.id, &servers[2..], false)
        .await
        .unwrap();
    assert_eq!(tagged().await, 2);

    let deleted = catalog.delete_tag(tag.id).await.unwrap();
    assert_eq!(tagged().await, 0);
    // A server deleted in the meantime doesn't stop the rest from coming back.
    catalog.delete_server(servers[0]).await.unwrap();
    catalog.restore_tag(deleted).await.unwrap();
    assert_eq!(tagged().await, 1);
}

#[tokio::test]
async fn the_workspace_and_settings_survive_a_restart() {
    let app = TestApp::start().await;
    let tab = |tab_type, title: &str| WorkspaceTab {
        id: TabId::new(),
        server_id: None,
        tab_type,
        title: title.into(),
        config: TabConfig {
            version: 1,
            path: Some("/srv".into()),
            panes: vec![None, Some(ServerId::new())],
            kept: vec![None, Some(KeptId::new())],
        },
    };
    let tabs = vec![tab(TabType::Sftp, "b"), tab(TabType::LocalTerminal, "a")];
    app.state.library.save_tabs(tabs.clone()).await.unwrap();
    let mut settings = app.state.library.load_settings().await.unwrap();
    settings.terminal.font_size = 16;
    app.state
        .library
        .save_settings(settings.clone())
        .await
        .unwrap();
    app.state.shutdown().await;

    let app = TestApp::start_in(app.dir.clone(), CoreConfig::default()).await;
    assert_eq!(app.state.library.load_tabs().await.unwrap(), tabs);
    assert_eq!(app.state.library.load_settings().await.unwrap(), settings);
}

#[tokio::test]
async fn a_backup_restores_after_a_restart_and_bad_files_are_refused() {
    let app = TestApp::start().await;
    let backup = app.dir.path().join("backup.db");
    app.state
        .library
        .save_snippet(None, snippet("df -h"))
        .await
        .unwrap();
    app.state.backup.create(&backup).await.unwrap();
    app.state
        .library
        .save_snippet(None, snippet("du -sh"))
        .await
        .unwrap();

    let junk = app.dir.path().join("junk.db");
    for content in [b"not a database".to_vec(), vec![]] {
        fs::write(&junk, content).unwrap();
        assert_eq!(
            app.state.backup.restore(&junk).await.unwrap_err().code,
            ErrorCode::BackupInvalid
        );
    }
    app.state.backup.restore(&backup).await.unwrap();
    assert_eq!(
        app.state.library.snippets().await.unwrap().len(),
        2,
        "nothing changes until the restart"
    );
    app.state.shutdown().await;

    let app = TestApp::start_in(app.dir.clone(), CoreConfig::default()).await;
    let snippets = app.state.library.snippets().await.unwrap();
    assert_eq!(
        snippets
            .iter()
            .map(|item| item.content.command_text.as_str())
            .collect::<Vec<_>>(),
        ["df -h"]
    );
    let names: Vec<_> = fs::read_dir(app.dir.path().join("data"))
        .unwrap()
        .map(|file| file.unwrap().file_name().into_string().unwrap())
        .collect();
    assert!(
        names.iter().any(|name| name.starts_with("before-restore-")),
        "{names:?}"
    );
    assert!(
        !names.iter().any(|name| name.ends_with(".tmp")),
        "{names:?}"
    );
}

#[cfg(unix)]
#[tokio::test]
async fn only_the_user_can_read_the_database() {
    use std::os::unix::fs::PermissionsExt;
    let app = TestApp::start().await;
    let data = app.dir.path().join("data");
    assert_eq!(
        fs::metadata(&data).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        fs::metadata(data.join("nex-remote.db"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[tokio::test]
async fn snippets_with_terminal_escapes_are_refused() {
    let app = TestApp::start().await;
    assert!(
        app.state
            .library
            .save_snippet(None, snippet("ls\x1b[201~\nreboot"))
            .await
            .is_err()
    );
}

#[tokio::test]
async fn monitoring_choices_are_kept_and_go_with_their_server() {
    let app = TestApp::start().await;
    let input = server_input(22, AuthMethod::Agent, None);
    let saved = app.state.catalog.create_server(input, SecretUpdate::Keep);
    let server_id = saved.await.unwrap().server.id;
    let choice = |enabled, interval_seconds| MonitoringPreference {
        server_id,
        enabled,
        interval_seconds,
    };
    let library = &app.state.library;
    library.save_monitoring(choice(true, 5)).await.unwrap();
    library.save_monitoring(choice(false, 2)).await.unwrap();
    assert_eq!(library.monitoring().await.unwrap(), [choice(false, 2)]);
    assert!(library.save_monitoring(choice(true, 1)).await.is_err());
    app.state.catalog.delete_server(server_id).await.unwrap();
    assert!(library.monitoring().await.unwrap().is_empty());
}
