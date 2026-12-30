// Release setups and their runs. Rust runs the steps; this mirrors what it reports.
import type { BackPlan } from "../ipc/bindings/BackPlan";
import type { BackTo } from "../ipc/bindings/BackTo";
import type { DeployTarget } from "../ipc/bindings/DeployTarget";
import type { Release } from "../ipc/bindings/Release";
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import type { ReleaseAppInput } from "../ipc/bindings/ReleaseAppInput";
import type { ReleaseRun } from "../ipc/bindings/ReleaseRun";
import type { RetryRequest } from "../ipc/bindings/RetryRequest";
import type { RunState } from "../ipc/bindings/RunState";
import type { Track } from "../ipc/bindings/Track";
import { asAppError, ipc } from "../ipc/client";
import { containerOf, imageVersion, keyText, shortVersion, splitImage, targetName } from "../lib/images";
import { draftOf, findProblem, inputOf, lastTargets, newDraft, releaseServers, trackLabel, type TemplateId } from "../lib/release";
import { acceptedInput, oldTrack, sharedKey, sharedServers, sharedTargets, type Review } from "../lib/release-file";
import { needsSignIn, signInFor } from "./automation";
import { attempt } from "./errors";
import { runChanged } from "./notify";
import { clusterName, findWorkload, isProduction, loadClusters, loadPlace, markOf } from "./rancher";
import { isInRound, loadRound } from "./round";
import { newId } from "./sessions";
import { ask, get, say, set, tr, type State } from "./store";

export async function loadReleases(): Promise<void> {
  set({ releaseApps: await ipc.listReleaseApps() });
  await Promise.all([loadReleaseRuns(), loadRound()]);
}

export async function loadReleaseRuns(): Promise<void> {
  const runs = await ipc.releaseRuns();
  set({ releaseRuns: Object.fromEntries(runs.map((run) => [run.trackId, run])) });
}

export async function loadHistory(trackId: string): Promise<void> {
  const history = await ipc.releaseHistory(trackId).catch(() => null);
  if (history) set(({ releaseHistory }) => ({ releaseHistory: { ...releaseHistory, [trackId]: history } }));
}

export function findTrack({ releaseApps }: State, trackId: string | null): { app: ReleaseApp; track: Track } | undefined {
  for (const app of releaseApps) {
    const track = app.tracks.find(({ id }) => id === trackId);
    if (track) return { app, track };
  }
  return undefined;
}

export function openRelease(trackId: string): void {
  set({ screen: "release", releaseTrack: trackId, releaseDraft: null, releaseReview: null, isRoundOpen: false, palette: false });
}

/** Today, for tags that hold the date. */
export function dayText(): string {
  const today = new Date();
  return [today.getFullYear(), today.getMonth() + 1, today.getDate()].map((part) => String(part).padStart(2, "0")).join(".");
}

/* What runs now */

/** What a target runs now. Not an image that is failing to start. */
export function targetImage(state: State, target: DeployTarget): string | null {
  const rollout = state.rollouts[keyText(target.workload)];
  if (rollout?.state === "failed" && rollout.problem !== "replaced" && rollout.container === target.container) return rollout.from;
  return containerOf(findWorkload(state, target.workload), target.container)?.image ?? null;
}

/** The image of the last workload that a release reaches. */
export function runningImage(state: State, track: Track): string | null {
  const target = lastTargets(track).at(-1);
  return target ? targetImage(state, target) : null;
}

export function runningVersion(state: State, track: Track): string | null {
  const image = runningImage(state, track);
  return image && shortVersion(imageVersion(image));
}

export function isLive(state: RunState | undefined): boolean {
  return state !== undefined && !["unwell", "failed", "stopped", "done", "wentBack"].includes(state);
}

/** The run that most needs to be seen from other pages. */
export function runToShow({ releaseRuns }: State): ReleaseRun | undefined {
  const runs = Object.values(releaseRuns);
  const asking = runs.find(({ question }) => question);
  if (asking) return asking;
  const order: RunState[] = ["waiting", "moved", "unwell", "failed", "goingBack", "deploying", "running", "watching"];
  return order.flatMap((state) => runs.filter((run) => run.state === state))[0];
}

export function releaseUpdated(run: ReleaseRun): void {
  const before = get().releaseRuns[run.trackId];
  set(({ releaseRuns }) => ({ releaseRuns: { ...releaseRuns, [run.trackId]: run } }));
  runChanged(before, run, isInRound(get(), run.trackId));
  if (before?.id === run.id && before.state === run.state) return;
  // Every change in Rancher is in the history at once, not only finished releases.
  void loadHistory(run.trackId);
  const found = findTrack(get(), run.trackId);
  if (run.state !== "done" || !found) return;
  const label = trackLabel(found.app, found.track);
  say(tr(`ออก ${label} ${run.tag ?? ""} แล้ว`, `${label} ${run.tag ?? ""} is out`));
}

