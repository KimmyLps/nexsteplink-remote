// Files of a server that are open in tabs.
import { asAppError, ipc } from "../ipc/client";
import { baseName } from "../lib/paths";
import { formatSize } from "../lib/format";
import { attempt } from "./errors";
import { addTab, closeTab, connect, newPane, serverName, showTab } from "./sessions";
import { ask, environmentOf, get, say, set, tr, type Edit } from "./store";

const MAX_BYTES = 2 * 1024 * 1024;
/** The session whose panel a file was opened from, which can download it instead. */
const openedFrom = new Map<string, string>();

function patchEdit(paneId: string, change: Partial<Edit>): void {
  set(({ edits }) => (edits[paneId] ? { edits: { ...edits, [paneId]: { ...edits[paneId], ...change } } } : {}));
}

export const isUnsaved = (edit: Edit | undefined): boolean => edit !== undefined && edit.file !== null && edit.text !== edit.base;

/** The name of a file with unsaved changes among these panes. */
export function unsavedIn(paneIds: string[]): string | null {
  const { edits } = get();
  const id = paneIds.find((id) => isUnsaved(edits[id]));
  return id ? baseName(edits[id]!.path) : null;
}

/** Tells Rust, so that closing the window asks first. */
function tellUnsaved(): void {
  const count = Object.values(get().edits).filter(isUnsaved).length;
  if (count !== told) void ipc.countUnsaved((told = count)).catch(() => {});
}
let told = 0;

export function forgetEdit(paneId: string): void {
  if (!get().edits[paneId]) return;
  const { [paneId]: _closed, ...edits } = get().edits;
  set({ edits });
  openedFrom.delete(paneId);
  tellUnsaved();
}

function offerDownload(sessionId: string, path: string, detail: string): void {
  const name = baseName(path);
  ask({
    title: tr(`แก้ ${name} ในโปรแกรมไม่ได้`, `${name} can't be edited here`),
    detail,
    confirm: tr("ดาวน์โหลด", "Download"),
    cancel: tr("ปิด", "Close"),
    onConfirm: () => void attempt(() => ipc.download(sessionId, [path])),
  });
}

function tooBigText(size: number | null): string {
  const [thai, english] = size ? [`ไฟล์นี้ใหญ่ ${formatSize(size)} `, `This file is ${formatSize(size)}. `] : ["ไฟล์นี้ใหญ่เกินไป ", "This file is too large. "];
  return tr(
    `${thai}ในโปรแกรมเปิดแก้ได้ไม่เกิน 2 MB ดาวน์โหลดไปแก้แล้วอัปโหลดกลับได้`,
    `${english}Files up to 2 MB can be edited here. Download it, edit it and upload it again.`,
  );
}

/** Opens a file in a tab of its own. `sessionId` is the files session it was found with. */
export function openEdit(serverId: string, sessionId: string, path: string, size: number | null): void {
  const { tabs, edits, panes } = get();
  const open = tabs.find((tab) => tab.panes.some((id) => edits[id]?.path === path && panes[id]?.serverId === serverId));
  if (open) return showTab(open.id);
  if (size !== null && size > MAX_BYTES) return offerDownload(sessionId, path, tooBigText(size));
  const pane = newPane(serverId, "edit");
  const edit: Edit = {
    path,
    file: null,
    base: "",
    text: "",
    mode: "edit",
    asking: null,
    moved: null,
    isBusy: false,
    error: null,
    asRoot: false,
    nginx: null,
    version: null,
  };
  openedFrom.set(pane.id, sessionId);
  set((state) => ({ edits: { ...state.edits, [pane.id]: edit } }));
  addTab(baseName(path), [pane]);
  void connect(pane.id);
}

