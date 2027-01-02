// Opening, closing and following sessions. Rust owns them; this mirrors what it reports.
import type { AppEvent } from "../ipc/bindings/AppEvent";
import type { ConnectionState } from "../ipc/bindings/ConnectionState";
import type { Keeping } from "../ipc/bindings/Keeping";
import type { PodTarget } from "../ipc/bindings/PodTarget";
import type { SessionCloseReason } from "../ipc/bindings/SessionCloseReason";
import { asAppError, ipc } from "../ipc/client";
import { loadTerminals, openTerminals } from "../terminal/open";
import { loadRunning, questionAsked, signedIn, syncUpdated, tunnelUpdated } from "./automation";
import { loadActivity, refreshCatalog } from "./data";
import { forgetEdit, readEdit, unsavedIn } from "./edits";
import { attempt } from "./errors";
import { noteOpened, noteUnsent, serverDropped } from "./notify";
import { askBeforeClosing, goAway, keepFor, leave, look, lookSoon, stopReturning, told, workIn } from "./kept";
import { monitorSessionClosed } from "./monitor";
import { findReplacement } from "./pods";
import { loadRollouts, rolloutUpdated } from "./rancher";
import { refreshLogs } from "./logs";
import { loadReleaseRuns, releaseUpdated } from "./release";
import { loadRound, roundUpdated } from "./round";
import { browserUpdated, destinationUpdated } from "./destinations";
import { noteVpnEnd, readVpnStatuses, vpnUpdated } from "./vpns";
import { ask, focusedPane, get, patchPane, say, serverOf, set, tr, type Pane, type PaneStatus, type Tab } from "./store";

export const MAX_PANES = 4;
const STAGES: Partial<Record<ConnectionState["status"], number>> = {
  resolving: 0,
  connecting: 1,
  verifyingHost: 2,
  authenticating: 3,
};
/** Sessions that ended before the command that opened them returned. */
const endedEarly = new Map<string, { reason: SessionCloseReason; exitCode: number | null }>();

/** `crypto.randomUUID` is missing where the webview doesn't treat the app as a secure page. */
export function newId(): string {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  bytes[6] = (bytes[6]! & 0x0f) | 0x40;
  bytes[8] = (bytes[8]! & 0x3f) | 0x80;
  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
  return hex.replace(/^(.{8})(.{4})(.{4})(.{4})/, "$1-$2-$3-$4-");
}

export function newPane(serverId: string | null, kind: Pane["kind"], folder: string | null = null, pod: PodTarget | null = null): Pane {
  return {
    id: newId(),
    serverId,
    pod,
    replacedBy: null,
    knowsPodFiles: false,
    kind,
    status: "idle",
    attemptId: null,
    sessionId: null,
    hop: null,
    stage: 0,
    stageStartedAt: 0,
    stageTimes: [],
    error: null,
    credential: null,
    prompt: null,
    folder,
    exitCode: null,
    hasConnected: false,
    onConnect: null,
    kept: null,
    keeping: null,
    away: null,
    returned: null,
    vpnEnd: null,
    work: null,
    isLeft: false,
  };
}

export function statusFor(error: ReturnType<typeof asAppError>, pane: Pane): PaneStatus {
  switch (error.code) {
    case "CANCELLED":
      return "idle";
    case "SSH_HOST_KEY_UNKNOWN":
      return "unknownHost";
    case "SSH_HOST_KEY_CHANGED":
      return "changedHost";
    case "SSH_HOST_KEY_REVOKED":
      return "revokedHost";
    case "SSH_CREDENTIAL_REQUIRED":
      return "credential";
    case "SSH_AUTH_FAILED":
      return serverOf(get(), error.jumpServerId ?? pane.serverId)?.authMethod === "password" ? "credential" : "failed";
    default:
      return "failed";
  }
}

/** What the server's owner wants typed in this pane. Splits and reconnecting are left out unless chosen. */
export function commandsFor({ id, serverId, hasConnected }: Pane): string[] {
  const { onConnect, tabs, panes } = get();
  const chosen = serverId === null ? undefined : onConnect[serverId];
  if (!chosen) return [];
  const siblings = tabs.find((tab) => tab.panes.includes(id))?.panes ?? [];
  const isSplit = siblings.slice(0, siblings.indexOf(id)).some((other) => panes[other]?.serverId === serverId);
  return (hasConnected && !chosen.afterReconnect) || (isSplit && !chosen.inSplits) ? [] : chosen.commands;
}