/* Running */

/** Signs in to the servers of a release, in a tab when one of them asks for something. */
async function withServers(trackId: string, work: () => Promise<unknown>): Promise<boolean> {
  const found = findTrack(get(), trackId);
  if (!found) return false;
  for (const serverId of releaseServers(found.app, found.track)) {
    const attemptId = newId();
    try {
      await ipc.connectForRelease({ serverId, attemptId, secret: null, secretFor: null, remember: false });
    } catch (reason) {
      if (!needsSignIn(attemptId, asAppError(reason))) throw reason;
      say(tr("เข้าสู่ระบบเครื่อง build ก่อน แล้วจะทำต่อให้", "Sign in to the server first. The release then carries on."));
      signInFor(trackId, serverId, () => {
        openRelease(trackId);
        void attempt(() => withServers(trackId, work));
      });
      return false;
    }
  }
  await work();
  return true;
}

/** Fails when the release can't start. */
export async function startRelease(trackId: string, tag: string | null): Promise<void> {
  await withServers(trackId, () => ipc.startRelease(trackId, tag));
}

export async function retryRelease(trackId: string, change: Partial<RetryRequest> = {}): Promise<void> {
  await withServers(trackId, () =>
    ipc.retryRelease({ trackId, tag: null, unchecked: false, useExisting: false, ...change }),
  );
}

/** Resolves once the build machine can be asked for its images, or never when the user has to sign in. */
export async function readLocalImages(trackId: string, password: string | null, receive: (images: Awaited<ReturnType<typeof ipc.listLocalImages>>) => void): Promise<void> {
  await withServers(trackId, async () => receive(await ipc.listLocalImages(trackId, password)));
}

export function proceedRelease(run: ReleaseRun): void {
  void attempt(() => ipc.proceedRelease(run.trackId, run.planned.map(({ from }) => from)));
}

/** Ends the watching of healthy pods, or goes on watching in spite of trouble. */
export function goOnRelease(trackId: string): void {
  void attempt(() => ipc.goOnRelease(trackId));
}

/** `null` turns the question down, which ends the command. */
export async function answerRelease(run: ReleaseRun, answer: string | null, remember = false): Promise<void> {
  await attempt(() => ipc.answerRelease({ trackId: run.trackId, questionId: run.question?.id ?? null, answer, remember }));
}

export function stopRelease(trackId: string): void {
  void attempt(() => ipc.stopRelease(trackId));
}

export async function closeRelease(trackId: string): Promise<void> {
  await attempt(async () => {
    await ipc.closeRelease(trackId);
    set(({ releaseRuns }) => ({
      releaseRuns: Object.fromEntries(Object.entries(releaseRuns).filter(([id]) => id !== trackId)),
    }));
  });
}

/* Going back */

/** Looks for the old image first, then asks. Resolves to whether that image is gone. */
export async function askToGoBack(trackId: string, to: BackTo): Promise<boolean> {
  const found = findTrack(get(), trackId);
  let isGone = false;
  if (!found) return isGone;
  await attempt(async () => {
    const plan = await ipc.planGoingBack(trackId, to);
    if (plan.missing) {
      isGone = true;
      return askInstead(found.track, to, plan.missing);
    }
    if (!plan.changes.length) {
      say(tr("เวอร์ชันนี้ใช้อยู่แล้ว", "This version already runs"));
      return;
    }
    confirmGoingBack(found, to, plan);
  });
  return isGone;
}

function askInstead(track: Track, to: BackTo, missing: string): void {
  const now = runningVersion(get(), track) ?? "";
  const version = imageVersion(missing);
  const chosen = to.kind === "release" ? to.id : null;
  const history = get().releaseHistory[track.id] ?? [];
  const other = history.find((one) => one.outcome === "released" && one.id !== chosen && one.tag !== now && one.tag !== version);
  ask({
    title: tr(`ย้อนกลับไป ${version} ไม่ได้`, `Cannot go back to ${version}`),
    detail: tr(
      `image นี้ไม่อยู่ใน registry แล้ว อาจถูกลบตอนล้างของเก่า โปรแกรมจึงไม่ได้เปลี่ยนอะไร ${now} ยังทำงานตามเดิม`,
      `This image is no longer in the registry. A clean-up may have removed it. Nothing was changed, and ${now} keeps running.`,
    ),
    command: missing,
    confirm: other ? tr(`กลับไป ${other.tag} แทน`, `Go back to ${other.tag} instead`) : null,
    cancel: tr("ปิด", "Close"),
    onConfirm: () => other && void askToGoBack(track.id, { kind: "release", id: other.id }),
  });
}

