use super::{Core, dialogs};
use crate::{
    application::use_cases::{
        connections::OpenRequest,
        releases::{BackPlan, BackTo, LoginAnswer, OutputPiece, RetryRequest, TagIdea},
        rounds::RoundBack,
    },
    domain::{
        ids::*, login::SavedLoginView, release::*, release_file::SharedApp, round::*,
        secret::Secret,
    },
    error::AppResult,
};
use tauri::{AppHandle, Runtime};

#[tauri::command]
pub async fn release_list(core: Core<'_>) -> AppResult<Vec<ReleaseApp>> {
    core.releases.list().await
}

#[tauri::command]
pub async fn release_save(
    core: Core<'_>,
    id: Option<ReleaseAppId>,
    input: ReleaseAppInput,
) -> AppResult<ReleaseApp> {
    core.releases.save(id, input).await
}

/// The user has read the commands of a setup from a backup file.
#[tauri::command]
pub async fn release_accept(core: Core<'_>, id: ReleaseAppId) -> AppResult<ReleaseApp> {
    core.releases.accept(id).await
}

#[tauri::command]
pub async fn release_delete(core: Core<'_>, id: ReleaseAppId) -> AppResult<()> {
    core.releases.delete(id).await
}

#[tauri::command]
pub async fn release_history(core: Core<'_>, track_id: TrackId) -> AppResult<Vec<Release>> {
    core.releases.history(track_id).await
}

#[tauri::command]
pub async fn release_tags(
    core: Core<'_>,
    track_id: TrackId,
    now: Option<String>,
    same: Option<String>,
    day: String,
) -> AppResult<Vec<TagIdea>> {
    core.releases
        .tag_ideas(track_id, now.as_deref(), same.as_deref(), &day)
        .await
}

#[tauri::command]
pub async fn release_images(
    core: Core<'_>,
    track_id: TrackId,
    password: Option<Secret>,
) -> AppResult<Vec<LocalImage>> {
    core.releases.local_images(track_id, password).await
}

/// Never logged: the answer may be a password.
#[tauri::command]
pub fn release_answer(core: Core<'_>, answer: LoginAnswer) -> AppResult<()> {
    core.releases.answer(answer)
}

/// The questions whose answers are in the vault. The answers stay there.
#[tauri::command]
pub async fn release_logins(core: Core<'_>) -> AppResult<Vec<SavedLoginView>> {
    core.releases.kept_answers().await
}

#[tauri::command]
pub async fn release_login_forget(core: Core<'_>, id: SavedLoginId) -> AppResult<()> {
    core.releases.forget_answer(id).await
}

#[tauri::command]
pub async fn release_connect(core: Core<'_>, request: OpenRequest) -> AppResult<()> {
    core.releases.connect(request).await
}

#[tauri::command]
pub async fn release_start(
    core: Core<'_>,
    track_id: TrackId,
    tag: Option<String>,
) -> AppResult<()> {
    core.releases.start(track_id, tag).await
}

#[tauri::command]
pub fn release_proceed(core: Core<'_>, track_id: TrackId, seen: Vec<String>) -> AppResult<()> {
    core.releases.proceed(track_id, seen)
}

/// Ends the watching of healthy pods early, or goes on watching in spite of trouble.
#[tauri::command]
pub fn release_go_on(core: Core<'_>, track_id: TrackId) -> AppResult<()> {
    core.releases.go_on(track_id)
}

#[tauri::command]
pub fn release_stop(core: Core<'_>, track_id: TrackId) {
    core.releases.stop(track_id);
}

#[tauri::command]
pub async fn release_retry(core: Core<'_>, request: RetryRequest) -> AppResult<()> {
    core.releases.retry(request).await
}

#[tauri::command]
pub fn release_close(core: Core<'_>, track_id: TrackId) -> AppResult<()> {
    core.releases.close(track_id)
}

#[tauri::command]
pub fn release_runs(core: Core<'_>) -> Vec<ReleaseRun> {
    core.releases.runs()
}

#[tauri::command]
pub fn release_output(
    core: Core<'_>,
    run_id: RunId,
    step: usize,
    from: u64,
) -> AppResult<OutputPiece> {
    core.releases.output(run_id, step, from)
}

#[tauri::command]
pub async fn release_plan_back(
    core: Core<'_>,
    track_id: TrackId,
    to: BackTo,
) -> AppResult<BackPlan> {
    core.releases.plan_back(track_id, to).await
}

#[tauri::command]
pub async fn release_go_back(
    core: Core<'_>,
    track_id: TrackId,
    to: BackTo,
    seen: Vec<String>,
) -> AppResult<()> {
    core.releases.go_back(track_id, to, seen).await
}

/// Returns false when the user chose no place for the file.
#[tauri::command]
pub async fn release_export<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
    id: ReleaseAppId,
) -> AppResult<bool> {
    let setup = core.releases.get(id).await?;
    let is_plain = |c: char| c.is_alphanumeric() || "-_ ".contains(c);
    let name: String = setup.name.chars().filter(|c| is_plain(*c)).collect();
    let name = format!("{}.nexrelease.json", name.trim());
    let Some(path) = dialogs::save_file(&app, &name).await? else {
        return Ok(false);
    };
    core.releases.export(id, &path).await?;
    Ok(true)
}

/// Saves nothing. The user reviews what the file holds first.
#[tauri::command]
pub async fn release_import<R: Runtime>(
    app: AppHandle<R>,
    core: Core<'_>,
) -> AppResult<Option<SharedApp>> {
    match dialogs::open_file(&app, Some(("Nex Remote", "json"))).await? {
        Some(path) => core.releases.read_shared(&path).await.map(Some),
        None => Ok(None),
    }
}

/* Several apps in one round */

#[tauri::command]
pub fn round_get(core: Core<'_>) -> Option<Round> {
    core.rounds.get()
}

#[tauri::command]
pub async fn round_start(core: Core<'_>, input: RoundInput) -> AppResult<RoundId> {
    core.rounds.start(input).await
}

/// The one yes. `seen` is what each app ran when the user said it.
#[tauri::command]
pub fn round_proceed(core: Core<'_>, id: RoundId, seen: Vec<RoundSeen>) -> AppResult<()> {
    core.rounds.proceed(id, seen)
}

#[tauri::command]
pub fn round_halt(core: Core<'_>, id: RoundId) -> AppResult<()> {
    core.rounds.halt(id)
}

#[tauri::command]
pub fn round_carry_on(core: Core<'_>, id: RoundId) -> AppResult<()> {
    core.rounds.carry_on(id)
}

#[tauri::command]
pub fn round_close(core: Core<'_>, id: RoundId) -> AppResult<()> {
    core.rounds.close(id)
}

#[tauri::command]
pub async fn round_plan_back(core: Core<'_>, id: RoundId) -> AppResult<Vec<RoundBack>> {
    core.rounds.plan_back(id).await
}

#[tauri::command]
pub async fn round_go_back(core: Core<'_>, id: RoundId, seen: Vec<RoundSeen>) -> AppResult<()> {
    core.rounds.go_back(id, seen).await
}