export async function connect(paneId: string, secret: string | null = null, remember = false): Promise<void> {
  const attemptId = newId();
  // The server that asked for the secret, which may be one on the way.
  const secretFor = secret === null ? null : (get().panes[paneId]?.hop ?? null);
  const isCurrent = () => get().panes[paneId]?.attemptId === attemptId;
  patchPane(paneId, {
    status: "connecting",
    attemptId,
    hop: null,
    stage: 0,
    stageStartedAt: Date.now(),
    stageTimes: [],
    error: null,
    prompt: null,
    exitCode: null,
    onConnect: null,
    replacedBy: null,
    away: null,
    returned: null,
    vpnEnd: null,
    work: null,
    isLeft: false,
  });
  stopReturning(paneId);
  const pane = get().panes[paneId];
  if (!pane) return;
  let sessionId: string;
  let home: string | null = null;
  const keep = pane.kind === "terminal" ? keepFor(pane) : null;
  let keeping: Keeping = "off";
  try {
    const terminals = await loadTerminals();
    if (pane.pod) {
      sessionId = await ipc.openPodTerminal(pane.pod, terminals.size(paneId), terminals.output(paneId));
    } else if (pane.serverId === null) {
      sessionId = await ipc.openLocalTerminal(terminals.size(paneId), get().settings.terminal.commandResults !== "off", terminals.output(paneId));
    } else {
      const request = { serverId: pane.serverId, attemptId, secret, secretFor, remember };
      if (pane.kind !== "terminal") ({ sessionId, home } = await ipc.openFiles(request));
      else ({ sessionId, keeping } = await ipc.openTerminal(request, keep, terminals.size(paneId), terminals.output(paneId, commandsFor(pane))));
    }
  } catch (reason) {
    if (!isCurrent()) return;
    const error = asAppError(reason);
    const credential = error.details?.kind === "credential" ? error.details.credential : "password";
    const status = statusFor(error, pane);
    if (status === "credential") void checkVault();
    patchPane(paneId, { status, error, credential, hop: error.jumpServerId ?? pane.serverId, attemptId: null, prompt: null });
    if (pane.pod) void findReplacement(paneId);
    void loadActivity();
    return;
  }
  const isKept = keeping === "new" || keeping === "brief" || keeping === "back";
  if (!isCurrent()) {
    void ipc.closeTerminal(sessionId);
    return;
  }
  if (pane.kind === "terminal") openTerminals()?.started(paneId, sessionId);
  patchPane(paneId, { status: "ready", hasConnected: true, sessionId, attemptId: null, prompt: null, folder: pane.folder ?? home, keeping, kept: keep && isKept ? keep.id : null });
  if (pane.kept && keeping === "back") told(paneId, "here");
  // Without tmux there is no telling.
  else if (pane.kept && isKept) told(paneId, "gone");
  const ended = endedEarly.get(sessionId);
  if (ended) {
    endedEarly.delete(sessionId);
    onSessionClosed(sessionId, ended.reason, ended.exitCode);
  }
  if (pane.kind === "edit") void readEdit(paneId);
  if (remember) void refreshCatalog();
  if (!pane.serverId) return;
  signedIn(pane.serverId);
  if (keep) void look(pane.serverId);
  void loadActivity();
}

export async function checkVault(): Promise<boolean> {
  const vaultAvailable = await ipc.checkVault().then(
    () => true,
    () => false,
  );
  set({ vaultAvailable });
  return vaultAvailable;
}

export function cancelConnect(paneId: string): void {
  const pane = get().panes[paneId];
  if (pane?.attemptId) void ipc.cancelConnection(pane.attemptId);
  patchPane(paneId, { status: "idle", attemptId: null, hop: null, stage: 0, stageTimes: [], error: null, prompt: null });
}

export async function trustAndConnect(paneId: string): Promise<void> {
  const details = get().panes[paneId]?.error?.details;
  if (details?.kind !== "hostKey" || !details.pendingId) return;
  const { pendingId } = details;
  if (await attempt(() => ipc.trustHostKey(pendingId))) {
    set({ hostKeys: await ipc.listHostKeys().catch(() => get().hostKeys) });
    await connect(paneId);
  }
}

export async function answerPrompt(paneId: string, answers: string[]): Promise<void> {
  const prompt = get().panes[paneId]?.prompt;
  if (!prompt) return;
  patchPane(paneId, { status: "connecting", prompt: null });
  await attempt(() => ipc.answerPrompt(prompt.promptId, answers));
}

