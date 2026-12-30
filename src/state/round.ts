// Several apps released in one round. Rust runs it; this mirrors what it reports.
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import type { ReleaseRun } from "../ipc/bindings/ReleaseRun";
import type { Round } from "../ipc/bindings/Round";
import type { Track } from "../ipc/bindings/Track";
import { asAppError, ipc } from "../ipc/client";
import { imageVersion, shortVersion, targetName } from "../lib/images";
import { releaseServers, trackLabel } from "../lib/release";
import { needsSignIn, signInFor } from "./automation";
import { attempt, errorText } from "./errors";
import { tellRound } from "./notify";
import { isProduction, markOf } from "./rancher";
import { findTrack, isLive } from "./release";
import { newId } from "./sessions";
import { ask, get, say, set, tr, type State } from "./store";

export interface RoundDraft {
  /** In the order they are done. */
  ids: string[];
  /** What the user typed. The rest take the tag that is offered. */
  tags: Record<string, string>;
  stopsOnFailure: boolean;
}

export const NEW_ROUND: RoundDraft = { ids: [], tags: {}, stopsOnFailure: true };

export function openRound(): void {
  set({ screen: "release", isRoundOpen: true, releaseDraft: null, releaseReview: null, palette: false });
}

export async function loadRound(): Promise<void> {
  set({ round: await ipc.getRound() });
}

export function roundUpdated(round: Round): void {
  const before = get().round;
  set({ round });
  if (before?.id !== round.id || before.state === round.state || round.wentBack) return;
  const ids = round.tracks.map(({ trackId }) => trackId);
  if (round.state === "asking") {
    const count = round.ready.length;
    tellRound(
      "ask",
      tr(`${count} app รอคุณยืนยันครั้งเดียว`, count === 1 ? "1 app is waiting for your yes" : `${count} apps are waiting for one yes`),
      tr("build ครบแล้ว พร้อมเปลี่ยนเวอร์ชัน", "Everything is built and ready to change"),
      round.ready,
    );
  } else if (round.state === "done") {
    const out = outOf(get(), round).length;
    tellRound(
      "done",
      tr("รอบออกหลาย app จบแล้ว", "The group release has finished"),
      tr(`ออกแล้ว ${out} จาก ${ids.length} app`, `${out} of ${ids.length} apps are out`),
      ids,
    );
  }
}

/* What the page and other pages show */

/** The run of an app of the round, unless its turn hasn't come. An older run isn't part of it. */
export function runOf(state: State, round: Round, trackId: string): ReleaseRun | undefined {
  const track = round.tracks.find((one) => one.trackId === trackId);
  return track?.hasStarted ? state.releaseRuns[trackId] : undefined;
}

export function isRoundLive(round: Round | null): round is Round {
  return round !== null && round.state !== "done";
}

/** Whether the round tells about this run, instead of the run itself. */
export function isInRound({ round }: State, trackId: string): boolean {
  return isRoundLive(round) && round.tracks.some((one) => one.trackId === trackId && one.hasStarted);
}

/** Whether the one yes of the round covers what this run waits for. */
export function isHeld({ round }: State, trackId: string): boolean {
  if (!isRoundLive(round) || !round.tracks.some((one) => one.trackId === trackId && one.hasStarted)) return false;
  if (round.state === "changing") return round.ready.indexOf(trackId) > round.at;
  return round.state === "preparing" || round.state === "asking";
}

export function outOf(state: State, round: Round): string[] {
  return round.tracks.flatMap(({ trackId }) => {
    const run = runOf(state, round, trackId);
    return run?.state === "done" || run?.state === "watching" ? [trackId] : [];
  });
}

/** The apps that run a new version because of this round. */
export function changedIn(state: State, round: Round): string[] {
  return round.tracks.flatMap(({ trackId }) => {
    const run = runOf(state, round, trackId);
    return run?.changes.length && run.state !== "goingBack" && run.state !== "wentBack" ? [trackId] : [];
  });
}

export function labelOf(state: State, trackId: string): string {
  const found = findTrack(state, trackId);
  return found ? trackLabel(found.app, found.track) : "";
}

export function allTracks({ releaseApps }: State): { app: ReleaseApp; track: Track }[] {
  return releaseApps.flatMap((app) => app.tracks.map((track) => ({ app, track })));
}

export function canRelease(state: State, trackId: string): boolean {
  return !isLive(state.releaseRuns[trackId]?.state);
}

/* Running */

