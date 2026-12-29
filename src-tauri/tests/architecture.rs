//! Keeps dependencies pointing inward.

use std::{fs, path::Path};

fn check(layer: &str, forbidden: &[&str]) {
    let mut pending = vec![
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join(layer),
    ];
    let mut files = 0;
    while let Some(path) = pending.pop() {
        if path.is_dir() {
            pending.extend(
                fs::read_dir(&path)
                    .unwrap()
                    .map(|entry| entry.unwrap().path()),
            );
            continue;
        }
        files += 1;
        let source = fs::read_to_string(&path).unwrap();
        for (number, line) in source
            .lines()
            .enumerate()
            .filter(|(_, line)| !line.trim_start().starts_with("//"))
        {
            for name in forbidden {
                assert!(
                    !line.contains(name),
                    "{}:{} uses {name}",
                    path.display(),
                    number + 1
                );
            }
        }
    }
    assert!(files > 0, "no source found for {layer}");
}

const LIBRARIES: [&str; 8] = [
    "tauri::",
    "sqlx::",
    "russh::",
    "russh_sftp::",
    "keyring::",
    "portable_pty::",
    "reqwest::",
    "rustls::",
];

#[test]
fn domain_stands_alone() {
    check("domain", &LIBRARIES);
    check(
        "domain",
        &[
            "tokio::",
            "crate::application",
            "crate::infrastructure",
            "crate::ipc",
            "crate::app::",
        ],
    );
}

#[test]
fn application_only_knows_its_ports() {
    check("application", &LIBRARIES);
    check(
        "application",
        &["crate::infrastructure", "crate::ipc", "crate::app::"],
    );
}

#[test]
fn infrastructure_does_not_reach_up() {
    check(
        "infrastructure",
        &["tauri::", "crate::ipc", "crate::app::", "use_cases"],
    );
}
