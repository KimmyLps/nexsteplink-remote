import { Terminal } from "@xterm/xterm";
import { expect, it } from "vitest";
import { beforeErasing, decorationsOf, release } from "./decorations";

/** The lines that `sequence` drops from a terminal with ten lines above its five rows. */
async function erased(sequence: string): Promise<number[]> {
  const terminal = new Terminal({ rows: 5, cols: 20, allowProposedApi: true });
  const write = (data: string) => new Promise<void>((done) => terminal.write(data, done));
  await write(Array.from({ length: 15 }, (_, line) => `${line}`).join("\r\n"));
  const { baseY, cursorY } = terminal.buffer.active;
  const lines = Array.from({ length: baseY + terminal.rows }, (_, line) => {
    const marker = terminal.registerMarker(line - baseY - cursorY);
    return { line, marker };
  });
  const told: number[] = [];
  beforeErasing(terminal, (first, last) => {
    for (const { line, marker } of lines) {
      if (marker.line >= first && marker.line <= last) told.push(line);
    }
  });
  await write(sequence);
  const dropped = lines.filter(({ marker }) => marker.isDisposed).map(({ line }) => line);
  expect(told).toEqual(dropped);
  return told;
}

it("tells which lines go before the terminal drops them", async () => {
  expect(await erased("\x1b[3A\x1b[J")).toEqual([12, 13, 14]);
  expect(await erased("\x1b[2A\x1b[1J")).toEqual([10, 11]);
  expect(await erased("\x1b[2J")).toEqual([10, 11, 12, 13, 14]);
  expect(await erased("\x1b[3J")).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8, 9]);
  expect(await erased("\x1b[3A\x1b[2M")).toEqual([11, 12]);
  expect(await erased("\x1b[K")).toEqual([]);
});

it("leaves only live decorations, in the order of their lines", async () => {
  const terminal = new Terminal({ rows: 9, cols: 20, allowProposedApi: true });
  await new Promise<void>((done) => terminal.write("\r\n".repeat(8), done));
  const lines = Array.from({ length: 9 }, (_, line) =>
    Array.from({ length: 4 }, (_, x) => {
      const marker = terminal.registerMarker(line - 8);
      return { marker, decoration: terminal.registerDecoration({ marker, x }) };
    }),
  );
  for (const line of [3, 8, 0, 4]) {
    // From the middle, as when a suggestion stands beside the parts of a command.
    const [a, b, c, d] = lines[line]!;
    const gone = [b!, c!, a!, d!];
    release(terminal, gone.map(({ decoration }) => decoration), gone.map(({ marker }) => marker));
  }
  const left = [1, 1, 1, 1, 2, 2, 2, 2, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7, 7];
  expect(decorationsOf(terminal).map(({ marker }) => marker.line)).toEqual(left);
});
