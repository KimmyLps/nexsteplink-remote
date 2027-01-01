import { describe, expect, it } from "vitest";
import { findPlace, plain } from "./resync";

describe("findPlace", () => {
  it("starts at the top when nothing came before", () => {
    expect(findPlace(["$ make", "ok", "$"], [], ["$ make"], true)).toBe(0);
    expect(findPlace(["$ make"], [], ["$ make"], false)).toBeNull();
  });

  it("finds the lines above the screen, also when older ones are gone", () => {
    const lines = ["b", "c", "d", "e", "f"];
    expect(findPlace(lines, ["b", "c"], ["d"], false)).toBe(2);
    expect(findPlace(lines, ["a", "b"], ["c"], false)).toBeNull();
  });

  it("prefers the place where the screen fits too", () => {
    const lines = ["x", "x", "x", "x", "done", "more"];
    expect(findPlace(lines, ["x", "x"], ["x", "x", "done"], false)).toBe(2);
    expect(findPlace(lines, ["x", "x"], ["x", "done"], false)).toBe(3);
  });
});

it("compares lines without their colours", () => {
  expect(plain("\x1b[1;31mred\x1b[39m \x1b]8;;https://example.com\x1b\\link\x1b]8;;\x1b\\  ")).toBe("red link");
});
