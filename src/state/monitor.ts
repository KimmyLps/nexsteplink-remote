// Watches servers over connections that are already open. Kept apart from the main store, because it
// changes every few seconds.
import { create } from "zustand";
import type { AppError } from "../ipc/bindings/AppError";
import type { Container } from "../ipc/bindings/Container";
import type { ContainerAction } from "../ipc/bindings/ContainerAction";
import type { ContainerStats } from "../ipc/bindings/ContainerStats";
import type { DockerDiskUse } from "../ipc/bindings/DockerDiskUse";
import type { DockerReport } from "../ipc/bindings/DockerReport";
import type { MonitorSnapshot } from "../ipc/bindings/MonitorSnapshot";
import type { MonitoringPreference } from "../ipc/bindings/MonitoringPreference";
import { asAppError, ipc } from "../ipc/client";
import { addSample, isRunning, type Sample } from "../lib/machine";
import { errorText } from "./errors";
import { checkDisks } from "./notify";
import { newId, serverName, showTab } from "./sessions";
import { ask, get, say, serverOf, set, tr, useStore } from "./store";

export const DEFAULT_INTERVAL = 5;
/** CPU and speeds need two readings, so the second one comes quickly. */
const SECOND_READING_MS = 1200;
const RETRY_MS = 10_000;
const DOCKER_MS = 10_000;
const LOG_LINES = 200;

export interface Watch {
  latest: MonitorSnapshot | null;
  samples: Sample[];
  error: AppError | null;
}

export interface DockerView {
  report: DockerReport | null;
  /** Why the report couldn't be read at all. */
  error: AppError | null;
  stats: Record<string, ContainerStats>;
  diskUse: DockerDiskUse | null;
  measuring: boolean;
  busy: Record<string, ContainerAction>;
  /** What went wrong with the last action on a container. */
  failures: Record<string, string>;
  logs: Record<string, { text: string | null; error: string | null }>;
}

const NO_DOCKER: DockerView = {
  report: null,
  error: null,
  stats: {},
  diskUse: null,
  measuring: false,
  busy: {},
  failures: {},
  logs: {},
};

interface MonitorState {
  preferences: Record<string, MonitoringPreference>;
  watches: Record<string, Watch>;
  docker: Record<string, DockerView>;
  /** The server whose Docker page is open. */
  dockerServer: string | null;
}

export const useMonitor = create<MonitorState>()(() => ({
  preferences: {},
  watches: {},
  docker: {},
  dockerServer: null,
}));

/** One session for each server, shared by its monitor and Docker pages. */
const sessions = new Map<string, Promise<string>>();
const timers = new Map<string, { timer?: ReturnType<typeof setTimeout>; stopped: boolean }>();

export function isConnected(serverId: string): boolean {
  return Object.values(get().panes).some((pane) => pane.serverId === serverId && pane.status === "ready");
}

async function sessionFor(serverId: string): Promise<string> {
  let session = sessions.get(serverId);
  if (!session) {
    session = ipc.openMonitor({ serverId, attemptId: newId(), secret: null, secretFor: null, remember: false });
    sessions.set(serverId, session);
    session.catch(() => {
      if (sessions.get(serverId) === session) sessions.delete(serverId);
    });
  }
  const id = await session;
  // The last terminal can close while this opens. Keeping it would keep the connection open.
  // eslint-disable-next-line @typescript-eslint/only-throw-error -- the same shape a failed call rejects with
  if (sessions.get(serverId) !== session) throw { code: "CANCELLED", message: "", retryable: true, details: null, jumpServerId: null, vpnId: null };
  return id;
}

function closeSession(serverId: string): void {
  const session = sessions.get(serverId);
  sessions.delete(serverId);
  void session?.then((id) => ipc.closeMonitor(id)).catch(() => {});
}

