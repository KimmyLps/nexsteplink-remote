// The log page. Rust reads, keeps and searches the lines; this holds only what is on the screen.
import type { LogLevel } from "../ipc/bindings/LogLevel";
import type { LogLine } from "../ipc/bindings/LogLine";
import type { LogPage } from "../ipc/bindings/LogPage";
import type { LogPlace } from "../ipc/bindings/LogPlace";
import type { LogQuery } from "../ipc/bindings/LogQuery";
import type { LogSet } from "../ipc/bindings/LogSet";
import type { LogSource } from "../ipc/bindings/LogSource";
import { ipc } from "../ipc/client";
import { colorsFor, placeKey } from "../lib/logs";
import { signInFor } from "./automation";
import { attempt } from "./errors";
import { serverName } from "./sessions";
import { ask, get, say, set, tr } from "./store";

export interface LogView {
  places: LogPlace[];
  colors: Record<string, string>;
  setId: string | null;
  minutes: number;
  text: string;
  level: LogLevel;
  /** Keys of places. */
  hidden: string[];
  page: LogPage | null;
  /** The newest line when the page was paused. */
  until: number | null;
  around: number | null;
  limit: number;
  /** The line that is open, with those around it. */
  open: number | null;
  near: LogLine[];
}

const USUAL_LIMIT = 200;
export const MOST_LINES = 1000;
/** Long enough to look at another page and come back. */
const KEEP_MS = 2 * 60_000;

export const NO_LOGS: LogView = {
  places: [],
  colors: {},
  setId: null,
  minutes: 60,
  text: "",
  level: "normal",
  hidden: [],
  page: null,
  until: null,
  around: null,
  limit: USUAL_LIMIT,
  open: null,
  near: [],
};

function patch(change: Partial<LogView>): void {
  set(({ logs }) => ({ logs: { ...logs, ...change } }));
}

export async function loadLogSets(): Promise<void> {
  set({ logSets: await ipc.listLogSets() });
}

/* Reading */

/** Whether Rust reads what the page shows. */
let isReading = false;
let closing: ReturnType<typeof setTimeout> | undefined;

/** Called while the page is on the screen. The returned function is for when it goes away. */
export function watchLogs(): () => void {
  clearTimeout(closing);
  const { places } = get().logs;
  if (places.length && !isReading) void read();
  else void refreshLogs();
  return () => {
    closing = setTimeout(() => {
      isReading = false;
      patch({ page: null, until: null, around: null, open: null, near: [], limit: USUAL_LIMIT });
      void ipc.closeLogs().catch(() => {});
    }, KEEP_MS);
  };
}

async function read(): Promise<void> {
  const { places, minutes } = get().logs;
  await attempt(async () => {
    if (places.length) await ipc.showLogs(places, minutes);
    else await ipc.closeLogs();
    isReading = places.length > 0;
  });
  await refreshLogs();
}

export function showPlaces(places: LogPlace[], setId: string | null = null): void {
  const { logs } = get();
  const keys = places.map(placeKey);
  patch({
    places,
    setId,
    colors: colorsFor(places, logs.colors),
    hidden: logs.hidden.filter((key) => keys.includes(key)),
    until: null,
    around: null,
    open: null,
    ...(places.length ? {} : { page: null }),
  });
  if (get().screen === "logs") void read();
  else {
    isReading = false;
    set({ screen: "logs", palette: false, dialog: null });
  }
}

let isAsking = false;
let isStale = false;

function queryOf({ text, level, minutes, hidden, until, around, limit, page }: LogView): LogQuery {
  const sources = page?.sources ?? [];
  return {
    text,
    level,
    minutes,
    hidden: sources.filter(({ place }) => hidden.includes(placeKey(place))).map(({ id }) => id),
    names: sources.map(({ id, place }) => [id, sourceName(place)]),
    until,
    around,
    limit,
  };
}

/** One question at a time. What changes meanwhile is asked for right after. */
export async function refreshLogs(): Promise<void> {
  if (isAsking) {
    isStale = true;
    return;
  }
  isAsking = true;
  try {
    do {
      isStale = false;
      const { logs, screen } = get();
      if (screen !== "logs" || !logs.places.length || document.hidden) return;
      const page = await ipc.queryLogs(queryOf(logs));
      const isNew = !logs.page || page.sources.some(({ id }) => !logs.page?.sources.some((one) => one.id === id));
      patch({ page });
      // Names and hidden sources are told by id, which the first answer brings.
      if (isNew) isStale = true;
    } while (isStale);
  } catch {
    // The next change asks again.
  } finally {
    isAsking = false;
  }
}

