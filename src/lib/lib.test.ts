import { describe, expect, it } from "vitest";
import { summarise } from "./activity";
import { formatSize } from "./format";
import { groupPath, groupRows, groupTree, isWithin, NO_GROUP } from "./groups";
import { folderFromReport, joinPath, parentPath } from "./paths";
import { fillVariables, isMissingValues, variablesIn } from "./snippets";
import { parseSshCommand } from "./ssh-command";
import { nextTagColor, TAG_COLORS, tagState } from "./tags";
import type { ServerGroup } from "../ipc/bindings/ServerGroup";
import type { ServerView } from "../ipc/bindings/ServerView";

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

describe("groups", () => {
  const group = (id: string, parentId: string | null): ServerGroup => ({ id, name: id, parentId, sortOrder: 0 });
  const groups = [group("shop", null), group("db", "shop"), group("web", "shop"), group("shared", null)];
  const server = (id: string, groupId: string | null) => ({ id, groupId, tagIds: [] as string[] }) as unknown as ServerView;
  const servers = [server("a", "web"), server("b", null), server("c", "shop")];
  const rows = (collapsed: string[], show = { emptyGroups: true, ungrouped: false }) =>
    groupRows(groups, servers, new Set(collapsed), show).map((row) =>
      row.kind === "server" ? `${row.depth}:${row.server.id}` : `${row.depth}:${row.group?.id ?? "-"}(${row.servers.length})`,
    );

  it("nest, with subgroups before servers and ungrouped servers last", () => {
    expect(rows([])).toEqual(["0:shop(2)", "1:db(0)", "1:web(1)", "2:a", "1:c", "0:shared(0)", "0:-(1)", "1:b"]);
    expect(rows(["shop", NO_GROUP])).toEqual(["0:shop(2)", "0:shared(0)", "0:-(1)"]);
    expect(rows([], { emptyGroups: false, ungrouped: false })).not.toContain("1:db(0)");
  });

  it("know their path and what is inside them", () => {
    expect(groupPath(groups, "db")).toBe("shop / db");
    expect(groupPath(groups, null)).toBe("");
    expect(isWithin(groups, "db", "shop")).toBe(true);
    expect(isWithin(groups, "shop", "db")).toBe(false);
    expect(groupTree(groups, "shop").map(({ group }) => group.id)).toEqual(["shared"]);
  });
});

it("summarises a tag over several servers and picks unused colours", () => {
  const tagged = { tagIds: ["t"] };
  const plain = { tagIds: [] };
  expect([tagState([tagged], "t"), tagState([tagged, plain], "t"), tagState([plain], "t")]).toEqual(["all", "some", "none"]);
  const colors = TAG_COLORS.map(([, , color]) => color);
  const tags = colors.map((color) => ({ id: color, name: color, color }));
  expect(nextTagColor(tags.slice(1))).toBe(colors[0]);
  expect(nextTagColor(tags)).toBe(colors[0]);
});