export function disconnect(paneId: string): void {
  const pane = get().panes[paneId];
  if (!pane?.sessionId) return;
  const close = () => void ipc.closeTerminal(pane.sessionId!);
  const work = workIn(pane);
  if (work === null) return close();
  if (pane.kept) {
    leave(pane);
    return patchPane(paneId, { isLeft: true, work });
  }
  askBeforeClosing([pane], close);
}

function release(pane: Pane, ending: "stop" | "leave" | null): void {
  forgetEdit(pane.id);
  stopReturning(pane.id);
  if (pane.attemptId) void ipc.cancelConnection(pane.attemptId);
  const isBusy = workIn(pane) !== null;
  if (pane.kept && pane.serverId && ending === "stop" && isBusy) {
    if (pane.sessionId) void ipc.endTerminal(pane.sessionId, { kind: "stop" });
    else void attempt(() => ipc.stopLeft(pane.serverId!, pane.kept!));
  } else if (pane.kept && (isBusy || pane.away)) leave(pane);
  else if (pane.sessionId) {
    void ipc.closeTerminal(pane.sessionId);
    if (pane.kept && pane.serverId) lookSoon(pane.serverId);
  }
  openTerminals()?.dispose(pane.id);
}

/** The panel's files session would otherwise keep the connection open after the last terminal. */
function releasePanel(serverId: string | null): void {
  const { panes, panelSessions } = get();
  if (serverId === null || !panelSessions[serverId]) return;
  const inUse = Object.values(panes).some((pane) => pane.serverId === serverId && pane.status === "ready");
  if (!inUse) void ipc.closeFiles(panelSessions[serverId].sessionId);
}

export async function openPanelSession(serverId: string): Promise<void> {
  if (get().panelSessions[serverId]) return;
  const { sessionId, home } = await ipc.openFiles({ serverId, attemptId: newId(), secret: null, secretFor: null, remember: false });
  set(({ panelSessions }) => ({ panelSessions: { ...panelSessions, [serverId]: { sessionId, home } } }));
  releasePanel(serverId);
}

export function addTab(title: string, panes: Pane[]): void {
  const tab: Tab = { id: newId(), title, panes: panes.map((pane) => pane.id), focus: panes[0]!.id };
  set((state) => ({
    tabs: [...state.tabs, tab],
    panes: { ...state.panes, ...Object.fromEntries(panes.map((pane) => [pane.id, pane])) },
    activeTab: tab.id,
    screen: "tabs",
    palette: false,
    dialog: null,
  }));
}

export function serverName(serverId: string | null): string {
  if (serverId === null) return tr("เครื่องนี้", "This computer");
  return serverOf(get(), serverId)?.name ?? tr("เซิร์ฟเวอร์ที่ลบไปแล้ว", "Deleted server");
}

/** What a terminal or files view is in: a server, this computer or a pod. */
export function paneName(pane: Pane): string {
  return pane.pod?.pod ?? serverName(pane.serverId);
}

const RESTING: PaneStatus[] = ["idle", "closed", "failed", "changedHost", "revokedHost"];

/** Goes to the server's tab, or opens one. `folder` is where a files tab should be. */
export function openServer(serverId: string | null, kind: Pane["kind"] = "terminal", folder: string | null = null): void {
  const { tabs, panes } = get();
  const matches = (id: string) => panes[id]?.serverId === serverId && panes[id]?.kind === kind && !panes[id]?.pod;
  const tab = serverId === null ? undefined : tabs.find((tab) => tab.panes.some(matches));
  if (tab) {
    const paneId = tab.panes.find(matches)!;
    if (folder) patchPane(paneId, { folder });
    showTab(tab.id, paneId);
    if (RESTING.includes(panes[paneId]!.status)) void connect(paneId);
    return;
  }
  const pane = newPane(serverId, kind, folder);
  addTab(serverName(serverId), [pane]);
  void connect(pane.id);
}

/** Opens a terminal on every server, as many to a tab as fit, and shows the first tab. */
export function openTogether(serverIds: string[]): void {
  if (serverIds.length === 1) return openServer(serverIds[0]!);
  const panes = serverIds.map((id) => newPane(id, "terminal"));
  const first = get().tabs.length;
  for (let start = 0; start < panes.length; start += MAX_PANES) {
    const part = panes.slice(start, start + MAX_PANES);
    const name = serverName(part[0]!.serverId);
    addTab(part.length > 1 ? `${name} +${part.length - 1}` : name, part);
  }
  const tab = get().tabs[first];
  if (tab) showTab(tab.id);
  panes.forEach((pane) => void connect(pane.id));
}

