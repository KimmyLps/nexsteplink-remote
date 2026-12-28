import { expect, test } from "vitest";
import type { Container } from "../ipc/bindings/Container";
import type { MonitorSnapshot } from "../ipc/bindings/MonitorSnapshot";
import {
  addSample,
  byDisk,
  byProject,
  chartLines,
  chartTop,
  containerStatus,
  formatDuration,
  fullness,
  HISTORY_MS,
  logLines,
  portTexts,
  traffic,
} from "./machine";

const english = (_thai: string, text: string) => text;
const mount = (device: string, used = 1, available = 1) => ({ path: "/", device, total: used + available, used, available });
const container = (change: Partial<Container>): Container => ({
  id: "1",
  name: "web",
  image: "nginx",
  imageId: "i",
  state: "running",
  health: null,
  exitCode: 0,
  outOfMemory: false,
  createdAt: "2026-01-01T00:00:00Z",
  startedAt: "2026-01-01T00:00:00Z",
  finishedAt: "0001-01-01T00:00:00Z",
  restartCount: 0,
  restartPolicy: "no",
  ports: [],
  mounts: [],
  networks: [],
  environment: [],
  composeProject: "",
  composeService: "",
  composeFiles: "",
  ...change,
});

test("readings older than an hour are dropped", () => {
  const snapshot = { cpu: null, memory: null, load: null, disks: [], networks: [] } as unknown as MonitorSnapshot;
  let samples = addSample([], snapshot, 0);
  samples = addSample(samples, snapshot, 1000);
  samples = addSample(samples, snapshot, HISTORY_MS + 500);
  expect(samples.map((sample) => sample.at)).toEqual([1000, HISTORY_MS + 500]);
});

test("traffic is unknown until rates exist", () => {
  const card = { name: "eth0", received: null, sent: null, receivedTotal: 5, sentTotal: 5 };
  expect(traffic([card])).toBeNull();
  expect(traffic([{ ...card, received: 3, sent: 4 }, { ...card, received: 1, sent: 1 }])).toEqual({ down: 4, up: 5 });
});

test("a disk is as full as df says", () => {
  expect(fullness(mount("/dev/sda1", 85, 15))).toBe(85);
  expect(fullness(mount("/dev/sda1", 851, 149))).toBe(86);
  expect(fullness(mount("/dev/sda1", 0, 0))).toBe(0);
});

test("file systems are listed under their own disk", () => {
  const disk = (name: string) => ({ name, read: 0, write: 0 });
  const [sda, nvme, nvme1] = [disk("sda"), disk("nvme0n1"), disk("nvme0n10")];
  const mounts = [mount("/dev/sda2"), mount("/dev/nvme0n1p1"), mount("/dev/nvme0n10p1"), mount("/dev/mapper/data")];
  expect(byDisk([sda, nvme, nvme1], mounts)).toEqual([
    { disk: sda, mounts: [mounts[0]] },
    { disk: nvme, mounts: [mounts[1]] },
    { disk: nvme1, mounts: [mounts[2]] },
    { disk: null, mounts: [mounts[3]] },
  ]);
});

test("the top of a chart is a round number above every value", () => {
  expect(chartTop([])).toBe(1024);
  expect(chartTop([null, 3000])).toBe(5 * 1024);
  expect(chartTop([600 * 1024])).toBe(1024 * 1024);
});

test("a chart breaks where readings are missing", () => {
  const points = [0, 0.1, 0.5, 0.6].map((x) => ({ x, value: 100 }));
  expect(chartLines(points, 100, 0.2).line.match(/M/g)).toHaveLength(2);
  expect(chartLines([points[0]!, { x: 0.05, value: null }, points[1]!], 100, 0.2).line.match(/M/g)).toHaveLength(2);
  expect(chartLines([], 100, 1)).toEqual({ line: "", area: "" });
});

test("durations use one unit, rounded down", () => {
  expect(formatDuration(59, english)).toBe("59 seconds");
  expect(formatDuration(119, english)).toBe("1 minute");
  expect(formatDuration(41 * 86400, english)).toBe("41 days");
  expect(formatDuration(70 * 86400, english)).toBe("2 months");
});

test("a container's light says whether it needs a look", () => {
  const now = Date.parse("2026-01-01T02:00:00Z");
  const show = (change: Partial<Container>) => containerStatus(container(change), now, english);
  expect(show({})).toEqual({ led: "ready", text: "Up 2 hours" });
  expect(show({ health: "unhealthy" }).led).toBe("ask");
  expect(show({ state: "exited", finishedAt: "2026-01-01T01:00:00Z" })).toEqual({
    led: "",
    text: "Finished, code 0, 1 hour ago",
  });
  expect(show({ state: "exited", exitCode: 137 })).toEqual({ led: "fail", text: "Stopped, code 137" });
});

test("ports show where they are open", () => {
  const ports = [
    { container: "80/tcp", host: "0.0.0.0:8080" },
    { container: "80/tcp", host: "[::]:8080" },
    { container: "5432/tcp", host: "127.0.0.1:5432" },
    { container: "53/udp", host: null },
  ];
  expect(portTexts(container({ ports }))).toEqual(["8080 → 80", "127.0.0.1:5432 → 5432", "53/udp"]);
});

test("Compose projects come first, by name", () => {
  const names = [
    container({ name: "solo" }),
    container({ name: "web", composeProject: "shop" }),
    container({ name: "db", composeProject: "shop" }),
    container({ name: "api", composeProject: "blog" }),
  ];
  expect(byProject(names).map(({ project, containers }) => [project, containers.map((one) => one.name)])).toEqual([
    ["blog", ["api"]],
    ["shop", ["db", "web"]],
    ["", ["solo"]],
  ]);
});

test("log lines lose Docker's time and terminal codes", () => {
  const lines = logLines("2026-01-01T00:00:00.123456789Z \x1b[32mready\x1b[0m\nplain\n");
  expect(lines.map((line) => line.text)).toEqual(["ready", "plain"]);
  expect(lines[0]!.time).toMatch(/^\d\d:\d\d:\d\d$/);
  expect(lines[1]!.time).toBe("");
});
