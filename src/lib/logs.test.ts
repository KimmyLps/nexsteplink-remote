import { describe, expect, it } from "vitest";
import type { LogPlace } from "../ipc/bindings/LogPlace";
import { colorsFor, LOG_COLORS, logParts, placeKey, requestId, searchMarks } from "./logs";

const file = (path: string): LogPlace => ({ kind: "file", serverId: "s", path });
const looks = (text: string, query: string) => logParts(text, searchMarks(query)).map(({ text, look }) => [text, look]);

describe("logs", () => {
  it("marks words and patterns, and never what was left out", () => {
    expect(looks("pay Failed (1)", "failed -pay")).toEqual([["pay ", ""], ["Failed", "hit"], [" (1)", ""]]);
    expect(looks("answer 502 now", "/5\\d\\d/")).toEqual([["answer ", ""], ["502", "hit"], [" now", ""]]);
    expect(looks("a(b", "a(")).toEqual([["a(", "hit"], ["b", ""]]);
    expect(searchMarks("/(/")).toBeNull();
    expect(looks("abc", "/x*/")).toEqual([["abc", ""]]);
  });

  it("offers requests to follow", () => {
    const parts = looks("POST /pay req=7f3a21 took 2s", "took");
    expect(parts).toEqual([["POST /pay ", ""], ["req=7f3a21", "request"], [" ", ""], ["took", "hit"], [" 2s", ""]]);
    expect(requestId("req=7f3a21")).toBe("7f3a21");
    expect(requestId('request_id: "ab-12')).toBe("ab-12");
  });

  it("keeps the colour of a source while others come and go", () => {
    const first = colorsFor([file("/a"), file("/b")], {});
    const second = colorsFor([file("/b"), file("/c")], first);
    expect(second[placeKey(file("/b"))]).toBe(LOG_COLORS[1]);
    expect(second[placeKey(file("/c"))]).toBe(LOG_COLORS[0]);
  });
});