function confirmGoingBack({ app, track }: { app: ReleaseApp; track: Track }, to: BackTo, { changes, registry }: BackPlan): void {
  const label = trackLabel(app, track);
  const versions = [...new Set(changes.map((change) => shortVersion(imageVersion(change.to))))].join(", ");
  const state = get();
  const unknown = tr(
    " ถาม registry ไม่ได้ว่า image เดิมยังอยู่หรือไม่ ถ้าไม่อยู่ pod ใหม่จะเปิดไม่ขึ้น แต่ pod เดิมจะยังทำงานต่อ",
    " The registry could not be asked whether the old image is still there. If it is not, the new pods will not start, and the current ones keep running.",
  );
  ask({
    dangerous: changes.some(({ target }) => isProduction(markOf(state, target.workload))),
    title: tr(`ย้อน ${label} กลับไป ${versions}`, `Take ${label} back to ${versions}`),
    detail:
      tr(
        "เปลี่ยนเฉพาะโปรแกรม ถ้าเวอร์ชันใหม่แก้ฐานข้อมูลไปแล้ว ส่วนนั้นจะไม่ย้อนตาม",
        "Only the program changes. If the newer version altered the database, that part does not go back.",
      ) + (registry === "unknown" ? unknown : ""),
    command: changes
      .map(({ target, from, to }) => {
        const [old, next] = [splitImage(from), splitImage(to)];
        const isSameName = old.name === next.name;
        return `${targetName(target)}: ${isSameName ? old.version : from} → ${isSameName ? next.version : to}`;
      })
      .join("\n"),
    confirm: tr(`กลับไป ${versions}`, `Go back to ${versions}`),
    onConfirm: () =>
      void attempt(() =>
        ipc.goBack(
          track.id,
          to,
          changes.map(({ from }) => from),
        ),
      ),
  });
}

/** Whether every workload of the last step ran this version, so that it can be put back. */
export function canReturnTo(release: Release, track: Track): boolean {
  const reached = new Set(release.changes.map(({ target }) => keyText(target.workload)));
  const targets = lastTargets(track);
  return targets.length > 0 && targets.every(({ workload }) => reached.has(keyText(workload)));
}

/* Setups */

export function newSetup(template: TemplateId, names: string[]): void {
  const { releaseApps, servers } = get();
  // Teams mostly build everything on one machine.
  const last = releaseApps.at(-1)?.serverId;
  const serverId = servers.some(({ id }) => id === last) ? (last ?? null) : null;
  set({
    dialog: null,
    screen: "release",
    releaseReview: null,
    isRoundOpen: false,
    releaseDraft: newDraft(template, names, serverId, tr("รันชุดทดสอบ", "Run the tests")),
  });
}

export function editSetup(app: ReleaseApp, trackId: string): void {
  set({ releaseDraft: draftOf(app, trackId) });
}

async function keep(id: string | null, input: ReleaseAppInput, at: number): Promise<ReleaseApp> {
  const saved = await ipc.saveReleaseApp(id, input);
  const tracks = new Set(saved.tracks.map((track) => track.id));
  set(({ releaseApps, releaseRuns }) => ({
    releaseApps: releaseApps.some((app) => app.id === saved.id)
      ? releaseApps.map((app) => (app.id === saved.id ? saved : app))
      : [...releaseApps, saved],
    // Rust forgets the finished runs of a setup that changed.
    releaseRuns: Object.fromEntries(Object.entries(releaseRuns).filter(([track, run]) => run.appId !== saved.id && !tracks.has(track))),
    releaseTrack: saved.tracks[at]?.id ?? saved.tracks[0]?.id ?? null,
  }));
  return saved;
}

/** Shows what is missing instead when the setup isn't complete. */
export async function saveDraft(): Promise<void> {
  const draft = get().releaseDraft;
  if (!draft) return;
  const problem = findProblem(draft, tr);
  if (problem) return set({ releaseDraft: { ...draft, ...problem } });
  await attempt(async () => {
    const saved = await keep(draft.id, inputOf(draft), draft.at);
    set({ releaseDraft: null });
    say(tr(`บันทึก ${saved.name} แล้ว`, `Saved ${saved.name}`));
  });
}

