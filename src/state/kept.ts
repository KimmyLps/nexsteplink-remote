// Work that goes on at a server while nobody is connected: coming back after a drop, leaving it on purpose,
// and finding it again. Rust does it through a tmux of the app's own on the server.
import type { KeepRequest } from "../ipc/bindings/KeepRequest";
import type { LeftWork } from "../ipc/bindings/LeftWork";
import type { ServerView } from "../ipc/bindings/ServerView";
import { asAppError, ipc } from "../ipc/client";
import { openTerminals } from "../terminal/open";
import { attempt } from "./errors";
import { workEnded } from "./notify";
import { addTab, connect, newId, newPane, serverName, showTab, statusFor } from "./sessions";
import { ask, get, patchPane, say, serverOf, set, tr, type LeftItem, type Pane, type State } from "./store";

const FIRST_TRY_MS = 500;
const LONGEST_WAIT_MS = 60_000;
const RETURNED_MS = 9000;
/** How often running work is looked at. */
const LOOK_MS = 30_000;
/** What tmux needs to notice that a terminal was let go. */
const SETTLE_MS = 1200;

export const holds = (state: State, serverId: string | null): boolean => serverOf(state, serverId)?.keepsWork ?? false;

/** What a terminal asks for when it connects. One that is kept already is always gone back to. */
export function keepFor({ serverId, kept }: Pane): KeepRequest | null {
  const state = get();
  if (!kept && !holds(state, serverId)) return null;
  return { id: kept ?? newId(), history: state.settings.terminal.scrollback };
}

/* The switch */

function saved(server: ServerView): void {
  set(({ servers }) => ({ servers: servers.map((other) => (other.id === server.id ? server : other)) }));
}

async function turn(serverId: string, keepsWork: boolean): Promise<void> {
  const server = serverOf(get(), serverId);
  if (!server) return;
  const { id, hasCredential: _, ...input } = server;
  saved((await ipc.updateServer(id, { ...input, keepsWork }, { action: "keep" })).server);
}

/** Asks the server first. One that can't be asked now is found out about when it connects. */
export async function flipKeep(serverId: string): Promise<void> {
  const name = serverName(serverId);
  await attempt(async () => {
    if (holds(get(), serverId)) {
      await turn(serverId, false);
      return say(tr(`งานบน ${name} จะหยุดเมื่อสายหลุด`, `Work on ${name} stops when the connection drops`));
    }
    const check = await ipc.checkKeep(serverId).catch(() => null);
    if (check) set(({ keepChecks }) => ({ keepChecks: { ...keepChecks, [serverId]: check } }));
    if (check && !check.canKeep) return set({ dialog: { kind: "needsTmux", serverId, check } });
    await turn(serverId, true);
    say(
      check
        ? tr(`งานบน ${name} จะทำต่อแม้สายหลุด มีผลกับเทอร์มินัลที่เปิดใหม่`, `Work on ${name} now carries on through a drop. Applies to terminals opened from now on.`)
        : tr(`เปิดไว้แล้ว จะตรวจว่า ${name} มี tmux ไหมตอนเชื่อมต่อ`, `Turned on. ${name} is checked for tmux when you connect.`),
    );
  });
}

/** From the dialog, after the user installed tmux. Returns whether it is there. */
export async function checkAgain(serverId: string): Promise<boolean> {
  const check = await ipc.checkKeep(serverId);
  set(({ keepChecks }) => ({ keepChecks: { ...keepChecks, [serverId]: check } }));
  if (!check.canKeep) return false;
  await turn(serverId, true);
  const name = serverName(serverId);
  set({ dialog: null });
  say(tr(`พบ tmux แล้ว งานบน ${name} จะทำต่อแม้สายหลุด`, `tmux found. Work on ${name} now carries on through a drop.`));
  return true;
}

/* Coming back after a drop */

const timers = new Map<string, ReturnType<typeof setTimeout>>();

export function stopReturning(paneId: string): void {
  clearTimeout(timers.get(paneId));
  timers.delete(paneId);
}

/** The connection of a kept terminal dropped. */
export function goAway(pane: Pane): void {
  const work = workIn(pane);
  openTerminals()?.away(pane.id);
  patchPane(pane.id, { status: "closed", sessionId: null, error: null, work, returned: null, away: { at: Date.now(), tries: 0, nextAt: null } });
  wait(pane.id, FIRST_TRY_MS);
}

function wait(paneId: string, time: number): void {
  stopReturning(paneId);
  timers.set(paneId, setTimeout(() => void comeBack(paneId), time));
  const away = get().panes[paneId]?.away;
  if (away) patchPane(paneId, { away: { ...away, nextAt: Date.now() + time } });
}