/** Forgets a monitor session that ended, so the next reading opens a new one. */
export function monitorSessionClosed(sessionId: string): void {
  for (const [serverId, session] of sessions) {
    void session
      .then((id) => {
        if (id === sessionId && sessions.get(serverId) === session) sessions.delete(serverId);
      })
      .catch(() => {});
  }
}

/** Starts and stops watching to match what is connected, turned on and shown. */
function reconcile(): void {
  const { preferences, dockerServer } = useMonitor.getState();
  for (const { serverId, enabled } of Object.values(preferences)) {
    if (enabled && isConnected(serverId)) startWatching(serverId);
    else stopWatching(serverId);
  }
  for (const serverId of [...timers.keys()]) if (!preferences[serverId]) stopWatching(serverId);
  for (const serverId of [...sessions.keys()]) {
    if (!timers.has(serverId) && !(serverId === dockerServer && isConnected(serverId))) closeSession(serverId);
  }
}

function startWatching(serverId: string): void {
  if (timers.has(serverId)) return;
  const task: { timer?: ReturnType<typeof setTimeout>; stopped: boolean } = { stopped: false };
  timers.set(serverId, task);
  putWatch(serverId, { latest: null, samples: [], error: null });
  const read = async () => {
    let wait = (useMonitor.getState().preferences[serverId]?.intervalSeconds ?? DEFAULT_INTERVAL) * 1000;
    try {
      const latest = await ipc.readMonitor(await sessionFor(serverId));
      if (task.stopped) return;
      const { samples } = useMonitor.getState().watches[serverId]!;
      checkDisks(serverId, latest);
      putWatch(serverId, { latest, samples: addSample(samples, latest, Date.now()), error: null });
      if (!latest.cpu) wait = SECOND_READING_MS;
    } catch (reason) {
      if (task.stopped) return;
      const error = asAppError(reason);
      putWatch(serverId, { ...useMonitor.getState().watches[serverId]!, error });
      if (error.code === "MONITORING_UNSUPPORTED") return;
      wait = Math.max(wait, RETRY_MS);
    }
    task.timer = setTimeout(() => void read(), wait);
  };
  void read();
}

function stopWatching(serverId: string): void {
  const task = timers.get(serverId);
  if (!task) return;
  task.stopped = true;
  clearTimeout(task.timer);
  timers.delete(serverId);
  useMonitor.setState(({ watches: { [serverId]: _stopped, ...watches } }) => ({ watches }));
}

function putWatch(serverId: string, watch: Watch): void {
  useMonitor.setState(({ watches }) => ({ watches: { ...watches, [serverId]: watch } }));
}

export async function startMonitoring(): Promise<void> {
  const saved = await ipc.loadMonitoring();
  useMonitor.setState({
    preferences: Object.fromEntries(saved.map((preference) => [preference.serverId, preference])),
  });
  useStore.subscribe((state, previous) => {
    if (state.panes !== previous.panes) reconcile();
  });
  reconcile();
}

export function setMonitoring(serverId: string, change: Partial<MonitoringPreference>): void {
  const { preferences } = useMonitor.getState();
  const before = preferences[serverId] ?? { serverId, enabled: false, intervalSeconds: DEFAULT_INTERVAL };
  const preference = { ...before, ...change };
  const put = (preference: MonitoringPreference) => {
    useMonitor.setState(({ preferences }) => ({ preferences: { ...preferences, [serverId]: preference } }));
    reconcile();
  };
  put(preference);
  ipc.saveMonitoring(preference).catch((reason: unknown) => {
    put(before);
    say(errorText(asAppError(reason)));
  });
}

export function stopMonitoring(serverId: string): void {
  setMonitoring(serverId, { enabled: false });
  const name = serverName(serverId);
  say(tr(`ปิดการดูสถานะของ ${name} แล้ว`, `Monitoring is off for ${name}`), () =>
    setMonitoring(serverId, { enabled: true }),
  );
}

