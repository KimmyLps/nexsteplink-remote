// What the user is told about: under the bell, on the desktop and in team chats. Rust keeps the notes and
// decides who hears of them. The words are written here, and never hold logs, passwords or addresses.
import type { ChatInput } from "../ipc/bindings/ChatInput";
import type { ChatView } from "../ipc/bindings/ChatView";
import type { MonitorSnapshot } from "../ipc/bindings/MonitorSnapshot";
import type { Note } from "../ipc/bindings/Note";
import type { NoteInput } from "../ipc/bindings/NoteInput";
import type { NoteTarget } from "../ipc/bindings/NoteTarget";
import type { ReleaseRun } from "../ipc/bindings/ReleaseRun";
import type { ServerView } from "../ipc/bindings/ServerView";
import { ipc } from "../ipc/client";
import { formatSize } from "../lib/format";
import { shortVersion, imageVersion } from "../lib/images";
import { fullness } from "../lib/machine";
import { lastTargets, trackLabel } from "../lib/release";
import { attempt } from "./errors";
import { openMonitor } from "./monitor";
import { isProduction, markOf } from "./rancher";
import { findTrack, openRelease } from "./release";
import { openRound } from "./round";
import { get, say, serverOf, set, tr } from "./store";

export async function loadNotes(): Promise<void> {
  set(await ipc.loadNotes());
}

/** A note that can't be kept must not get in the way of the work it is about. */
function tell(input: NoteInput): void {
  ipc.addNote(input).then(
    (note) => {
      const isSeen = get().bell;
      if (isSeen) void ipc.markNotesSeen().catch(() => {});
      set(({ notes }) => ({ notes: [{ ...note, isSeen }, ...notes].slice(0, 100) }));
    },
    () => {},
  );
}

/* The bell */

export function openBell(): void {
  set(({ notes }) => ({ bell: true, bellNew: new Set(notes.flatMap(({ id, isSeen }) => (isSeen ? [] : id))) }));
  set(({ notes }) => ({ notes: notes.map((note) => ({ ...note, isSeen: true })) }));
  void ipc.markNotesSeen().catch(() => {});
}

export function closeBell(): void {
  if (get().bell) set({ bell: false });
}

export function clearNotes(): void {
  void attempt(async () => {
    await ipc.clearNotes();
    set({ notes: [] });
  });
}

export function noteUnsent(id: string, unsent: Note["unsent"]): void {
  set(({ notes, bell }) => ({ notes: notes.map((note) => (note.id === id ? { ...note, unsent, isSeen: bell } : note)) }));
}

/** From a notification of the operating system. */
export function noteOpened(id: string): void {
  const note = get().notes.find((note) => note.id === id);
  if (note) goTo(note.target);
}

export function goTo(target: NoteTarget): void {
  closeBell();
  const state = get();
  switch (target.kind) {
    case "release":
      if (findTrack(state, target.trackId)) openRelease(target.trackId);
      else set({ screen: "release" });
      return;
    case "round":
      openRound();
      return;
    case "server":
      if (serverOf(state, target.serverId)) openMonitor(target.serverId, "overview");
      else set({ screen: "servers" });
      return;
    case "work":
      set({ screen: "servers", ...(serverOf(state, target.serverId) ? { selectedServer: target.serverId } : {}) });
  }
}

/* Releases */

/** Compares a run with how it was. In a round, only trouble and questions are told one by one. */
export function runChanged(before: ReleaseRun | undefined, run: ReleaseRun, isInRound: boolean): void {
  const state = get();
  const found = findTrack(state, run.trackId);
  if (!found || before?.id !== run.id) return;
  const { app, track } = found;
  const name = trackLabel(app, track);
  const tag = run.tag ?? "";
  const target = lastTargets(track).at(-1);
  const send = (kind: NoteInput["kind"], title: string, detail: string) =>
    tell({
      kind,
      title,
      detail,
      target: { kind: "release", trackId: run.trackId },
      isProduction: target !== undefined && isProduction(markOf(state, target.workload)),
    });
  const push = track.steps.findIndex(({ kind }) => kind === "push");
  if (push >= 0 && !isInRound && !run.isGoingBack && before.steps[push]?.tookMs == null && run.steps[push]?.tookMs != null) {
    send("built", tr(`Build ${name} ${tag} เสร็จแล้ว`, `${name} ${tag} is built`), tr("image อยู่ใน registry แล้ว", "The image is in the registry"));
  }
  if (run.question && run.question.id !== before.question?.id) {
    send("ask", tr(`${name} รอคำตอบจากคุณ`, `${name} is waiting for an answer`), tr("เปิดโปรแกรมเพื่อตอบ", "Open the app to answer"));
  }
  if (run.state === before.state) return;
  switch (run.state) {
    case "waiting":
    case "moved":
      if (isInRound) return;
      send(
        "ask",
        tr(`${name} รอคุณยืนยัน`, `${name} is waiting for your yes`),
        track.steps[run.step]?.kind === "deploy"
          ? tr(`พร้อมเปลี่ยนเป็น ${tag} แล้ว`, `Ready to change to ${tag}`)
          : tr("ถึงขั้นที่ต้องให้คุณกดไปต่อ", "It reached a step that needs you"),
      );
      return;
    case "done":
      if (!isInRound) send("done", tr(`ออก ${name} ${tag} แล้ว`, `${name} ${tag} is out`), watchedText(run));
      return;
    case "wentBack": {
      const version = run.planned[0] ? shortVersion(imageVersion(run.planned[0].to)) : "";
      send("done", tr(`${name} กลับมาใช้ ${version} แล้ว`, `${name} is back on ${version}`), tr("ย้อนกลับเสร็จแล้ว", "Going back has finished"));
      return;
    }
    case "failed":
      send("fail", tr(`${name} ${tag} หยุดอยู่`, `${name} ${tag} stopped`), failureText(run));
      return;
    case "unwell":
      send(
        "sick",
        tr(`pod ของ ${name} ล้มหลังออก ${tag}`, `A ${name} pod keeps falling over on ${tag}`),
        tr("เปิดดู log และเลือกว่าจะย้อนกลับไหม", "See the log and choose whether to go back"),
      );
  }
}

