import { describe, expect, it } from "vitest";
import { aroundChanges, colorLine, countChanges, diffLines } from "./diff";

const texts = (before: string, after: string) =>
  diffLines(before, after).map(({ kind, text }) => ({ same: " ", added: "+", removed: "-" })[kind] + text);

describe("comparing two texts", () => {
  it("finds the fewest changed lines", () => {
    expect(texts("a\nb\nc\nd", "a\nx\nc\nd\ne")).toEqual([" a", "-b", "+x", " c", " d", "+e"]);
    expect(texts("a", "a")).toEqual([" a"]);
    expect(texts("", "a\nb")).toEqual(["-", "+a", "+b"]);
  });

  it("gives back both texts, whatever changed", () => {
    let seed = 7;
    const next = (limit: number) => (seed = (seed * 48271) % 2147483647) % limit;
    for (let turn = 0; turn < 200; turn++) {
      const text = () => Array.from({ length: next(12) }, () => "abcd"[next(4)]).join("\n");
      const [before, after] = [text(), text()];
      const lines = diffLines(before, after);
      const side = (kind: string) => lines.filter((line) => line.kind !== kind);
      expect(side("added").map(({ text }) => text).join("\n")).toBe(before);
      expect(side("removed").map(({ text }) => text).join("\n")).toBe(after);
      expect(side("added").map(({ old }) => old)).toEqual(before.split("\n").map((_, index) => index + 1));
      expect(side("removed").map(({ now }) => now)).toEqual(after.split("\n").map((_, index) => index + 1));
    }
  });

  it("keeps the middle of a long file when both ends change", () => {
    const middle = Array.from({ length: 30_000 }, (_, index) => `line ${index}`).join("\n");
    const lines = diffLines(`a\n${middle}\nb`, `x\n${middle}\ny`);
    expect(countChanges(lines)).toEqual({ added: 2, removed: 2 });
    expect(aroundChanges(lines)).toContain(29_996);
  });

  it("colours a line without changing it", () => {
    const line = `  server_name "a b" $host 80; # no`;
    const tokens = colorLine(line);
    expect(tokens.map(([, text]) => text).join("")).toBe(line);
    expect(tokens).toContainEqual(["b", "server_name"]);
    expect(tokens).toContainEqual(["m", "$host"]);
  });
});