export function openMonitor(serverId: string, view: "overview" | "docker"): void {
  const { tabs, panes } = get();
  const isLive = (id: string) => panes[id]?.serverId === serverId && panes[id]?.status === "ready";
  // Commands from the page go to this server's terminal, so that becomes the current tab.
  const tab =
    tabs.find((tab) => tab.id === get().activeTab && isLive(tab.focus)) ?? tabs.find((tab) => tab.panes.some(isLive));
  if (tab) showTab(tab.id, isLive(tab.focus) ? tab.focus : tab.panes.find(isLive));
  set({ screen: "monitor", monitorServer: serverId, monitorView: view, palette: false, dialog: null });
}

/** The server's terminal that a command can go to. */
export function showTerminalOf(serverId: string): boolean {
  const { tabs, panes } = get();
  const isLive = (id: string) =>
    panes[id]?.serverId === serverId && panes[id]?.kind === "terminal" && panes[id]?.status === "ready";
  const tab = tabs.find((tab) => tab.panes.some(isLive));
  if (tab) showTab(tab.id, isLive(tab.focus) ? tab.focus : tab.panes.find(isLive));
  return tab !== undefined;
}

function patchDocker(serverId: string, change: (view: DockerView) => Partial<DockerView>): void {
  useMonitor.setState(({ docker }) => {
    const view = docker[serverId] ?? NO_DOCKER;
    return { docker: { ...docker, [serverId]: { ...view, ...change(view) } } };
  });
}

const reports = new Map<string, number>();

/** The newest request wins, so a slow answer can't undo what an action just changed. */
export async function readDocker(serverId: string): Promise<void> {
  const turn = (reports.get(serverId) ?? 0) + 1;
  reports.set(serverId, turn);
  try {
    const report = await ipc.readDocker(await sessionFor(serverId));
    if (reports.get(serverId) === turn) patchDocker(serverId, () => ({ report, error: null }));
  } catch (reason) {
    const error = asAppError(reason);
    if (reports.get(serverId) === turn && error.code !== "CANCELLED") patchDocker(serverId, () => ({ error }));
  }
}

async function readStats(serverId: string): Promise<void> {
  const view = useMonitor.getState().docker[serverId];
  if (view?.report?.status !== "ready" || !view.report.overview.containers.some(isRunning)) return;
  // Without them the page only lacks numbers, and the next round asks again.
  const stats = await ipc.readDockerStats(await sessionFor(serverId)).catch(() => null);
  if (stats) patchDocker(serverId, () => ({ stats: Object.fromEntries(stats.map((one) => [one.id, one])) }));
}

/** Keeps the page's data fresh until the returned function is called. */
export function watchDocker(serverId: string): () => void {
  useMonitor.setState({ dockerServer: serverId });
  let stopped = false;
  let timer: ReturnType<typeof setTimeout>;
  const read = async () => {
    await readDocker(serverId);
    if (!stopped) await readStats(serverId).catch(() => {});
    if (!stopped) timer = setTimeout(() => void read(), DOCKER_MS);
  };
  void read();
  return () => {
    stopped = true;
    clearTimeout(timer);
    useMonitor.setState(({ dockerServer }) => (dockerServer === serverId ? { dockerServer: null } : {}));
    reconcile();
  };
}

export async function measureVolumes(serverId: string): Promise<void> {
  patchDocker(serverId, () => ({ measuring: true }));
  try {
    const diskUse = await ipc.readDockerDiskUse(await sessionFor(serverId));
    patchDocker(serverId, () => ({ diskUse }));
  } catch (reason) {
    say(errorText(asAppError(reason)));
  }
  patchDocker(serverId, () => ({ measuring: false }));
}