/** Opens a session beside the focused one. */
export function openBeside(serverId: string | null, pod: PodTarget | null = null): void {
  const state = get();
  const tab = state.tabs.find((tab) => tab.id === state.activeTab);
  if (!tab || state.panes[tab.focus]?.kind !== "terminal") return openServer(serverId);
  if (tab.panes.length >= MAX_PANES) {
    say(tr(`แบ่งได้สูงสุด ${MAX_PANES} ช่องต่อแท็บ`, `Up to ${MAX_PANES} panes per tab`));
    return;
  }
  const pane = newPane(serverId, "terminal", null, pod);
  const panes = tab.panes.flatMap((id) => (id === tab.focus ? [id, pane.id] : [id]));
  set({
    panes: { ...state.panes, [pane.id]: pane },
    tabs: state.tabs.map((other) => (other.id === tab.id ? { ...tab, panes, focus: pane.id } : other)),
    screen: "tabs",
    palette: false,
  });
  void connect(pane.id);
}

export function showTab(tabId: string, focus?: string): void {
  set((state) => ({
    activeTab: tabId,
    screen: "tabs",
    palette: false,
    dialog: null,
    tabs: state.tabs.map((tab) => (tab.id === tabId && focus ? { ...tab, focus } : tab)),
  }));
}

export function showPane(pane: Pane): void {
  const tab = get().tabs.find((tab) => tab.panes.includes(pane.id));
  if (tab) showTab(tab.id, pane.id);
}

export function focusPane(paneId: string): void {
  const { tabs } = get();
  const tab = tabs.find((tab) => tab.panes.includes(paneId));
  if (tab && tab.focus !== paneId) {
    set({ tabs: tabs.map((other) => (other === tab ? { ...tab, focus: paneId } : other)) });
  }
}

/** Closes a tab, after asking when that loses something. */
export function closeTab(tabId: string, isSure = false, ending: "stop" | "leave" | null = null): void {
  const { tabs, panes, activeTab, screen } = get();
  const index = tabs.findIndex((tab) => tab.id === tabId);
  const unsaved = unsavedIn(tabs[index]?.panes ?? []);
  if (unsaved && !isSure) {
    return ask({
      title: tr(`ปิด ${unsaved} โดยไม่บันทึก`, `Close ${unsaved} without saving`),
      detail: tr("สิ่งที่แก้ไว้ในแท็บนี้จะหายไป ไฟล์บนเซิร์ฟเวอร์ยังเหมือนเดิม", "What you changed in this tab is lost. The file on the server stays as it is."),
      confirm: tr("ปิดโดยไม่บันทึก", "Close without saving"),
      cancel: tr("กลับไปแก้", "Back to editing"),
      dangerous: true,
      onConfirm: () => closeTab(tabId, true),
    });
  }
  const closing = tabs[index]?.panes.flatMap((id) => panes[id] ?? []) ?? [];
  if (!isSure && askBeforeClosing(closing, (ending) => closeTab(tabId, true, ending))) return;
  const left = tabs.filter((tab) => tab.id !== tabId);
  const next = activeTab === tabId ? (left[Math.min(index, left.length - 1)]?.id ?? null) : activeTab;
  const ids = new Set(closing.map((pane) => pane.id));
  set({
    tabs: left,
    panes: Object.fromEntries(Object.entries(panes).filter(([id]) => !ids.has(id))),
    activeTab: next,
    screen: screen === "tabs" && !next ? "servers" : screen,
  });
  closing.forEach((pane) => release(pane, ending));
  closing.forEach((pane) => releasePanel(pane.serverId));
}

export function closePane(paneId: string, isSure = false, ending: "stop" | "leave" | null = null): void {
  const { tabs, panes } = get();
  const tab = tabs.find((tab) => tab.panes.includes(paneId));
  const pane = panes[paneId];
  if (!tab || !pane) return;
  if (tab.panes.length === 1) return closeTab(tab.id, isSure, ending);
  if (!isSure && askBeforeClosing([pane], (ending) => closePane(paneId, true, ending))) return;
  const left = tab.panes.filter((id) => id !== paneId);
  const { [paneId]: _closed, ...others } = panes;
  const focus = tab.focus === paneId ? left[0]! : tab.focus;
  set({ panes: others, tabs: tabs.map((other) => (other === tab ? { ...tab, panes: left, focus } : other)) });
  release(pane, ending);
  releasePanel(pane.serverId);
}

