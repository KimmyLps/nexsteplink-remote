import { describe, expect, it } from "vitest";
import { summarise } from "./activity";
import { formatSize } from "./format";
import { folderFromReport, joinPath, parentPath } from "./paths";
import { fillVariables, isMissingValues, variablesIn } from "./snippets";
import { parseSshCommand } from "./ssh-command";

describe("parseSshCommand", () => {
  it.each([
    ["ssh deploy@10.20.0.31 -p 2222", { host: "10.20.0.31", user: "deploy", port: "2222", usesKey: false }],
    ["ssh -i ~/.ssh/id -p2222 -l kim web", { host: "web", user: "kim", port: "2222", usesKey: true }],
    ["ssh -o StrictHostKeyChecking=no a@b.c", { host: "b.c", user: "a", port: undefined, usesKey: false }],
    ["ssh -L 80:localhost:80 a@b.c", { host: "b.c", user: "a", port: undefined, usesKey: false }],
    ["root@[2001:db8::1]:22", { host: "[2001:db8::1]", user: "root", port: "22", usesKey: false }],
    ["ssh://a@b.c:2200/", { host: "b.c", user: "a", port: "2200", usesKey: false }],
  ])("reads %s", (text, expected) => expect(parseSshCommand(text)).toEqual(expected));

  it("ignores text without a host", () => expect(parseSshCommand("  ")).toBeNull());
});

it("fills snippet variables and leaves shell variables alone", () => {
  const command = "tail -n ${lines} ${path} $HOME ${path}";
  expect(variablesIn(command)).toEqual(["lines", "path"]);
  expect(isMissingValues(command, { lines: "5" })).toBe(true);
  expect(fillVariables(command, { lines: "5", path: "$&" })).toBe("tail -n 5 $& $HOME $&");
});

it("handles remote paths", () => {
  expect(joinPath("/", "etc")).toBe("/etc");
  expect(parentPath("/etc")).toBe("/");
  expect(folderFromReport("file://web-01/var/%E0%B8%81")).toBe("/var/ก");
  expect(folderFromReport("file://web-01/a%0Ab")).toBeNull();
  expect(folderFromReport("/etc")).toBeNull();
});

it("formats sizes", () => {
  expect([0, 1023, 1536, 200 * 1024 ** 2].map(formatSize)).toEqual(["0 B", "1023 B", "1.5 KB", "200 MB"]);
});

it("summarises activity by local day", () => {
  const now = new Date(2026, 11, 28, 1);
  const at = (day: number, hour: number) => new Date(2026, 11, day, hour).getTime();
  const summary = summarise(
    [
      { serverId: "a", startedAt: at(28, 0), latencyMs: 20, failed: false },
      { serverId: "a", startedAt: at(27, 23), latencyMs: null, failed: true },
      { serverId: "a", startedAt: at(27, 1), latencyMs: 10, failed: false },
    ],
    now,
  ).get("a")!;
  expect(summary.days.slice(-2)).toEqual([
    { connected: 1, failed: 1 },
    { connected: 1, failed: 0 },
  ]);
  expect(summary).toMatchObject({ connected: 2, failed: 1, latencies: [10, 20], last: at(28, 0) });
});
