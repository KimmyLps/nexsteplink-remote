/// Every command the UI may call. A test keeps this in step with the handler and the capability.
const COMMANDS: &[&str] = &include!("src/ipc/commands.in");

fn main() {
    println!("cargo:rerun-if-changed=migrations");
    println!("cargo:rerun-if-changed=src/ipc/commands.in");
    let manifest = tauri_build::AppManifest::new().commands(COMMANDS);
    tauri_build::try_build(tauri_build::Attributes::new().app_manifest(manifest))
        .expect("the Tauri configuration is invalid");
}
