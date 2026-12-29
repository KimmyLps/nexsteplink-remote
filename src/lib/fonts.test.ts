import { expect, it } from "vitest";
import { codeFont } from "./fonts";

it("puts the chosen font first and Thai after the monospaced fonts", () => {
  expect(codeFont("Fira Code")).toMatch(/^"Fira Code Variable", "JetBrains Mono Variable", .*"IBM Plex Sans Thai", "Symbols Nerd Font Mono", monospace$/);
  expect(codeFont("JetBrains Mono").match(/JetBrains/g)).toHaveLength(1);
});

it("falls back to the default when an installed font is gone", () => {
  expect(codeFont("Consolas")).toMatch(/^"Consolas", "JetBrains Mono Variable"/);
});
