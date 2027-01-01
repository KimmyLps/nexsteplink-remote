//! The command contract, through Tauri's own permission checks.

mod support;

use nex_remote_lib::{events::EventBus, ipc};
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::Arc};
use support::*;
use tauri::{
    WebviewWindow, WebviewWindowBuilder,
    ipc::{CallbackFn, InvokeBody},
    test::{INVOKE_KEY, MockRuntime, get_ipc_response, mock_builder},
    webview::InvokeRequest,
};

const COMMANDS: &[&str] = &include!("../src/ipc/commands.in");

fn window(app: &TestApp) -> (tauri::App<MockRuntime>, WebviewWindow<MockRuntime>) {
    let shell = mock_builder()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(app.state.clone())
        .invoke_handler(ipc::handler())
        .build(tauri::generate_context!())
        .unwrap();
    let window = WebviewWindowBuilder::new(&shell, "main", Default::default())
        .build()
        .unwrap();
    (shell, window)
}

fn call(window: &WebviewWindow<MockRuntime>, command: &str, args: Value) -> Result<Value, Value> {
    let url = if cfg!(any(windows, target_os = "android")) {
        "http://tauri.localhost"
    } else {
        "tauri://localhost"
    };
    let request = InvokeRequest {
        cmd: command.into(),
        callback: CallbackFn(0),
        error: CallbackFn(1),
        url: url.parse().unwrap(),
        body: InvokeBody::Json(args),
        headers: Default::default(),
        invoke_key: INVOKE_KEY.into(),
    };
    get_ipc_response(window, request).map(|body| body.deserialize().unwrap())
}

#[test]
fn the_capability_lists_exactly_our_commands() {
    let capability: Value =
        serde_json::from_str(include_str!("../capabilities/main.json")).unwrap();
    let allowed: BTreeSet<String> = capability["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .filter(|name| !name.contains(':'))
        .map(str::to_owned)
        .collect();
    let expected = COMMANDS
        .iter()
        .map(|name| format!("allow-{}", name.replace('_', "-")))
        .collect();
    assert_eq!(allowed, expected);

    let source = include_str!("../src/ipc/mod.rs");
    let handler = source
        .split_once("generate_handler![")
        .unwrap()
        .1
        .split_once(']')
        .unwrap()
        .0;
    let handled: BTreeSet<&str> = handler
        .split(',')
        .filter_map(|path| path.trim().rsplit_once("::"))
        .map(|p| p.1)
        .collect();
    assert_eq!(handled, COMMANDS.iter().copied().collect());
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_translate_arguments_results_and_errors() {
    let app = TestApp::start().await;
    let (_shell, window) = window(&app);
    let call = |command: &str, args| tokio::task::block_in_place(|| call(&window, command, args));

    let input = json!({
        "groupId": null, "name": "Web", "environment": "staging", "isPinned": false, "hostname": "example.com", "port": 22, "username": "kim",
        "authMethod": "password", "identityPath": null, "connectTimeout": 10, "keepaliveInterval": 30,
        "terminalType": "xterm-256color", "keepsWork": false, "notes": null, "tagIds": []
    });
    let secret = json!({ "action": "set", "secret": "hunter2" });
    let saved = call("server_create", json!({ "input": input, "secret": secret })).unwrap();
    assert_eq!(saved["server"]["hasCredential"], true);
    assert!(!saved.to_string().contains("hunter2"));
    assert_eq!(
        call("catalog_load", json!({})).unwrap()["servers"][0]["name"],
        "Web"
    );

    let error = call("files_list", json!({ "sessionId": uuid(), "path": "/" })).unwrap_err();
    assert_eq!(error["code"], "NOT_FOUND");
    assert!(call("server_delete", json!({ "id": "not-an-id" })).is_err());
    assert!(
        call("plugin:dialog|open", json!({ "options": {} })).is_err(),
        "dialogs belong to Rust"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn events_arrive_on_one_channel_in_the_documented_shape() {
    use tauri::Listener;
    let app = TestApp::start().await;
    let (shell, _window) = window(&app);
    let (sender, mut receiver) = tokio::sync::mpsc::unbounded_channel();
    shell.listen_any(ipc::EVENT, move |event| {
        drop(sender.send(event.payload().to_owned()))
    });
    tokio::spawn(ipc::forward_events(
        shell.handle().clone(),
        app.state.events.subscribe(),
    ));
    tokio::task::yield_now().await;

    let bus: Arc<_> = app.state.events.clone();
    let id = app
        .state
        .sessions
        .open_local_terminal(SIZE, false, Arc::new(Screen::default()))
        .await
        .unwrap();
    bus.publish(nex_remote_lib::events::EventBody::EventsMissed);
    let event: Value = serde_json::from_str(&receiver.recv().await.unwrap()).unwrap();
    assert_eq!(event["eventType"], "session.created");
    assert_eq!(event["payload"]["id"], json!(id));
    assert!(event["eventId"].is_string() && event["occurredAt"].is_i64());
    let missed: Value = serde_json::from_str(&receiver.recv().await.unwrap()).unwrap();
    assert_eq!(missed["eventType"], "events.missed");
}

fn uuid() -> String {
    "00000000-0000-4000-8000-000000000000".into()
}