export async function comeBack(paneId: string): Promise<void> {
  stopReturning(paneId);
  const pane = get().panes[paneId];
  const terminals = openTerminals();
  if (!pane?.away || !pane.kept || !pane.serverId || pane.attemptId || !terminals) return;
  const attemptId = newId();
  const tries = pane.away.tries + 1;
  patchPane(paneId, { attemptId, away: { ...pane.away, tries, nextAt: null } });
  const isCurrent = () => get().panes[paneId]?.attemptId === attemptId;
  const keep = keepFor(pane)!;
  try {
    const request = { serverId: pane.serverId, attemptId, secret: null, secretFor: null, remember: false };
    const seconds = Math.max(1, Math.round((Date.now() - pane.away.at) / 1000));
    terminals.markReturn(paneId, tr(`สายหลุด ${seconds} วินาที ระหว่างนั้นงานทำต่อ`, `Offline for ${seconds} s. The work carried on.`));
    const { sessionId, keeping } = await ipc.openTerminalAgain(request, keep, terminals.size(paneId), terminals.outputAgain(paneId));
    if (!isCurrent()) return void ipc.endTerminal(sessionId, { kind: "leave", label: pane.work ?? "" });
    terminals.started(paneId, sessionId);
    const isBack = keeping === "back";
    const isKept = isBack || keeping === "new" || keeping === "brief";
    patchPane(paneId, { status: "ready", sessionId, attemptId: null, away: null, work: isBack ? pane.work : null, keeping, kept: isKept ? keep.id : null });
    told(paneId, isBack ? "same" : "gone");
  } catch (reason) {
    if (!isCurrent()) return;
    const error = asAppError(reason);
    const status = statusFor(error, pane);
    if (status === "failed" && error.retryable) {
      patchPane(paneId, { attemptId: null });
      return wait(paneId, Math.min(LONGEST_WAIT_MS, 1000 * 2 ** Math.min(tries, 6)));
    }
    // Something only the user can answer.
    const credential = error.details?.kind === "credential" ? error.details.credential : "password";
    patchPane(paneId, { status, error, credential, hop: error.jumpServerId ?? pane.serverId, attemptId: null, away: null });
  }
}

/** Says how the user came back, for a while. That the work is gone stays until it is closed. */
export function told(paneId: string, returned: Pane["returned"]): void {
  patchPane(paneId, { returned });
  if (returned === null || returned === "gone") return;
  setTimeout(() => {
    if (get().panes[paneId]?.returned === returned) patchPane(paneId, { returned: null });
  }, RETURNED_MS);
}

/** Tries at once when the computer is on a network again. */
export function watchNetwork(): void {
  window.addEventListener("online", () => {
    for (const { id, away } of Object.values(get().panes)) if (away) void comeBack(id);
  });
}

/* Leaving work and finding it again */

/** Lets go of a terminal whose work goes on. */
export function leave(pane: Pane): void {
  const { serverId, kept: id, sessionId, folder } = pane;
  if (!serverId || !id) return;
  const command = workIn(pane);
  stopReturning(pane.id);
  if (sessionId) void ipc.endTerminal(sessionId, { kind: "leave", label: command ?? "" });
  void ipc.markLeft(serverId).catch(() => {});
  const item: LeftItem = { serverId, id, command, folder: folder ?? "", isRunning: true, startedAt: null };
  set(({ left }) => ({ left: [item, ...left.filter((other) => other.id !== id)] }));
  lookSoon(serverId);
}

/** After a terminal is closed without a question: something may run in it that only the server knows of. */
export function lookSoon(serverId: string): void {
  setTimeout(() => void look(serverId), SETTLE_MS);
}

const looking = new Set<string>();

/** Asks a server what is there. One that can't be reached keeps what was known. */
export async function look(serverId: string): Promise<void> {
  if (looking.has(serverId)) return;
  looking.add(serverId);
  const before = new Map(get().left.filter((item) => item.serverId === serverId).map((item) => [item.id, item]));
  const all = await ipc.listLeft(serverId).catch(() => null);
  looking.delete(serverId);
  const server = serverOf(get(), serverId);
  if (!all || !server) return;
  for (const { id, command, isRunning } of all) {
    const pane = Object.values(get().panes).find(({ kept, status }) => kept === id && status === "ready");
    if (pane) patchPane(pane.id, { work: isRunning ? (command ?? "") : null });
  }
  const ours = new Set(Object.values(get().panes).flatMap(({ kept, isLeft }) => (kept && !isLeft ? kept : [])));
  const isOurs = ({ id, isAttached }: LeftWork) => before.has(id) || !isAttached;
  const now = all
    .filter((work) => !ours.has(work.id) && isOurs(work))
    .map(({ id, command, folder, isRunning, seconds }): LeftItem => {
      const startedAt = seconds === null ? null : Date.now() - seconds * 1000;
      return { serverId, id, command: command ?? before.get(id)?.command ?? null, folder, isRunning, startedAt };
    });
  // What was left during the question isn't in its answer.
  const added = get().left.filter((item) => item.serverId === serverId && !before.has(item.id));
  set(({ left }) => ({ left: [...left.filter((item) => item.serverId !== serverId), ...added, ...now] }));
  for (const item of now) if (!item.isRunning && before.get(item.id)?.isRunning) workEnded(server);
}