function failureText({ error, changes, isGoingBack }: ReleaseRun): string {
  if (isGoingBack) return tr("ย้อนกลับไม่สำเร็จ", "Going back did not work out");
  if (error?.code === "RELEASE_ROLLOUT_FAILED") return tr("เวอร์ชันใหม่เปิดไม่ขึ้น", "The new version does not start");
  if (changes.length) return tr("เปิดโปรแกรมเพื่อดูสาเหตุ", "Open the app to see why");
  return tr("ขั้นนี้ไม่ผ่าน Rancher ยังไม่ถูกเปลี่ยน", "A step failed. Rancher has not changed.");
}

/** Says that pods are healthy only when they were watched to the end. */
function watchedText({ steps }: ReleaseRun): string {
  const results = steps.flatMap(({ watched }) => watched ?? []);
  const times = results.reduce((sum, result) => sum + (result.kind === "restarted" ? result.times : 0), 0);
  if (times) return tr(`แต่ pod เริ่มใหม่ ${times} ครั้ง`, `But pods restarted ${times === 1 ? "once" : `${times} times`}`);
  if (results.length && results.every(({ kind }) => kind === "healthy")) return tr("ทุก pod ปกติ", "Every pod is healthy");
  return tr("ทำครบทุกขั้นตอนแล้ว", "Every step has finished");
}

export function tellRound(kind: "ask" | "done", title: string, detail: string, trackIds: string[]): void {
  const state = get();
  const isProd = trackIds.some((id) => {
    const track = findTrack(state, id)?.track;
    const target = track && lastTargets(track).at(-1);
    return target !== undefined && isProduction(markOf(state, target.workload));
  });
  tell({ kind, title, detail, target: { kind: "round" }, isProduction: isProd });
}

/* Servers */

/** Disks that the user was told about, until they have some room again. */
const full = new Set<string>();
/** In percent below the limit, so that a disk around it doesn't tell again and again. */
const ROOM = 3;

export function checkDisks(serverId: string, { mounts }: MonitorSnapshot): void {
  const state = get();
  const server = serverOf(state, serverId);
  const limit = state.settings.notify.diskLimit;
  if (!server) return;
  for (const mount of mounts) {
    const key = `${serverId} ${mount.path}`;
    const used = fullness(mount);
    if (used < limit - ROOM) full.delete(key);
    if (used < limit || full.has(key)) continue;
    full.add(key);
    const left = formatSize(mount.available);
    tell({
      kind: "disk",
      title: tr(`ดิสก์ใกล้เต็มบน ${server.name}`, `Disk nearly full on ${server.name}`),
      detail: tr(`${mount.path} ใช้ไป ${used}% เหลือ ${left}`, `${mount.path} is ${used}% full, ${left} left`),
      target: { kind: "server", serverId },
      isProduction: server.environment === "production",
    });
  }
}

const RECONNECT_MS = 60_000;
const dropped = new Set<string>();

/** Tells about a lost server unless it is back, or closed by the user, within a minute. */
export function serverDropped(serverId: string | null): void {
  if (!serverId || dropped.has(serverId)) return;
  dropped.add(serverId);
  setTimeout(() => {
    dropped.delete(serverId);
    const state = get();
    const server = serverOf(state, serverId);
    const panes = Object.values(state.panes).filter((pane) => pane.serverId === serverId);
    if (!server || !panes.length || panes.some(({ status }) => status === "ready")) return;
    tell({
      kind: "drop",
      title: tr(`${server.name} หลุดและต่อใหม่ไม่ได้`, `${server.name} dropped and could not reconnect`),
      detail: tr("ไม่ได้เชื่อมต่อมาเกิน 1 นาทีแล้ว", "It has been disconnected for more than a minute"),
      target: { kind: "server", serverId },
      isProduction: server.environment === "production",
    });
  }, RECONNECT_MS);
}

/** Work that was left on a server has ended. */
export function workEnded(server: ServerView): void {
  tell({
    kind: "done",
    title: tr(`งานบน ${server.name} เสร็จแล้ว`, `The work on ${server.name} has finished`),
    detail: tr("เปิดดูผลได้จากหน้าเซิร์ฟเวอร์", "See the result from the Servers page"),
    target: { kind: "work", serverId: server.id },
    isProduction: server.environment === "production",
  });
}

/* Chats */

export async function saveChat(id: string | null, input: ChatInput): Promise<void> {
  const chat = await ipc.saveChat(id, input);
  set(({ chats }) => ({ chats: id ? chats.map((one) => (one.id === id ? chat : one)) : [...chats, chat] }));
}

export function changeChat(chat: ChatView, change: Partial<ChatView>): void {
  const { id: _id, ...input } = { ...chat, ...change };
  void attempt(() => saveChat(chat.id, { ...input, secret: null }));
}

export function removeChat({ id, name }: ChatView): void {
  void attempt(async () => {
    await ipc.deleteChat(id);
    set(({ chats }) => ({ chats: chats.filter((chat) => chat.id !== id) }));
    say(tr(`เอา ${name} ออกแล้ว`, `Removed ${name}`));
  });
}
