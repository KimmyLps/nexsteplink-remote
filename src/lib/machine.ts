// Turns readings from a server into what the monitor and Docker pages show.
import type { Container } from "../ipc/bindings/Container";
import type { DiskActivity } from "../ipc/bindings/DiskActivity";
import type { MonitorSnapshot } from "../ipc/bindings/MonitorSnapshot";
import type { MountUsage } from "../ipc/bindings/MountUsage";
import type { NetworkActivity } from "../ipc/bindings/NetworkActivity";
import { formatSize } from "./format";

type Text = (thai: string, english: string) => string;

/** What charts keep of each reading. */
export type Sample = Pick<MonitorSnapshot, "cpu" | "memory" | "load" | "disks" | "networks"> & { at: number };

export const HISTORY_MS = 60 * 60 * 1000;

export function addSample(samples: Sample[], { cpu, memory, load, disks, networks }: MonitorSnapshot, at: number): Sample[] {
  const first = samples.findIndex((sample) => sample.at >= at - HISTORY_MS);
  return [...(first < 0 ? [] : samples.slice(first)), { at, cpu, memory, load, disks, networks }];
}

/** Totals over every network card, or `null` before there are two readings. */
export function traffic(networks: NetworkActivity[]): { down: number; up: number } | null {
  if (networks.every((card) => card.received === null)) return null;
  return {
    down: networks.reduce((sum, card) => sum + (card.received ?? 0), 0),
    up: networks.reduce((sum, card) => sum + (card.sent ?? 0), 0),
  };
}

export function formatRate(bytes: number | null): string {
  return bytes === null ? "" : `${formatSize(bytes)}/s`;
}

export function formatPercent(value: number | null | undefined, digits = 0): string {
  return value === null || value === undefined ? "" : `${value.toFixed(digits)}%`;
}

/** The same way `df` counts it: without the space reserved for root. */
export function fullness(mount: MountUsage): number {
  const usable = mount.used + mount.available;
  return usable === 0 ? 0 : Math.ceil((mount.used / usable) * 100);
}

export const NEARLY_FULL = 85;

export function fullest(mounts: MountUsage[]): MountUsage | undefined {
  return mounts.reduce<MountUsage | undefined>(
    (most, mount) => (!most || fullness(mount) > fullness(most) ? mount : most),
    undefined,
  );
}

/** File systems under the disk they are on. Those on none, such as LVM volumes, come last without one. */
export function byDisk(disks: DiskActivity[], mounts: MountUsage[]): { disk: DiskActivity | null; mounts: MountUsage[] }[] {
  const diskOf = (mount: MountUsage) =>
    disks
      .filter(({ name }) => mount.device.startsWith(`/dev/${name}`) && /^p?\d*$/.test(mount.device.slice(5 + name.length)))
      .at(0);
  const groups = disks.map((disk) => ({ disk, mounts: mounts.filter((mount) => diskOf(mount) === disk) }));
  const others = mounts.filter((mount) => !diskOf(mount));
  return others.length ? [...groups, { disk: null, mounts: others }] : groups;
}

/** A round number just above the largest value, so the top of a chart is easy to read. */
export function chartTop(values: (number | null)[]): number {
  const largest = Math.max(1024, ...values.map((value) => value ?? 0));
  const unit = 1024 ** Math.floor(Math.log(largest) / Math.log(1024));
  const steps = [1, 2, 5, 10, 20, 50, 100, 200, 500, 1024];
  return unit * steps.find((step) => step * unit >= largest)!;
}

export const CHART = { width: 600, height: 120 };

/** Splits where readings are missing, so a pause isn't drawn as a slope. */
export function chartLines(
  points: { x: number; value: number | null }[],
  top: number,
  longestGap: number,
): { line: string; area: string } {
  const runs: { x: number; y: number }[][] = [];
  let before: number | null = null;
  for (const { x, value } of points) {
    if (value === null) {
      before = null;
      continue;
    }
    const y = CHART.height - 1 - Math.min(1, value / top) * (CHART.height - 3);
    if (before === null || x - before > longestGap) runs.push([]);
    runs.at(-1)!.push({ x: x * CHART.width, y });
    before = x;
  }
  const draw = (run: { x: number; y: number }[]) =>
    `M${run.map(({ x, y }) => `${x.toFixed(1)} ${y.toFixed(1)}`).join("L")}`;
  return {
    line: runs.map(draw).join(""),
    area: runs
      .map((run) => `${draw(run)}L${run.at(-1)!.x.toFixed(1)} ${CHART.height}L${run[0]!.x.toFixed(1)} ${CHART.height}Z`)
      .join(""),
  };
}