/** Servers with work from before the app started. */
export async function loadLeft(): Promise<void> {
  watchNetwork();
  setInterval(() => {
    const running = new Set(get().left.flatMap(({ serverId, isRunning }) => (isRunning ? serverId : [])));
    running.forEach((serverId) => void look(serverId));
  }, LOOK_MS);
  const servers = await ipc.leftServers().catch(() => []);
  servers.forEach((serverId) => void look(serverId));
}

/** Opens left work again: in the pane that had it, or in a new tab. */
export function openLeft(item: LeftItem): void {
  const { tabs, panes } = get();
  const pane = Object.values(panes).find(({ kept, isLeft }) => isLeft && kept === item.id);
  const tab = pane && tabs.find((tab) => tab.panes.includes(pane.id));
  set(({ left }) => ({ left: left.filter(({ id }) => id !== item.id) }));
  if (pane && tab) {
    patchPane(pane.id, { isLeft: false });
    showTab(tab.id, pane.id);
    return void connect(pane.id);
  }
  const opened = { ...newPane(item.serverId, "terminal"), kept: item.id };
  addTab(serverName(item.serverId), [opened]);
  void connect(opened.id);
}

export function stopLeft(item: LeftItem): void {
  const name = serverName(item.serverId);
  const command = item.command ?? tr("งานนี้", "this work");
  const stop = () =>
    void attempt(async () => {
      await ipc.stopLeft(item.serverId, item.id);
      set(({ left }) => ({ left: left.filter(({ id }) => id !== item.id) }));
      for (const { id, kept, isLeft } of Object.values(get().panes)) if (isLeft && kept === item.id) patchPane(id, { isLeft: false, kept: null, work: null });
      void look(item.serverId);
    });
  if (!item.isRunning) return stop();
  ask({
    title: tr(`หยุด ${command} บน ${name}`, `Stop ${command} on ${name}`),
    detail: tr("งานจะหยุดกลางคัน สิ่งที่ทำไปแล้วจะไม่ย้อนกลับ", "It stops part way through. What it has already done stays done."),
    confirm: tr("หยุดงาน", "Stop it"),
    cancel: tr("ให้ทำต่อ", "Let it run"),
    dangerous: true,
    onConfirm: stop,
  });
}

/* Closing with work still running */

/** What runs in a server's terminal. Empty text when its command isn't known. */
export function workIn(pane: Pane): string | null {
  if (pane.kind !== "terminal" || !pane.serverId) return null;
  if (pane.away) return pane.work;
  const terminals = openTerminals();
  if (pane.status !== "ready" || !terminals) return null;
  // After coming back, only the server knows what was started before.
  return terminals.running(pane.id) ?? (terminals.isWaiting(pane.id) ? null : pane.work);
}

/** Asks what becomes of running work, and then closes. `end` stops kept work, `leave` lets it go on. */
export function askBeforeClosing(panes: Pane[], close: (ending: "stop" | "leave") => void): boolean {
  const busy = panes.flatMap((pane) => {
    const work = workIn(pane);
    return work === null ? [] : [{ pane, work }];
  });
  const first = busy[0];
  if (!first) return false;
  const name = serverName(first.pane.serverId);
  const command = busy.map(({ pane, work }) => `${serverName(pane.serverId)}: ${work || tr("คำสั่งที่รันอยู่", "a running command")}`).join("\n");
  if (busy.every(({ pane }) => pane.kept)) {
    ask({
      title: tr("ยังมีงานทำอยู่ในแท็บนี้", "Work is still running in this tab"),
      detail: tr(
        `ปิดแท็บได้โดยงานทำต่อบน ${name} แล้วกลับเข้ามาดูได้จากหน้าเซิร์ฟเวอร์`,
        `You can close the tab and let it carry on at ${name}, then come back to it from the Servers page.`,
      ),
      command,
      confirm: tr("ให้ทำต่อแล้วปิด", "Let it run and close"),
      onConfirm: () => close("leave"),
      other: { label: tr("หยุดงานแล้วปิด", "Stop it and close"), run: () => close("stop") },
    });
    return true;
  }
  ask({
    title: tr("ปิดแล้วงานจะหยุด", "Closing stops the work"),
    detail: tr(`${name} ยังไม่ได้เปิดให้งานทำต่อเมื่อปิดหรือสายหลุด`, `${name} is not set to keep work running after closing or a drop.`),
    command,
    confirm: tr("หยุดงานแล้วปิด", "Stop it and close"),
    cancel: tr("เก็บแท็บไว้", "Keep the tab"),
    dangerous: true,
    // Kept work beside it is left alone.
    onConfirm: () => close("leave"),
  });
  return true;
}
