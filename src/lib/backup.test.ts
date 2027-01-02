import { describe, expect, it } from "vitest";
import type { BackupTodo } from "../ipc/bindings/BackupTodo";
import { isStrongPassphrase, passphraseStrength, todoLines } from "./backup";

const english = (_: string, text: string) => text;
const NOTHING: BackupTodo = { keys: [], passwords: [], tokens: [], chats: [], reviews: [], folders: [], commands: [], skipped: [], hosts: [], vpns: [], withoutVpn: [] };

describe("backup", () => {
  it("wants a long passphrase that isn't too simple", () => {
    expect(["Sh0rt!", "aaaaaaaaaaaa"].map(isStrongPassphrase)).toEqual([false, false]);
    expect(["correct horse battery", "แมวดำนอนบนหลังคาบ้าน", "tuesday-2041"].map(isStrongPassphrase)).toEqual([true, true, true]);
    expect(passphraseStrength("")).toBe(0);
  });

  it("names what is left to do, and stays short", () => {
    expect(todoLines(NOTHING, english)).toEqual([]);
    const [line, ...rest] = todoLines({ ...NOTHING, passwords: ["a", "b", "c", "d", "e", "f"] }, english);
    expect(line).toContain("a, b, c, d and 2 more");
    expect(rest).toEqual([]);
  });
});