/** Reads the file, unless it is open already and the line only dropped. */
export async function readEdit(paneId: string, password: string | null = null): Promise<void> {
  const edit = get().edits[paneId];
  const sessionId = get().panes[paneId]?.sessionId;
  if (!edit || !sessionId || edit.file || edit.isBusy) return;
  patchEdit(paneId, { isBusy: true, error: null });
  try {
    const file = await ipc.openEdit(sessionId, edit.path, edit.asRoot, password);
    patchEdit(paneId, { file, base: file.text, text: file.text, isBusy: false });
  } catch (reason) {
    const error = asAppError(reason);
    const from = openedFrom.get(paneId);
    if (from && (error.code === "EDIT_NOT_TEXT" || error.code === "EDIT_TOO_BIG")) {
      const tab = get().tabs.find((tab) => tab.panes.includes(paneId));
      if (tab) closeTab(tab.id);
      const notText = tr(
        "ไฟล์นี้ไม่ใช่ข้อความแบบ UTF-8 หรือขึ้นบรรทัดใหม่ปนกันหลายแบบ ดาวน์โหลดไปเปิดด้วยโปรแกรมอื่นได้",
        "This isn't a UTF-8 text file, or its lines end in more than one way. Download it and open it in another program.",
      );
      return offerDownload(from, edit.path, error.code === "EDIT_NOT_TEXT" ? notText : tooBigText(null));
    }
    const needsRoot = error.code === "EDIT_NEEDS_ROOT";
    patchEdit(paneId, { isBusy: false, asRoot: edit.asRoot || needsRoot, error: needsRoot ? null : error });
  }
}

export function setText(paneId: string, text: string): void {
  const edit = get().edits[paneId];
  if (!edit || edit.text === text) return;
  // The line that nginx named may be another one by now.
  const nginx = edit.nginx?.state === "wrong" ? null : edit.nginx;
  patchEdit(paneId, { text, nginx });
  tellUnsaved();
}

export function setMode(paneId: string, mode: Edit["mode"]): void {
  patchEdit(paneId, { mode, asking: null, version: null, error: null });
}

export function dropChanges(paneId: string): void {
  const edit = get().edits[paneId];
  if (!edit) return;
  const { text, base } = edit;
  patchEdit(paneId, { text: base, asking: null, moved: null, error: null });
  tellUnsaved();
  say(tr("ทิ้งที่แก้ไว้แล้ว", "Changes dropped"), () => setText(paneId, text));
}

/** Production and files of root are shown once more before they are written. */
export function askSave(paneId: string): void {
  const state = get();
  const [edit, pane] = [state.edits[paneId], state.panes[paneId]];
  if (!edit?.file || !isUnsaved(edit) || edit.isBusy || edit.moved || pane?.status !== "ready") return;
  const isAsked = environmentOf(state, pane.serverId) === "production" || edit.file.needsRoot;
  if (isAsked) patchEdit(paneId, { mode: "changes", asking: "save", version: null, error: null });
  else void saveEdit(paneId, null);
}

export function stopAsking(paneId: string): void {
  patchEdit(paneId, { asking: null, mode: "edit", error: null });
}

export async function saveEdit(paneId: string, password: string | null): Promise<void> {
  const edit = get().edits[paneId];
  const sessionId = get().panes[paneId]?.sessionId;
  if (!edit?.file || !sessionId || edit.isBusy) return;
  const { file, text, path, moved } = edit;
  const { hasWindowsLines, seen } = moved ?? file;
  patchEdit(paneId, { isBusy: true, error: null });
  try {
    const outcome = await ipc.saveEdit(sessionId, path, { text, hasWindowsLines, seen, asRoot: file.needsRoot, password });
    if (outcome.kind === "moved") {
      patchEdit(paneId, { isBusy: false, moved: outcome, asking: null, mode: "changes" });
      return;
    }
    const isNginx = file.hasNginx && /nginx/.test(`${path} ${file.realPath}`);
    patchEdit(paneId, {
      isBusy: false,
      file: { ...file, text, seen: outcome.seen, versions: outcome.versions, hasWindowsLines },
      base: text,
      mode: "edit",
      asking: null,
      moved: null,
      nginx: isNginx ? { state: "saved", check: null, error: null } : null,
    });
    tellUnsaved();
    const name = baseName(path);
    say(tr(`บันทึก ${name} แล้ว ของเดิมเก็บไว้ในเวอร์ชันเดิม`, `Saved ${name}. The old one is kept under Earlier versions.`));
  } catch (reason) {
    patchEdit(paneId, { isBusy: false, error: asAppError(reason), mode: "changes", asking: "save" });
  }
}

