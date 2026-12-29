// Commands on connecting, saved tunnels and folder pairs. Rust owns them; this mirrors what it reports.
import type { AppError } from "../ipc/bindings/AppError";
import type { ErrorCode } from "../ipc/bindings/ErrorCode";
import type { OnConnect } from "../ipc/bindings/OnConnect";
import type { SyncChoice } from "../ipc/bindings/SyncChoice";
import type { SyncPair } from "../ipc/bindings/SyncPair";
import type { SyncPairInput } from "../ipc/bindings/SyncPairInput";
import type { SyncRun } from "../ipc/bindings/SyncRun";
import type { Tunnel } from "../ipc/bindings/Tunnel";
import type { TunnelInput } from "../ipc/bindings/TunnelInput";
import type { TunnelStatus } from "../ipc/bindings/TunnelStatus";
import { asAppError, ipc } from "../ipc/client";
import { attempt } from "./errors";
import { newId, openServer } from "./sessions";
import { get, say, set, tr, type State, type SyncWork } from "./store";

const byServer = (all: OnConnect[]) => Object.fromEntries(all.map((one) => [one.serverId, one]));

/** Also after servers were deleted or imported, which takes theirs away or brings some. */
export async function loadAutomation(): Promise<void> {
  const [onConnect, tunnels, syncPairs] = await Promise.all([ipc.listOnConnect(), ipc.listTunnels(), ipc.listSyncPairs()]);
  set({ onConnect: byServer(onConnect), tunnels, syncPairs });
  await loadRunning();
}

/** What is running now, for when events were missed or came before anyone listened. */
export async function loadRunning(): Promise<void> {
  const [statuses, runs] = await Promise.all([ipc.tunnelStatuses(), ipc.syncRuns()]);
  set({
    tunnelStatuses: Object.fromEntries(statuses.map((status) => [status.tunnelId, status])),
    syncRuns: Object.fromEntries(runs.map((run) => [run.pairId, run])),
  });
}

export async function saveOnConnect(value: OnConnect): Promise<void> {
  const saved = await ipc.saveOnConnect(value);
  set(({ onConnect }) => ({ onConnect: { ...onConnect, [saved.serverId]: saved } }));
}

/* Signing in, which a tunnel or a comparison can't do by itself */

/** What the person sorts out in a tab: a missing or wrong password, or the server's identity. */
const NEEDS_SIGN_IN: ReadonlySet<ErrorCode> = new Set<ErrorCode>([
  "SSH_CREDENTIAL_REQUIRED",
  "SSH_AUTH_FAILED",
  "SSH_HOST_KEY_UNKNOWN",
  "SSH_HOST_KEY_CHANGED",
  "SSH_HOST_KEY_REVOKED",
]);
/** Attempts that ended because the server asked for something. */
const asked = new Set<string>();
/** What to do once a server is signed in to, by tunnel or pair. */
const waiting = new Map<string, { serverId: string; run: () => void }>();

/** The server asked a tunnel or a comparison a question, such as for a one-time code. */
export function questionAsked(attemptId: string): void {
  asked.add(attemptId);
  void ipc.cancelConnection(attemptId);
}

export function needsSignIn(attemptId: string, { code }: AppError): boolean {
  return asked.delete(attemptId) || NEEDS_SIGN_IN.has(code);
}

/** Signs in in a tab, then carries on over that login. */
export function signInFor(key: string, serverId: string, run: () => void): void {
  if (Object.values(get().panes).some((pane) => pane.serverId === serverId && pane.status === "ready")) return run();
  waiting.set(key, { serverId, run });
  openServer(serverId);
}

export function signedIn(serverId: string): void {
  for (const [key, wait] of waiting) {
    if (wait.serverId !== serverId) continue;
    waiting.delete(key);
    wait.run();
  }
}

/* Tunnels */

export type TunnelLook = TunnelStatus["state"] | "signIn";

export function tunnelLook({ tunnelStatuses, tunnelSignIns }: State, id: string): { look: TunnelLook; status: TunnelStatus | undefined } {
  const status = tunnelStatuses[id];
  const state = status?.state ?? "off";
  const isLocked = state === "failed" && status?.error && NEEDS_SIGN_IN.has(status.error.code);
  return { look: isLocked || (state === "off" && tunnelSignIns.has(id)) ? "signIn" : state, status };
}

export function isTunnelOn(look: TunnelLook): boolean {
  return look === "on" || look === "starting" || look === "retrying";
}

export function tunnelsOn({ tunnelStatuses }: State): number {
  return Object.values(tunnelStatuses).filter(({ state }) => state === "on").length;
}

function setSignIn(id: string, needed: boolean): void {
  set(({ tunnelSignIns }) => {
    const next = new Set(tunnelSignIns);
    if (needed) next.add(id);
    else next.delete(id);
    return { tunnelSignIns: next };
  });
}

export function tunnelUpdated(status: TunnelStatus): void {
  set(({ tunnelStatuses }) => ({ tunnelStatuses: { ...tunnelStatuses, [status.tunnelId]: status } }));
}

export async function startTunnel(id: string): Promise<void> {
  waiting.delete(id);
  setSignIn(id, false);
  const attemptId = newId();
  try {
    await ipc.startTunnel({ tunnelId: id, attemptId, secret: null, remember: false });
  } catch (reason) {
    const error = asAppError(reason);
    if (needsSignIn(attemptId, error)) setSignIn(id, true);
    else if (error.code !== "CANCELLED") tunnelUpdated({ tunnelId: id, state: "failed", connections: 0, error });
  }
}

