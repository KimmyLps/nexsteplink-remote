mod support;

use nex_remote_lib::{
    application::{config::CoreConfig, use_cases::catalog::SecretUpdate},
    domain::{
        ids::*,
        server::AuthMethod,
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
async fn folders_and_tags_organise_servers() {
    let app = TestApp::start().await;
    let catalog = &app.state.catalog;
    let parent = catalog
        .save_group(None, "Asia".into(), None, 0)
        .await
        .unwrap();
    let child = catalog
        .save_group(None, "Bangkok".into(), Some(parent.id), 0)
        .await
        .unwrap();
    assert!(
        catalog
            .save_group(Some(parent.id), "Asia".into(), Some(child.id), 0)
            .await
            .is_err()
    );
    assert_eq!(
        catalog.delete_group(parent.id).await.unwrap_err().code,
        ErrorCode::Conflict
    );

    let tag = catalog
        .save_tag(None, "Production".into(), Some("#B42318".into()))
        .await
        .unwrap();
    assert_eq!(
        catalog
            .save_tag(None, "production".into(), None)
            .await
            .unwrap_err()
            .code,
        ErrorCode::Conflict
    );
    let mut input = server_input(22, AuthMethod::Agent, None);
    (input.group_id, input.tag_ids) = (Some(child.id), vec![tag.id]);
    let server = catalog
        .create_server(input, SecretUpdate::Keep)
        .await
        .unwrap()
        .server;
    assert_eq!(
        (server.group_id, server.tag_ids),
        (Some(child.id), vec![tag.id])
    );

    catalog.delete_group(child.id).await.unwrap();
    catalog.delete_tag(tag.id).await.unwrap();
    let server = catalog.load().await.unwrap().servers.remove(0);
    assert_eq!((server.group_id, server.tag_ids), (None, vec![]));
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
