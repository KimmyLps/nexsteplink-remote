import { describe, expect, it } from "vitest";
import { duration, sharedNetwork, vpnTo } from "./vpns";

const english = (_: string, text: string) => text;

describe("vpns", () => {
  it("goes by the VPN of the first machine on the way", () => {
    const servers = [
      { id: "gate", jumpServerId: null, vpnId: "office" },
      { id: "app", jumpServerId: "gate", vpnId: "old" },
      { id: "web", jumpServerId: null, vpnId: null },
    ];
    expect(["gate", "app", "web", "gone", null].map((id) => vpnTo(servers, id))).toEqual(["office", "office", null, null, null]);
  });

  it("finds a range that two VPNs share, unless it is everything", () => {
    const a = { name: "A", networks: ["0.0.0.0/0", "10.20.0.0/16"] };
    expect(sharedNetwork([a, { name: "B", networks: ["0.0.0.0/0"] }])).toBeNull();
    expect(sharedNetwork([a, { name: "C", networks: ["10.20.0.0/16"] }])).toEqual({ network: "10.20.0.0/16", names: ["A", "C"] });
  });

  it("tells how long in the largest units that fit", () => {
    expect([12_000, 180_000, 5_040_000].map((ms) => duration(ms, english))).toEqual(["12 s", "3 min", "1 h 24 min"]);
  });
});