export function stopTunnel(id: string): void {
  waiting.delete(id);
  setSignIn(id, false);
  void attempt(() => ipc.stopTunnel(id));
}

export function toggleTunnel(id: string): void {
  if (isTunnelOn(tunnelLook(get(), id).look)) stopTunnel(id);
  else void startTunnel(id);
}

export function signInForTunnel({ id, serverId }: Tunnel): void {
  signInFor(id, serverId, () => void startTunnel(id));
}

export async function saveTunnel(id: string | null, input: TunnelInput): Promise<Tunnel> {
  const saved = await ipc.saveTunnel(id, input);
  set(({ tunnels }) => ({
    tunnels: tunnels.some((tunnel) => tunnel.id === saved.id)
      ? tunnels.map((tunnel) => (tunnel.id === saved.id ? saved : tunnel))
      : [...tunnels, saved],
  }));
  return saved;
}

/** For when the port is taken. */
export async function movePort(tunnel: Tunnel, listenPort: number): Promise<void> {
  const { id, ...input } = tunnel;
  if (await attempt(() => saveTunnel(id, { ...input, listenPort }))) await startTunnel(id);
}

export async function deleteTunnel(tunnel: Tunnel): Promise<void> {
  const { id, ...input } = tunnel;
  await ipc.deleteTunnel(id);
  waiting.delete(id);
  set(({ tunnels }) => ({ tunnels: tunnels.filter((other) => other.id !== id) }));
  say(tr(`ลบ ${tunnel.name} แล้ว`, `Deleted ${tunnel.name}`), () => void attempt(() => saveTunnel(null, input)));
}

/* Folder sync */

function patchWork(pairId: string, change: Partial<SyncWork>): void {
  set(({ syncWork }) => {
    const work = syncWork[pairId];
    return work ? { syncWork: { ...syncWork, [pairId]: { ...work, ...change } } } : {};
  });
}

function without<T>(items: Record<string, T>, key: string): Record<string, T> {
  return Object.fromEntries(Object.entries(items).filter(([name]) => name !== key));
}

function forgetWork(pairId: string): void {
  waiting.delete(pairId);
  set(({ syncWork, syncRuns }) => ({ syncWork: without(syncWork, pairId), syncRuns: without(syncRuns, pairId) }));
}

export function isSyncing({ syncRuns }: State, pairId: string): boolean {
  return syncRuns[pairId]?.state === "running";
}

export function syncUpdated(run: SyncRun): void {
  set(({ syncRuns }) => ({ syncRuns: { ...syncRuns, [run.pairId]: run } }));
  if (run.state === "running") return;
  // For the time it was last synced.
  void ipc.listSyncPairs().then(
    (syncPairs) => set({ syncPairs }),
    () => {},
  );
}

export async function compareFolders(pairId: string): Promise<void> {
  if (isSyncing(get(), pairId)) return;
  forgetWork(pairId);
  const attemptId = newId();
  const work: SyncWork = { status: "comparing", attemptId, comparison: null, error: null, picks: {}, deletes: false };
  set(({ syncWork }) => ({ syncWork: { ...syncWork, [pairId]: work } }));
  const isCurrent = () => get().syncWork[pairId]?.attemptId === attemptId;
  try {
    const comparison = await ipc.compareFolders({ pairId, attemptId, secret: null, remember: false });
    if (isCurrent()) patchWork(pairId, { status: "ready", comparison });
  } catch (reason) {
    const error = asAppError(reason);
    const status = needsSignIn(attemptId, error) ? "signIn" : "failed";
    if (isCurrent()) patchWork(pairId, { status, error });
  }
}

/** Shows a pair and compares it, unless it is being synced. The one shown before lets go of its connection. */
export function openPair(pairId: string): void {
  const state = get();
  const before = state.syncPair;
  set({ screen: "sync", syncPair: pairId, palette: false });
  if (before && before !== pairId && !isSyncing(state, before)) {
    forgetWork(before);
    void ipc.closeSync(before);
  }
  void compareFolders(pairId);
}

export function signInForPair({ id, serverId }: SyncPair): void {
  signInFor(id, serverId, () => {
    // The tab that asked is in front now.
    if (get().syncPair === id) set({ screen: "sync" });
    void compareFolders(id);
  });
}

export function pickFile(pairId: string, path: string, ticked: boolean): void {
  const work = get().syncWork[pairId];
  if (work) patchWork(pairId, { picks: { ...work.picks, [path]: ticked } });
}

export function setDeletes(pairId: string, deletes: boolean): void {
  patchWork(pairId, { deletes });
}

export async function runSync(pairId: string, choice: SyncChoice): Promise<void> {
  await attempt(async () => {
    await ipc.runSync(pairId, choice);
    patchWork(pairId, { status: "started" });
  });
}

/** Changing what a pair means makes its comparison useless, so it is compared again. */
export async function savePair(id: string | null, input: SyncPairInput, folderId: string | null): Promise<void> {
  const saved = await ipc.saveSyncPair(id, input, folderId);
  forgetWork(saved.id);
  set({ syncPairs: await ipc.listSyncPairs() });
  openPair(saved.id);
}

/** Rust keeps no copy of a deleted pair, and a folder on this computer can only be chosen in a dialog. */
export async function deletePair({ id }: SyncPair): Promise<void> {
  await ipc.deleteSyncPair(id);
  forgetWork(id);
  set(({ syncPairs }) => ({ syncPairs: syncPairs.filter((pair) => pair.id !== id), syncPair: null }));
  say(tr("ลบคู่นี้แล้ว ไฟล์ทั้งสองฝั่งยังอยู่ครบ", "Pair deleted. No files were touched."));
}