function onSessionClosed(sessionId: string, reason: SessionCloseReason, exitCode: number | null): void {
  monitorSessionClosed(sessionId);
  const state = get();
  const panel = Object.entries(state.panelSessions).find(([, panel]) => panel.sessionId === sessionId);
  if (panel) {
    const { [panel[0]]: _closed, ...panelSessions } = state.panelSessions;
    set({ panelSessions });
    return;
  }
  const pane = Object.values(state.panes).find((pane) => pane.sessionId === sessionId);
  if (!pane) {
    endedEarly.set(sessionId, { reason, exitCode });
    // Usually a tab the user closed, so don't let these pile up.
    if (endedEarly.size > 50) endedEarly.delete(endedEarly.keys().next().value!);
    return;
  }
  if (reason === "connectionLost" && pane.kept) {
    goAway(pane);
    releasePanel(pane.serverId);
    return serverDropped(pane.serverId);
  }
  const work = reason === "connectionLost" ? workIn(pane) : null;
  if (pane.kind === "terminal") openTerminals()?.ended(pane.id);
  const error =
    reason === "connectionLost"
      ? {
          code: "SSH_CONNECTION_LOST" as const,
          message: "The connection was lost.",
          retryable: true,
          details: null,
          jumpServerId: null,
          vpnId: null,
        }
      : null;
  patchPane(pane.id, { status: "closed", sessionId: null, error, exitCode, returned: null, ...(pane.isLeft ? {} : { kept: null, work }) });
  if (pane.pod) void findReplacement(pane.id);
  else if (error) noteVpnEnd(pane);
  releasePanel(pane.serverId);
  if (reason === "connectionLost") serverDropped(pane.serverId);
}

export function handleEvent(event: AppEvent): void {
  switch (event.eventType) {
    case "connection.state_changed": {
      const { attemptId, serverId, state } = event.payload;
      const pane = Object.values(get().panes).find((pane) => pane.attemptId === attemptId);
      const stage = STAGES[state.status];
      if (!pane || stage === undefined) return;
      const isSameHop = pane.hop === serverId;
      const stageTimes =
        stage > 0 && isSameHop ? [...pane.stageTimes, Math.max(0, event.occurredAt - pane.stageStartedAt)] : isSameHop ? pane.stageTimes : [];
      patchPane(pane.id, { hop: serverId, stage, stageTimes, stageStartedAt: event.occurredAt });
      return;
    }
    case "auth.prompt": {
      const { attemptId } = event.payload;
      const pane = Object.values(get().panes).find((pane) => pane.attemptId === attemptId);
      if (pane) patchPane(pane.id, { status: "prompt", prompt: event.payload });
      else questionAsked(attemptId);
      return;
    }
    case "session.closed":
      onSessionClosed(event.payload.sessionId, event.payload.reason, event.payload.exitCode);
      return;
    case "transfer.updated": {
      const job = event.payload;
      set(({ transfers }) => ({ transfers: { ...transfers, [job.id]: job } }));
      return;
    }
    case "tunnel.updated":
      tunnelUpdated(event.payload);
      return;
    case "vpn.updated":
      vpnUpdated(event.payload);
      break;
    case "destination.updated":
      destinationUpdated(event.payload);
      break;
    case "browser.updated":
      browserUpdated(event.payload);
      return;
    case "sync.updated":
      syncUpdated(event.payload);
      return;
    case "rollout.updated":
      rolloutUpdated(event.payload);
      return;
    case "release.updated":
      releaseUpdated(event.payload);
      return;
    case "round.updated":
      roundUpdated(event.payload);
      return;
    case "logs.updated":
      void refreshLogs();
      return;
    case "note.unsent":
      noteUnsent(event.payload.id, event.payload.unsent);
      return;
    case "note.opened":
      noteOpened(event.payload.id);
      return;
    case "events.missed":
      void resync();
      return;
    case "session.created":
  }
}

/** Compares with Rust after events were lost. */
async function resync(): Promise<void> {
  const [sessions, jobs] = await Promise.all([ipc.listSessions(), ipc.listTransfers(), loadRunning(), loadRollouts(), loadReleaseRuns(), loadRound(), readVpnStatuses()]);
  const live = new Set(sessions.map((session) => session.id));
  const { panes, panelSessions } = get();
  const known = [...Object.values(panes), ...Object.values(panelSessions)].flatMap(({ sessionId }) => sessionId ?? []);
  known.filter((id) => !live.has(id)).forEach((id) => onSessionClosed(id, "connectionLost", null));
  set({ transfers: Object.fromEntries(jobs.map((job) => [job.id, job])) });
}

/** The terminal that snippets go to. */
export function snippetTarget(): Pane | undefined {
  const pane = focusedPane(get());
  return pane?.kind === "terminal" ? pane : undefined;
}
