import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

it("ships the licence of every bundled font", () => {
  const { dependencies } = JSON.parse(readFileSync("package.json", "utf8"));
  const shipped = readFileSync("packaging/licenses/fonts.txt", "utf8");
  for (const name of Object.keys(dependencies).filter((name) => name.startsWith("@fontsource"))) {
    expect(shipped, name).toContain(readFileSync(`node_modules/${name}/LICENSE`, "utf8").trim());
  }
  expect(shipped).toContain("======== Symbols Nerd Font Mono ========");
});