/** Opens what somebody else wrote, in place of the user's changes. */
export function takeTheirs(paneId: string): void {
  const edit = get().edits[paneId];
  if (!edit?.file || !edit.moved) return;
  const { text, seen, hasWindowsLines } = edit.moved;
  const mine = edit.text;
  patchEdit(paneId, { file: { ...edit.file, text, seen, hasWindowsLines }, base: text, text, moved: null, mode: "edit" });
  tellUnsaved();
  say(tr("เปิดของที่อยู่บนเซิร์ฟเวอร์ให้แล้ว", "Showing what is on the server"), () => setText(paneId, mine));
}

export async function showVersion(paneId: string, at: number): Promise<void> {
  const edit = get().edits[paneId];
  const sessionId = get().panes[paneId]?.sessionId;
  if (!edit || !sessionId) return;
  if (edit.version?.at === at) return patchEdit(paneId, { version: null });
  patchEdit(paneId, { version: { at, text: null }, error: null });
  const isShown = () => get().edits[paneId]?.version?.at === at;
  try {
    const text = await ipc.readVersion(sessionId, edit.path, at);
    if (isShown()) patchEdit(paneId, { version: { at, text } });
  } catch (reason) {
    if (isShown()) patchEdit(paneId, { version: null, error: asAppError(reason) });
  }
}

export function takeVersion(paneId: string, text: string): void {
  setText(paneId, text);
  setMode(paneId, "edit");
  say(tr("นำเวอร์ชันนี้มาใส่ให้แล้ว กดบันทึกเพื่อใช้จริง", "This version is in the editor. Press Save to put it in place."));
}

export async function checkNginx(paneId: string, password: string | null = null): Promise<void> {
  const sessionId = get().panes[paneId]?.sessionId;
  if (!sessionId) return;
  patchEdit(paneId, { nginx: { state: "checking", check: null, error: null } });
  try {
    const check = await ipc.checkNginx(sessionId, password);
    patchEdit(paneId, { nginx: { state: check.isFine ? "fine" : "wrong", check, error: null } });
  } catch (reason) {
    patchEdit(paneId, { nginx: { state: "saved", check: null, error: asAppError(reason) } });
  }
}

export function askReload(paneId: string, password: string | null = null): void {
  const state = get();
  const pane = state.panes[paneId];
  if (!pane) return;
  const name = serverName(pane.serverId);
  const go = async () => {
    if (!pane.sessionId) return;
    patchEdit(paneId, { nginx: { state: "reloading", check: null, error: null } });
    try {
      await ipc.reloadNginx(pane.sessionId, password);
      patchEdit(paneId, { nginx: null });
      say(tr(`reload nginx บน ${name} แล้ว`, `nginx reloaded on ${name}`));
    } catch (reason) {
      patchEdit(paneId, { nginx: { state: "fine", check: null, error: asAppError(reason) } });
    }
  };
  // Typing the password was the answer.
  if (environmentOf(state, pane.serverId) !== "production" || password !== null) return void go();
  ask({
    title: tr(`reload nginx บน ${name}`, `Reload nginx on ${name}`),
    detail: tr(
      "เครื่องนี้เป็น Production คำขอที่ค้างอยู่จะทำงานต่อจนจบ คำขอใหม่จะใช้ค่าที่เพิ่งบันทึก",
      "This is a Production server. Requests in progress finish as they are. New ones use what you just saved.",
    ),
    command: "sudo systemctl reload nginx",
    confirm: "Reload",
    onConfirm: () => void go(),
  });
}

export function dismissNginx(paneId: string): void {
  patchEdit(paneId, { nginx: null });
}
