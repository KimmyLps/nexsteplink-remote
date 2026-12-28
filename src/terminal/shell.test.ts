import { expect, test } from "vitest";
import { splitCommand } from "./shell";

const kinds = (source: string) =>
  splitCommand(source)
    .filter(({ text }) => text.trim())
    .map(({ kind, text }) => `${kind}:${text}`);

test("each part gets its kind", () => {
  expect(kinds('sudo ls -la "/my dir" | grep $USER > /tmp/x')).toEqual([
    "danger:sudo",
    "command:ls",
    "flag:-la",
    'text:"/my dir"',
    "operator:|",
    "command:grep",
    "text:$USER",
    "operator:>",
    "path:/tmp/x",
  ]);
  expect(kinds("PORT=80 /bin/rm -rf ~ && cd ..")).toEqual([
    "text:PORT=80",
    "danger:/bin/rm",
    "flag:-rf",
    "path:~",
    "operator:&&",
    "command:cd",
    "path:..",
  ]);
});

test("nothing is lost, also from unfinished lines", () => {
  for (const source of ["", "  ls ", 'echo "half', "a\\ b $", "echo 'สวัสดี' ${x", "x=$(date) && `y`", "back\\"]) {
    expect(splitCommand(source).map(({ text }) => text).join("")).toBe(source);
  }
});