export function deleteSetup(app: ReleaseApp): void {
  ask({
    dangerous: true,
    title: tr(`ลบ ${app.name}`, `Delete ${app.name}`),
    detail: tr(
      "ลบขั้นตอนและประวัติการออกเวอร์ชันของชุดนี้ออกจากโปรแกรม ส่วนโปรแกรมที่รันอยู่ใน Rancher และไฟล์ในเครื่อง build ไม่ถูกแตะ",
      "Removes this setup’s steps and release history from the app. What runs in Rancher and the files on the build machine are not touched.",
    ),
    confirm: tr("ลบชุดนี้", "Delete the setup"),
    onConfirm: () =>
      void attempt(async () => {
        await ipc.deleteReleaseApp(app.id);
        set(({ releaseApps }) => ({
          releaseApps: releaseApps.filter(({ id }) => id !== app.id),
          releaseDraft: null,
          releaseTrack: null,
        }));
        say(tr(`ลบ ${app.name} แล้ว`, `Deleted ${app.name}`));
      }),
  });
}

/* Files for the team */

export async function exportSetup(app: ReleaseApp): Promise<void> {
  await attempt(async () => {
    if (!(await ipc.exportReleaseApp(app.id))) return;
    // The file got an id, which the setup now has too.
    set({ releaseApps: await ipc.listReleaseApps() });
    say(tr("บันทึกไฟล์แล้ว ในไฟล์ไม่มี token หรือรหัสผ่าน", "File saved. It holds no tokens or passwords."));
  });
}

export async function importSetup(): Promise<void> {
  await attempt(async () => {
    const file = await ipc.importReleaseApp();
    if (!file) return;
    const old = get().releaseApps.find(({ shareId }) => shareId === file.shareId) ?? null;
    set({
      dialog: null,
      screen: "release",
      releaseDraft: null,
      releaseReview: { file, old, serverId: old?.serverId ?? serverNamed(file.server), servers: {}, targets: {} },
    });
    await loadEverything();
    set(({ releaseReview }) => (releaseReview?.file === file ? { releaseReview: matched(releaseReview) } : {}));
  });
}

function serverNamed(name: string | null): string | null {
  const same = get().servers.filter((server) => server.name === name);
  return same.length === 1 ? same[0]!.id : null;
}

/** Every workload that a setup could deploy to. */
export async function loadEverything(): Promise<void> {
  await Promise.all(get().ranchers.map(({ id }) => loadClusters(id)));
  await Promise.all(readyPlaces(get()).map(loadPlace));
}

export function readyPlaces({ clusters }: State): string[] {
  return Object.entries(clusters).flatMap(([rancherId, all]) => all.flatMap(({ id, isReady }) => (isReady ? `${rancherId}/${id}` : [])));
}

/** Fills in what is certain: names that mean exactly one thing here, and what was chosen for an earlier copy. */
function matched(review: Review): Review {
  const state = get();
  const { file, old } = review;
  const servers = Object.fromEntries(sharedServers(file).flatMap((name) => {
    const id = serverNamed(name);
    return id ? [[name, id]] : [];
  }));
  const before = file.environments.flatMap((track, index) => lastKnown(oldTrack(old, index, track.name)));
  const all = Object.values(state.clusterContents).flatMap(({ workloads }) => workloads);
  const targets = Object.fromEntries(sharedTargets(file).flatMap((target) => {
    const isIt = ({ rancherId, cluster, namespace, kind, name }: Release["changes"][number]["target"]["workload"]) =>
      namespace === target.namespace &&
      name === target.name &&
      kind === target.workloadKind &&
      (cluster === target.cluster || clusterName(state, rancherId, cluster) === target.cluster);
    const kept = before.find(({ workload, container }) => isIt(workload) && container === target.container);
    if (kept) return [[sharedKey(target), kept]];
    const found = all.filter(({ key }) => isIt(key));
    if (found.length !== 1) return [];
    const { key, containers } = found[0]!;
    if (containers.length === 1) return [[sharedKey(target), { workload: key, container: null }]];
    const has = containers.some(({ name }) => name === target.container);
    return [[sharedKey(target), { workload: key, container: has ? target.container : "" }]];
  }));
  return { ...review, servers: { ...servers, ...review.servers }, targets: { ...targets, ...review.targets } };
}

function lastKnown(track: Track | undefined) {
  return track?.steps.flatMap((step) => (step.kind === "deploy" ? step.targets : [])) ?? [];
}

export async function acceptReview(review: Review): Promise<void> {
  await attempt(async () => {
    const saved = await keep(review.old?.id ?? null, acceptedInput(review), 0);
    set({ releaseReview: null });
    say(tr(`ใช้ ${saved.name} ได้แล้ว`, `${saved.name} is ready to use`));
  });
}