export async function readLogs(serverId: string, containerId: string): Promise<void> {
  const put = (log: DockerView["logs"][string]) =>
    patchDocker(serverId, ({ logs }) => ({ logs: { ...logs, [containerId]: log } }));
  try {
    put({ text: await ipc.readDockerLogs(await sessionFor(serverId), containerId, LOG_LINES), error: null });
  } catch (reason) {
    put({ text: null, error: dockerMessage(asAppError(reason)) });
  }
}

/** Docker's own words say more than ours. */
function dockerMessage(error: AppError): string {
  return error.code === "DOCKER_FAILED" ? error.message : errorText(error);
}

export function controlContainer(serverId: string, { id, name }: Container, action: ContainerAction): void {
  if (serverOf(get(), serverId)?.environment !== "production") return void control(serverId, id, name, action);
  const server = serverName(serverId);
  const [verb, detail] = {
    start: [tr("เริ่ม", "Start"), tr("คำสั่งข้างใน container จะรันทันที", "The command inside the container runs right away.")],
    stop: [
      tr("หยุด", "Stop"),
      tr(
        "บริการนี้จะใช้ไม่ได้จนกว่าจะเริ่มใหม่ ข้อมูลใน volume ยังอยู่ครบ",
        "This service is unavailable until you start it again. Data in its volumes is kept.",
      ),
    ],
    restart: [
      tr("รีสตาร์ต", "Restart"),
      tr("บริการนี้จะใช้ไม่ได้ชั่วครู่ระหว่างรีสตาร์ต", "This service is briefly unavailable while it restarts."),
    ],
  }[action] as [string, string];
  ask({
    title: tr(`${verb} ${name} บน ${server}`, `${verb} ${name} on ${server}`),
    detail: `${tr("เครื่องนี้เป็น Production", "This is a Production server.")} ${detail}`,
    command: `docker ${action} ${name}`,
    confirm: verb,
    dangerous: action !== "start",
    onConfirm: () => void control(serverId, id, name, action),
  });
}

async function control(serverId: string, id: string, name: string, action: ContainerAction): Promise<void> {
  if (useMonitor.getState().docker[serverId]?.busy[id]) return;
  patchDocker(serverId, ({ busy, failures: { [id]: _old, ...failures } }) => ({ busy: { ...busy, [id]: action }, failures }));
  let failure: string | null = null;
  try {
    await ipc.controlContainer(await sessionFor(serverId), id, action);
  } catch (reason) {
    failure = dockerMessage(asAppError(reason));
  }
  await readDocker(serverId);
  patchDocker(serverId, ({ busy: { [id]: _done, ...busy }, failures, stats: { [id]: _old, ...stats } }) => ({
    busy,
    stats,
    failures: failure === null ? failures : { ...failures, [id]: failure },
  }));
  const { report } = useMonitor.getState().docker[serverId]!;
  const now = report?.status === "ready" ? report.overview.containers.find((one) => one.id === id) : undefined;
  void readLogs(serverId, id);
  if (failure !== null) {
    const texts = {
      start: tr(`เริ่ม ${name} ไม่สำเร็จ`, `Couldn't start ${name}`),
      stop: tr(`หยุด ${name} ไม่สำเร็จ`, `Couldn't stop ${name}`),
      restart: tr(`รีสตาร์ต ${name} ไม่สำเร็จ`, `Couldn't restart ${name}`),
    };
    return say(texts[action]);
  }
  if (action !== "stop" && now?.state === "exited") {
    return say(
      tr(
        `${name} เริ่มแล้วหยุดทันที รหัส ${now.exitCode} ดู log ล่าสุดในแผงด้านขวา`,
        `${name} started and stopped at once with code ${now.exitCode}. See its recent log on the right.`,
      ),
    );
  }
  const texts = {
    start: tr(`เริ่ม ${name} แล้ว`, `Started ${name}`),
    stop: tr(`หยุด ${name} แล้ว`, `Stopped ${name}`),
    restart: tr(`รีสตาร์ต ${name} แล้ว`, `Restarted ${name}`),
  };
  say(texts[action]);
}
