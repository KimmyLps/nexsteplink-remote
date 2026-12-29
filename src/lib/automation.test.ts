import { describe, expect, it } from "vitest";
import type { SyncRow } from "../ipc/bindings/SyncRow";
import type { Tunnel } from "../ipc/bindings/Tunnel";
import { namedEnvironment } from "./import";
import { choiceOf, syncFiles } from "./sync";
import { freePort, parsePort, routeText } from "./tunnels";

const tunnel = (id: string, listenPort: number, kind: Tunnel["kind"] = "local"): Tunnel => ({
  id,
  serverId: "s",
  name: id,
  kind,
  listenPort,
  target: kind === "socks" ? null : { host: "localhost", port: 5432 },
  startWithApp: false,
});

describe("tunnels", () => {
  it("offers a port that no other tunnel here listens on", () => {
    const saved = [tunnel("a", 5433), tunnel("b", 5434, "socks"), tunnel("c", 5435, "remote")];
    expect(freePort(saved, 5433, null)).toBe(5435);
    expect(freePort(saved, 5433, "a")).toBe(5433);
  });

  it("reads ports and writes routes", () => {
    expect(["1", " 65535 ", "0", "65536", "80a", ""].map(parsePort)).toEqual([1, 65535, null, null, null, null]);
    expect(routeText(tunnel("a", 5433), "web")).toBe("localhost:5433 → localhost:5432");
    expect(routeText(tunnel("a", 8080, "remote"), "web")).toBe("web:8080 → localhost:5432");
    expect(routeText(tunnel("a", 1080, "socks"), "web")).toBe("SOCKS localhost:1080");
  });
});

describe("folder sync", () => {
  const file = { size: 1, modifiedAt: 0 };
  const rows: SyncRow[] = [
    { path: "here", local: file, remote: null, newer: null },
    { path: "there", local: null, remote: file, newer: null },
    { path: "mine", local: file, remote: file, newer: "local" },
    { path: "theirs", local: file, remote: file, newer: "remote" },
  ];

  it("never ticks a newer copy at the destination or a file to delete by itself", () => {
    expect(choiceOf(syncFiles(rows, "upload", {}, false))).toEqual({ copy: ["here", "mine"], delete: [] });
    expect(choiceOf(syncFiles(rows, "download", {}, false))).toEqual({ copy: ["there", "theirs"], delete: [] });
  });

  it("deletes only ticked files, and only when that is on", () => {
    expect(choiceOf(syncFiles(rows, "upload", { there: true }, false)).delete).toEqual([]);
    expect(choiceOf(syncFiles(rows, "upload", {}, true)).delete).toEqual(["there"]);
    expect(choiceOf(syncFiles(rows, "upload", { there: false, theirs: true }, true))).toEqual({
      copy: ["here", "mine", "theirs"],
      delete: [],
    });
  });
});

describe("imported servers", () => {
  it("takes an environment only from a clear name", () => {
    expect(namedEnvironment(["prod-web-03"])).toBe("production");
    expect(namedEnvironment(["app", "UAT"])).toBe("staging");
    expect(namedEnvironment(["product-api", "device-1"])).toBeNull();
    expect(namedEnvironment(["dev-to-prod"])).toBeNull();
  });
});