/* Looking around */

export function sourceName(place: LogPlace): string {
  return place.kind === "pods" ? place.workload.name : serverName(place.serverId);
}

export function changeSearch(change: Partial<Pick<LogView, "text" | "level">>): void {
  patch({ ...change, around: null, open: null, limit: USUAL_LIMIT });
  void refreshLogs();
}

export function changeMinutes(minutes: number): void {
  patch({ minutes, until: null, around: null, open: null, limit: USUAL_LIMIT });
  void read();
}

export function pauseLogs(): void {
  const { until, page } = get().logs;
  if (until === null && page) patch({ until: page.newest });
}

export function goLive(): void {
  patch({ until: null, around: null, open: null, limit: USUAL_LIMIT });
  void refreshLogs();
}

export function showEarlier(): void {
  pauseLogs();
  patch({ limit: Math.min(MOST_LINES, get().logs.limit + USUAL_LIMIT) });
  void refreshLogs();
}

/** Opens a line, and stays there. */
export function openLine(id: number | null, isElsewhere = false): void {
  pauseLogs();
  patch({ open: id, near: [], ...(isElsewhere ? { around: id } : {}) });
  if (isElsewhere) void refreshLogs();
  if (id === null) return;
  void ipc.logsAround(id).then(
    (near) => get().logs.open === id && patch({ near }),
    () => {},
  );
}

export function toggleSource(place: LogPlace): void {
  const key = placeKey(place);
  const { hidden } = get().logs;
  patch({ hidden: hidden.includes(key) ? hidden.filter((one) => one !== key) : [...hidden, key] });
  void refreshLogs();
}

export function removeSource(place: LogPlace): void {
  showPlaces(get().logs.places.filter((one) => placeKey(one) !== placeKey(place)));
}

/* Trouble */

export function retrySource({ id }: LogSource, asRoot = false): void {
  void attempt(() => ipc.retryLog(id, asRoot));
}

export function signInForSource(source: LogSource): void {
  const { place } = source;
  if (place.kind === "pods") return;
  signInFor(`log ${source.id}`, place.serverId, () => {
    set({ screen: "logs" });
    for (const one of get().logs.page?.sources ?? []) {
      if (one.state.kind === "signIn" && one.place.kind !== "pods" && one.place.serverId === place.serverId) retrySource(one, one.isRoot);
    }
  });
}

export async function answerSource({ id }: LogSource, password: string | null): Promise<void> {
  await attempt(() => ipc.answerLog(id, password));
}

/* Sets and files */

export async function saveSet(name: string): Promise<void> {
  const saved = await ipc.saveLogSet(name, get().logs.places);
  set(({ logSets }) => ({ logSets: [...logSets, saved] }));
  patch({ setId: saved.id });
  say(tr(`บันทึกชุด ${saved.name} แล้ว`, `Saved ${saved.name}`));
}

export function deleteSet({ id, name }: LogSet): void {
  ask({
    title: tr(`ลบชุด ${name}`, `Delete ${name}`),
    detail: tr("ลบเฉพาะชื่อชุดและรายการแหล่ง log ในเซิร์ฟเวอร์ไม่ถูกแตะ", "Deletes only the set and its list of sources. The logs on the servers are not touched."),
    confirm: tr("ลบชุดนี้", "Delete the set"),
    onConfirm: () =>
      void attempt(async () => {
        await ipc.deleteLogSet(id);
        set(({ logSets }) => ({ logSets: logSets.filter((one) => one.id !== id) }));
        patch({ setId: null });
      }),
  });
}

export async function exportLogs(): Promise<void> {
  const { logs } = get();
  await attempt(async () => {
    const lines = await ipc.exportLogs(queryOf({ ...logs, until: logs.until ?? logs.page?.newest ?? null }));
    if (lines === null) return;
    say(tr(`บันทึก ${lines.toLocaleString()} บรรทัดเป็นไฟล์แล้ว`, `Saved ${lines.toLocaleString()} ${lines === 1 ? "line" : "lines"} to a file`));
  });
}

