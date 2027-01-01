// Brings a screen up to date after its connection was gone, in place, so that what it showed keeps its
// colours and marks. The server sends the whole text again; the part both sides know is found first.
import type { Terminal } from "@xterm/xterm";
import type { Snapshot } from "../ipc/bindings/Snapshot";

/** How many lines above the screen have to agree. */
const KNOWN_LINES = 40;
const STYLES = /\x1b\[[\d;:]*m|\x1b\]8;[^\x07\x1b]*(?:\x07|\x1b\\)|[\x0e\x0f]/g;

export function plain(line: string): string {
  return line.replace(STYLES, "").trimEnd();
}

/**
 * Which of `lines` is the first on the screen. `above` are the lines right before the screen and `screen` those
 * on it, as they were. `begins` says that nothing came before `above`.
 */
export function findPlace(lines: string[], above: string[], screen: string[], begins: boolean): number | null {
  const known = above.slice(-KNOWN_LINES);
  if (!known.length) return begins ? 0 : null;
  const fits = (at: number) => known.every((line, index) => lines[at - known.length + index] === line);
  let best: { at: number; same: number } | null = null;
  for (let at = lines.length; at >= known.length; at--) {
    if (!fits(at)) continue;
    let same = 0;
    while (same < screen.length && lines[at + same] === screen[same]) same++;
    // Text that repeats fits in more than one place.
    if (!best || same > best.same) best = { at, same };
  }
  return best?.at ?? null;
}

interface Known {
  /** The row of the screen where writing starts. */
  row: number;
  above: string[];
  screen: string[];
  begins: boolean;
}

/** The lines around the top of the screen, with those that wrapped joined. */
function known(terminal: Terminal): Known {
  const buffer = terminal.buffer.normal;
  const textOf = (line: number) => {
    let text = "";
    for (let next = line; next === line || buffer.getLine(next)?.isWrapped; next++) {
      const row = buffer.getLine(next);
      if (!row) break;
      text += row.translateToString(!buffer.getLine(next + 1)?.isWrapped);
    }
    return text.trimEnd();
  };
  let top = buffer.baseY;
  // A line that began above the screen can't be written again from its start.
  while (buffer.getLine(top)?.isWrapped) top++;
  const above: string[] = [];
  let line = top - 1;
  for (; line >= 0 && above.length < KNOWN_LINES; line--) {
    if (!buffer.getLine(line)?.isWrapped) above.unshift(textOf(line));
  }
  const screen: string[] = [];
  for (let next = top; next <= buffer.baseY + buffer.cursorY; next++) {
    if (!buffer.getLine(next)?.isWrapped) screen.push(textOf(next));
  }
  return { row: top - buffer.baseY, above, screen, begins: line < 0 };
}

export interface Resync {
  data: string;
  /** How many whole lines after the start of writing are as they were. Missing when all was written anew. */
  same: number | null;
  row: number;
}

/** What to write so that the screen shows the snapshot. */
export function resync(terminal: Terminal, { text, drawn, behind, state }: Snapshot, isFresh: boolean): Resync {
  const { rows, cols } = terminal;
  const lines = text.split("\r\n");
  const start = `${terminal.buffer.active.type === "alternate" ? "\x1b[?1049l" : ""}\x1b[r\x1b[m\x1b[?7h`;
  const end = (drawn === null ? "" : `${behind}\x1b[?1049h\x1b[H\x1b[2J${drawn}`) + state;
  if (isFresh) {
    // What the pane showed before moves up, and out of the way.
    const used = terminal.buffer.normal.cursorY + 1;
    const isEmpty = terminal.buffer.normal.length <= rows && used === 1 && !terminal.buffer.normal.getLine(0)?.translateToString(true);
    const away = isEmpty ? "" : `\x1b[${rows};1H${"\n".repeat(used)}`;
    return { data: `${start}${away}\x1b[H${lines.join("\r\n")}${end}`, same: null, row: 0 };
  }
  const { row, above, screen, begins } = known(terminal);
  const plainLines = lines.map(plain);
  const at = findPlace(plainLines, above, screen, begins);
  // The rest has to fill the screen, or the server's rows wouldn't be the rows here.
  const height = plainLines.slice(at ?? 0).reduce((sum, line) => sum + Math.max(1, Math.ceil(line.length / cols)), row);
  if (at === null || height < rows) return { data: `${start}\x1b[H\x1b[2J\x1b[3J${lines.join("\r\n")}${end}`, same: null, row: 0 };
  let same = 0;
  while (same < screen.length && plainLines[at + same] === screen[same]) same++;
  // Clearing line by line keeps the marks on them.
  const clear = Array.from({ length: rows - row }, (_, index) => `\x1b[${row + index + 1};1H\x1b[2K`).join("");
  return { data: `${start}${clear}\x1b[${row + 1};1H${lines.slice(at).join("\r\n")}${end}`, same, row };
}