export function formatDuration(seconds: number, t: Text): string {
  const steps: [number, string, string][] = [
    [365 * 86400, "ปี", "year"],
    [30 * 86400, "เดือน", "month"],
    [86400, "วัน", "day"],
    [3600, "ชั่วโมง", "hour"],
    [60, "นาที", "minute"],
  ];
  // One month could be 30 days or 59, so long units wait until there are two of them.
  const [size, thai, english] = steps.find(([size]) => seconds >= (size > 86400 ? 2 * size : size)) ?? [1, "วินาที", "second"];
  const count = Math.max(0, Math.floor(seconds / size));
  return t(`${count} ${thai}`, `${count} ${english}${count === 1 ? "" : "s"}`);
}

/** Seconds since a time Docker wrote, or `null` when it never happened (Docker writes year 1). */
export function secondsSince(time: string | null, now: number): number | null {
  const at = time === null ? NaN : Date.parse(time);
  return Number.isNaN(at) || at <= 0 ? null : Math.max(0, (now - at) / 1000);
}

export function isRunning({ state }: Container): boolean {
  return state === "running" || state === "restarting" || state === "paused";
}

/** What happened to a container and when, with the class of its light. */
export function containerStatus(container: Container, now: number, t: Text): { led: string; text: string } {
  const { state, health, exitCode, outOfMemory } = container;
  const since = (time: string, thai: string, english: string) => {
    const seconds = secondsSince(time, now);
    if (seconds === null) return t(thai, english);
    const duration = formatDuration(seconds, t);
    return t(`${thai} ${duration}`, `${english} ${duration}`);
  };
  switch (state) {
    case "running": {
      const led = health === "unhealthy" ? "ask" : health === "starting" ? "busy" : "ready";
      return { led, text: since(container.startedAt, "ทำงานมา", "Up") };
    }
    case "paused":
      return { led: "ask", text: t("พักไว้", "Paused") };
    case "restarting":
      return { led: "busy", text: t(`เริ่มใหม่ซ้ำ รหัส ${exitCode}`, `Restarting, code ${exitCode}`) };
    case "created":
      return { led: "", text: t("สร้างไว้ ยังไม่เคยเริ่ม", "Created, never started") };
    case "removing":
      return { led: "busy", text: t("กำลังถูกลบ", "Being removed") };
    default: {
      const failed = exitCode !== 0 || outOfMemory || state === "dead";
      const seconds = secondsSince(container.finishedAt, now);
      const ago = seconds === null ? "" : formatDuration(seconds, t);
      const text = failed
        ? t(`หยุดทำงาน รหัส ${exitCode}`, `Stopped, code ${exitCode}`)
        : t("จบแล้ว รหัส 0", "Finished, code 0");
      return { led: failed ? "fail" : "", text: ago ? t(`${text} เมื่อ ${ago}ก่อน`, `${text}, ${ago} ago`) : text };
    }
  }
}

export function healthText(health: string | null, t: Text): string {
  if (health === "healthy") return t("ปกติ", "healthy");
  if (health === "unhealthy") return t("ตรวจสุขภาพไม่ผ่าน", "unhealthy");
  if (health === "starting") return t("กำลังตรวจสุขภาพ", "checking health");
  return "";
}

/** `8080 → 3000`, and only the number inside when the port isn't open to the outside. */
export function portTexts({ ports }: Container): string[] {
  const texts = ports.map(({ container, host }) => {
    const inside = container.replace(/\/tcp$/, "");
    if (host === null) return inside;
    return `${host.replace(/^(0\.0\.0\.0|\[?::\]?):/, "")} → ${inside}`;
  });
  return [...new Set(texts)];
}

/** Compose projects by name, then the containers outside any project. */
export function byProject(containers: Container[]): { project: string; files: string; containers: Container[] }[] {
  const groups = new Map<string, Container[]>();
  for (const container of containers) {
    const group = groups.get(container.composeProject);
    if (group) group.push(container);
    else groups.set(container.composeProject, [container]);
  }
  return [...groups]
    .sort(([a], [b]) => (a === "" ? 1 : b === "" ? -1 : a.localeCompare(b)))
    .map(([project, members]) => ({
      project,
      files: members[0]!.composeFiles,
      containers: members.sort((a, b) => a.name.localeCompare(b.name)),
    }));
}

/** Docker starts each line with its time in UTC. */
export function logLines(text: string): { time: string; text: string }[] {
  const lines = text.replace(/\n$/, "").split("\n");
  return lines.flatMap((line) => {
    if (!line) return [];
    const [, time, rest] = /^(\d{4}-\d\d-\d\dT\S+) ?(.*)$/.exec(line) ?? [];
    const at = time ? new Date(time) : null;
    // Colours and cursor moves mean nothing here.
    const clean = (value: string) => value.replace(/\x1b\[[\d;?]*[A-Za-z]|[\x00-\x08\x0b-\x1f]/g, "");
    if (!at || Number.isNaN(at.getTime())) return [{ time: "", text: clean(line) }];
    return [{ time: at.toTimeString().slice(0, 8), text: clean(rest ?? "") }];
  });
}
