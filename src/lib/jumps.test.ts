import { describe, expect, it } from "vitest";
import { jumpChoices, wayTo } from "./jumps";
import { parseSshCommand } from "./ssh-command";

const servers = [
  { id: "app", jumpServerId: "inner" },
  { id: "inner", jumpServerId: "gate" },
  { id: "gate", jumpServerId: null },
  { id: "other", jumpServerId: null },
];
const ids = (list: { id: string }[]) => list.map(({ id }) => id);

describe("jump servers", () => {
  it("lists the way from this computer to the server", () => {
    expect(ids(wayTo(servers, "app"))).toEqual(["gate", "inner", "app"]);
    expect(ids(wayTo(servers, "gate"))).toEqual(["gate"]);
    expect(wayTo(servers, null)).toEqual([]);
  });

  it("ends when saved servers form a circle", () => {
    expect(ids(wayTo([{ id: "a", jumpServerId: "b" }, { id: "b", jumpServerId: "a" }], "a"))).toEqual(["b", "a"]);
  });

  it("offers only servers that are not behind this one", () => {
    expect(ids(jumpChoices(servers, "inner"))).toEqual(["gate", "other"]);
    expect(jumpChoices(servers, null)).toHaveLength(4);
  });

  it("reads the last jump server from an ssh command", () => {
    expect(parseSshCommand("ssh -J a,kim@gate:22 deploy@10.0.0.5")).toMatchObject({ host: "10.0.0.5", jump: "gate" });
    expect(parseSshCommand("ssh -Jgate 10.0.0.5")?.jump).toBe("gate");
    expect(parseSshCommand("ssh 10.0.0.5")?.jump).toBeUndefined();
  });
});
