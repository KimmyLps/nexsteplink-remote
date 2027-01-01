// Comparing the config of two environments. Nothing here outlives the page except what was accepted.
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useEffect, useState } from "react";
import type { ConfigComparison } from "../ipc/bindings/ConfigComparison";
import type { ConfigRow } from "../ipc/bindings/ConfigRow";
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import { asAppError, ipc } from "../ipc/client";
import { configPlaces, missingRows, missingText, placeBefore, type ConfigPlace } from "../lib/config-compare";
import { attempt, errorText } from "./errors";
import { ENVIRONMENTS } from "../lib/format";
import { markOf } from "./rancher";
import { get, say, set, tr, type State } from "./store";

export function placeName(state: State, { name, target }: ConfigPlace): string {
  const mark = markOf(state, target.workload);
  return name || (mark ? ENVIRONMENTS[mark].name : tr("ยังไม่ระบุ", "Not marked"));
}

/** `trackId` is the environment the user comes from, and `isRun` whether a release waits for an answer there. */
export function openConfig(app: ReleaseApp, trackId: string, rightId?: string, isRun = false): void {
  const places = configPlaces(app);
  const before = (place: ConfigPlace | undefined) => place && placeBefore(places, place.id);
  const wanted = places.find(({ id }) => id === rightId);
  const own = places.filter((place) => place.trackId === trackId).findLast((place) => before(place));
  const right = (before(wanted) && wanted) || own || places.findLast((place) => before(place));
  const left = before(right);
  if (!right || !left) return;
  set({ screen: "config", palette: false, configView: { appId: app.id, trackId, left: left.id, right: right.id, isRun } });
}

export const canCompare = (app: ReleaseApp): boolean => {
  const places = configPlaces(app);
  return places.some(({ id }) => placeBefore(places, id));
};

interface Read {
  found: ConfigComparison | null;
  error: string | null;
}

/** Reads both sides, and again each time `reads` changes. */
export function useComparison(appId: string, left: ConfigPlace | undefined, right: ConfigPlace | undefined, reads = 0) {
  const pair = `${appId} ${left?.id} ${right?.id}`;
  const [result, setResult] = useState<Read & { pair: string }>({ found: null, error: null, pair });
  const [from, to] = [left?.target, right?.target];
  useEffect(() => {
    if (!from || !to) return;
    let isOver = false;
    ipc.compareConfig(appId, from, to).then(
      (found) => !isOver && setResult({ found, error: null, pair }),
      (reason: unknown) => !isOver && setResult({ found: null, error: errorText(asAppError(reason)), pair }),
    );
    return () => {
      isOver = true;
    };
    // The pair says which targets these are.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [pair, reads]);
  // What another pair found says nothing about this one.
  const { found, error } = result.pair === pair ? result : { found: null, error: null };
  const change = (row: ConfigRow) => {
    setResult((now) => now.found && now.pair === pair ? { ...now, found: { ...now.found, rows: now.found.rows.map((one) => (one.id === row.id ? row : one)) } } : now);
  };
  return { found, error, change };
}

/** Remembers that a difference is meant to be, or forgets that. */
export async function keepRow(appId: string, left: ConfigPlace, right: ConfigPlace, row: ConfigRow, change: (row: ConfigRow) => void): Promise<void> {
  const keep = async (isKept: boolean) => {
    const ok = await attempt(() => ipc.keepConfig(appId, left.target, right.target, row.id, isKept ? row.mark : null));
    if (ok) change({ ...row, isKept, needsLook: !isKept });
    return ok;
  };
  const isKept = !row.isKept;
  if (!(await keep(isKept)) || !isKept) return;
  const name = rowName(row);
  say(tr(`จำไว้แล้ว จะไม่เตือนเรื่อง ${name} อีกจนกว่าค่าจะเปลี่ยน`, `Remembered. ${name} will not be raised again until it changes.`), () => void keep(false));
}

export function rowName({ what, name }: ConfigRow): string {
  switch (what) {
    case "memory":
      return tr("หน่วยความจำสูงสุด", "Memory limit");
    case "cpu":
      return tr("CPU สูงสุด", "CPU limit");
    case "readiness":
      return tr("ตรวจความพร้อม", "Readiness check");
    default:
      return name;
  }
}

export function copyMissing(rows: ConfigRow[]): void {
  const count = missingRows(rows).filter(({ what }) => what === "variable").length;
  void writeText(missingText(rows))
    .then(() => say(tr(`คัดลอก ${count} ชื่อแล้ว ค่าลับเว้นว่างไว้ให้`, `Copied ${count} names. Secrets are left blank.`)))
    .catch(() => {});
}

export function leaveConfig(): void {
  const view = get().configView;
  set({ screen: "release", releaseTrack: view?.trackId ?? get().releaseTrack, configView: null });
}