/** Signs in to every server of the round first. Fails when the round can't start. */
export async function startRound(items: { trackId: string; tag: string | null }[], stopsOnFailure: boolean): Promise<void> {
  const state = get();
  const servers = new Set(
    items.flatMap(({ trackId }) => {
      const found = findTrack(state, trackId);
      return found ? releaseServers(found.app, found.track) : [];
    }),
  );
  for (const serverId of servers) {
    const attemptId = newId();
    try {
      await ipc.connectForRelease({ serverId, attemptId, secret: null, secretFor: null, remember: false });
    } catch (reason) {
      if (!needsSignIn(attemptId, asAppError(reason))) throw reason;
      say(tr("เข้าสู่ระบบเครื่อง build ก่อน แล้วจะทำต่อให้", "Sign in to the server first. The round then carries on."));
      signInFor("round", serverId, () => {
        openRound();
        void attempt(() => startRound(items, stopsOnFailure));
      });
      return;
    }
  }
  await ipc.startRound({ items, stopsOnFailure });
}

export function proceedRound(round: Round): void {
  const { releaseRuns } = get();
  const seen = round.ready.map((trackId) => ({ trackId, seen: releaseRuns[trackId]?.planned.map(({ from }) => from) ?? [] }));
  void attempt(() => ipc.proceedRound(round.id, seen));
}

export function haltRound({ id }: Round): void {
  void attempt(() => ipc.haltRound(id));
}

export function carryOnRound({ id }: Round): void {
  void attempt(() => ipc.carryOnRound(id));
}

export function closeRound({ id }: Round): void {
  void attempt(async () => {
    await ipc.closeRound(id);
    set({ round: null, roundDraft: NEW_ROUND });
  });
}

/** Looks for every old image first, then asks once. Apps whose image is gone stay as they are. */
export async function askToTakeBack(round: Round): Promise<void> {
  await attempt(async () => {
    const plans = await ipc.planRoundBack(round.id);
    const state = get();
    const ready = plans.flatMap(({ trackId, plan }) => (plan && !plan.missing ? [{ trackId, plan }] : []));
    const stuck = plans.flatMap(({ trackId, plan, error }) => {
      if (plan?.missing) return [`${labelOf(state, trackId)}: ${tr("image เดิมไม่อยู่ใน registry แล้ว", "the old image is no longer in the registry")}`];
      return error ? [`${labelOf(state, trackId)}: ${errorText(error)}`] : [];
    });
    if (!ready.length && !stuck.length) return say(tr("ทุก app ใช้เวอร์ชันเดิมอยู่แล้ว", "Every app already runs its old version"));
    const count = ready.length;
    const changes = ready.flatMap(({ plan }) => plan.changes);
    const isUnknown = ready.some(({ plan }) => plan.registry === "unknown");
    const lines = changes.map(({ target, from, to }) => `${targetName(target)}: ${shortVersion(imageVersion(from))} → ${shortVersion(imageVersion(to))}`);
    ask({
      dangerous: changes.some(({ target }) => isProduction(markOf(state, target.workload))),
      title: count
        ? tr(`ย้อนกลับ ${count} app ที่เปลี่ยนไปแล้ว`, count === 1 ? "Take 1 app back" : `Take ${count} apps back`)
        : tr("ย้อนกลับไม่ได้", "Cannot go back"),
      detail:
        tr(
          "เปลี่ยนเฉพาะโปรแกรม ถ้าเวอร์ชันใหม่แก้ฐานข้อมูลไปแล้ว ส่วนนั้นจะไม่ย้อนตาม",
          "Only the program changes. If the newer version altered the database, that part does not go back.",
        ) +
        (isUnknown
          ? tr(
              " ถาม registry ไม่ได้ว่า image เดิมยังอยู่ครบไหม ถ้าไม่อยู่ pod ใหม่จะเปิดไม่ขึ้น แต่ pod ที่ทำงานอยู่จะยังทำงานต่อ",
              " The registry could not be asked whether every old image is still there. Where it is not, new pods will not start and the current ones keep running.",
            )
          : "") +
        (stuck.length ? tr(" บาง app ย้อนไม่ได้และจะอยู่เวอร์ชันเดิมต่อ ดูด้านล่าง", " Some apps cannot go back and stay as they are, listed below.") : ""),
      command: [...lines, ...stuck].join("\n"),
      confirm: count ? tr("ย้อนกลับทั้งหมดนี้", "Take all of these back") : null,
      ...(count ? {} : { cancel: tr("ปิด", "Close") }),
      onConfirm: () =>
        void attempt(() =>
          ipc.takeRoundBack(
            round.id,
            ready.map(({ trackId, plan }) => ({ trackId, seen: plan.changes.map(({ from }) => from) })),
          ),
        ),
    });
  });
}
