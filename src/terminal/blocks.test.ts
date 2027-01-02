import { Terminal } from "@xterm/xterm";
import { describe, expect, it, vi } from "vitest";
import { Blocks, type BlockOptions } from "./blocks";

/** A prompt of two lines that only the shell's report tells about, as Oh My Posh draws it. */
const RICH = "\x1b]133;A\x07\x1b[41m User \x1b[42m Downloads \x1b[m\r\n❯ ";
const PLAIN = "kim@web:~$ ";

function open() {
  const terminal = new Terminal({ rows: 12, cols: 40, allowProposedApi: true });
  const colors = new Proxy({}, { get: () => "#102030" }) as BlockOptions["colors"];
  const labels = { copy: "", insert: "", auto: "", autoDetail: "" };
  const options: BlockOptions = { style: "plain", colors, showTimes: true, showResults: true, colorCommands: false, labels };
  const blocks = new Blocks(terminal, options, { onPrompt: vi.fn(), onCopy: vi.fn(), onInsert: vi.fn() }, () => null);
  const write = (data: string) => new Promise<void>((done) => terminal.write(data, done));
  const run = async (command: string, output: string) => {
    terminal.input(command);
    await write(command);
    terminal.input("\r");
    await write(`\r\n${output}`);
  };
  /** The lines of the marked commands, and whether one waits to be typed. */
  const marks = () => {
    const all = (blocks as unknown as { blocks: { marker: { line: number }; status: string }[] }).blocks;
    return all.map(({ marker, status }) => `${marker.line} ${status}`);
  };
  return { terminal, blocks, write, run, marks };
}

/** Blanks every line without an erase sequence for the screen, as Windows does for `cls`. */
const BLANKED = `\x1b[H${"\x1b[K\r\n".repeat(11)}\x1b[K\x1b[H`;

describe.each([
  ["rich", RICH],
  ["plain", PLAIN],
])("clearing below a %s prompt", (_, prompt) => {
  const height = prompt === RICH ? 2 : 1;

  it.each([
    ["an erase sequence", "\x1b[H\x1b[2J\x1b[3J"],
    ["blank lines", BLANKED],
    ["a terminal reset", "\x1bc"],
  ])("with %s leaves no marks", async (_, cleared) => {
    const { write, run, marks } = open();
    await write(prompt);
    await run("ls", "a\r\nb\r\n");
    await write(prompt);
    await run("ls", "a\r\n");
    await write(prompt);
    expect(marks().map((mark) => mark.split(" ")[1])).toEqual(["done", "done", "prompt"]);
    await run("cls", "");
    await write(cleared + prompt);
    expect(marks()).toEqual(["0 prompt"]);
    // What runs after it is marked again.
    await run("ls", "a\r\n");
    await write(prompt);
    expect(marks()).toEqual(["0 done", `${height + 1} prompt`]);
  });

  it("as the first command leaves no marks", async () => {
    const { write, run, marks } = open();
    await write(prompt);
    await run("cls", BLANKED + prompt);
    expect(marks()).toEqual(["0 prompt"]);
  });

  it("with a key leaves no marks and still knows the prompt", async () => {
    for (const cleared of ["\x1b[H\x1b[2J", BLANKED]) {
      const { terminal, write, run, marks } = open();
      await write(prompt);
      await run("ls", "a\r\nb\r\n");
      await write(prompt);
      terminal.input("\f");
      // Drawn again without a word from the shell that it is a prompt.
      await write(cleared);
      await write(prompt.replace("\x1b]133;A\x07", ""));
      expect(marks()).toEqual(["0 prompt"]);
      await run("ls", "a\r\n");
      await write(prompt);
      expect(marks()).toEqual(["0 done", `${height + 1} prompt`]);
    }
  });
});

it("keeps marks when the report of a prompt comes before the screen is cleared", async () => {
  // Windows passes reports on at once, and what was drawn a little later.
  const { write, run, marks } = open();
  await write(RICH);
  await run("ls", "a\r\nb\r\n");
  await write(RICH);
  await run("cls", "");
  await write("\x1b]133;A\x07");
  await write(BLANKED + RICH.replace("\x1b]133;A\x07", ""));
  expect(marks()).toEqual(["0 prompt"]);
});

it("keeps marks when the screen is drawn again from the top", async () => {
  const { write, run, marks } = open();
  await write(RICH);
  await run("ls", "a\r\nb\r\n");
  await write(RICH);
  const before = marks();
  await write("\x1b[H\x1b[41m User ");
  await write("\x1b[42m Downloads \x1b[m\r\n❯ ls\r\na\r\nb\r\n\x1b[41m User \x1b[42m Downloads \x1b[m\r\n❯ ");
  expect(marks()).toEqual(before);
});

it("keeps the marks above when only a part is cleared", async () => {
  const { write, run, marks } = open();
  await write(RICH);
  await run("ls", "a\r\n");
  await write(RICH);
  await run("menu", "one\r\ntwo\r\n\x1b[2A\x1b[J");
  await write(RICH);
  expect(marks()).toEqual(["0 done", "3 done", "5 prompt"]);
});
