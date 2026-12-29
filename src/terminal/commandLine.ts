// Colours the command being typed and suggests the rest of it. It only reads the screen and draws on top:
// the shell is never asked for anything, and nothing is sent unless the user accepts a suggestion.
import type { IDecoration, IMarker, Terminal } from "@xterm/xterm";
import { beforeErasing, release } from "./decorations";
import { splitCommand, type Kind } from "./shell";

export interface CommandLineOptions {
  colors: Partial<Record<Kind, string>>;
  /** Whether to colour commands. */
  color: boolean;
  suggest: boolean;
}

/** What usually ends a shell prompt. */
const PROMPT = /[$#%❯➜]\s?$/;
/** psql writes `db=#`, and its lines aren't shell commands. */
const NOT_SHELL = /[=\-(*'"][#$]\s?$/;
/** A gap this wide before more text means the shell shows something at the right edge. */
const RIGHT_PROMPT_GAP = 8;
/** How many finished commands keep their colours. Each one costs a little on every redraw. */
const COLORED_LINES = 100;
const REMEMBERED = 500;
/** A click or arrow key, not something typed. */
const isTyped = (data: string) => data >= " " && data !== "\x7f";

/** Commands run while the app is open, by server. Never saved, because they can hold passwords. */
const past = new Map<string, string[]>();

function remember(owner: string, command: string): void {
  const commands = (past.get(owner) ?? []).filter((one) => one !== command);
  past.set(owner, [...commands, command].slice(-REMEMBERED));
}

export function forgetCommands(): void {
  past.clear();
}

interface Cell {
  x: number;
  y: number;
  width: number;
  text: string;
  /** The shell chose the look itself, such as for text that was just pasted. */
  isColored: boolean;
}

interface Run {
  marker: IMarker;
  decoration: IDecoration | undefined;
  x: number;
  width: number;
  kind: Kind;
}

export class CommandLine {
  /** Where the command starts, once the first key is pressed at a prompt. */
  private start: { marker: IMarker; x: number; prompt: string } | null = null;
  /** The last prompt seen. Finds the command again after the shell draws it somewhere else. */
  private prompt = "";
  private runs: Run[] = [];
  private finished: Run[][] = [];
  private painted = "";
  /** The key that ended the line. The line itself is read later, because its echo can still be on the way. */
  private ending: "enter" | "cancel" | null = null;
  /** Keys pressed before the next prompt was drawn. */
  private isAhead = false;
  private suggestion = "";
  private ghost: (Pick<Run, "marker" | "decoration"> & { at: string }) | null = null;
  /** What the line should read once everything typed has come back. */
  private expected: string | null = "";
  private shown = "";

  constructor(
    private readonly terminal: Terminal,
    /** Whose past commands to suggest. */
    private readonly owner: () => string,
    private options: CommandLineOptions,
  ) {
    terminal.onData((data) => this.typed(data));
    terminal.onWriteParsed(() => this.update());
    terminal.onResize(() => {
      this.painted = "";
      this.clearGhost();
    });
    beforeErasing(terminal, (first, last) => {
      const runs = [...this.finished.flat(), ...this.runs];
      this.erase(runs.filter(({ marker }) => marker.line >= first && marker.line <= last));
      this.painted = "";
      this.clearGhost();
    });
  }

  /** Takes the colours off for a moment, because rewrapped lines lose their markers. `configure` puts them back. */
  lift(): void {
    for (const run of [...this.finished.flat(), ...this.runs]) {
      run.decoration?.dispose();
      run.decoration = undefined;
    }
    this.clearGhost();
  }

  /** Applies changed settings or colours, also to finished lines. */
  configure(options: CommandLineOptions): void {
    this.options = options;
    if (!options.color) {
      this.erase(this.finished.flat());
      this.finished = [];
    }
    for (const run of [...this.finished.flat(), ...this.runs]) this.draw(run);
    this.painted = "";
    this.clearGhost();
    this.update();
  }

  /** Where the command being typed starts, or `null` before the first key. */
  get startsAt(): { line: number; x: number } | null {
    return this.start && { line: this.start.marker.line, x: this.start.x };
  }

  /** The line was sent without a key press, such as from a saved command. */
  entered(): void {
    if (!this.start) this.begin();
    this.end("enter");
  }

  /** Types the rest of the suggested command. Returns whether there was one. */
  accept(): boolean {
    // Until all typing is on the screen, the suggestion could belong to an older line.
    if (!this.suggestion || this.expected !== this.shown) return false;
    const { suggestion } = this;
    this.clearGhost();
    this.terminal.input(suggestion);
    return true;
  }

  private get isOn(): boolean {
    return this.options.color || this.options.suggest;
  }

  private typed(data: string): void {
    if (!this.isOn) return;
    if (data === "\r" || data === "\x03") return this.end(data === "\r" ? "enter" : "cancel");
    if (this.ending) this.isAhead = true;
    else if (this.start && !this.cells()) this.drop();
    if (!this.start) this.begin();
    if (this.expected !== null) this.expected = isTyped(data) ? this.expected + data : null;
  }

  private end(ending: "enter" | "cancel"): void {
    if (this.start) this.ending = ending;
    this.clearGhost();
  }

  /** At the first key, everything before the cursor is the prompt. */
  private begin(): void {
    const buffer = this.terminal.buffer.active;
    if (buffer.type !== "normal") return;
    const before = buffer.getLine(buffer.baseY + buffer.cursorY)?.translateToString(false, 0, buffer.cursorX) ?? "";
    let prompt = before;
    if (!PROMPT.test(before) || NOT_SHELL.test(before)) {
      if (!this.prompt || !before.startsWith(this.prompt)) return;
      prompt = this.prompt;
    }
    const marker = this.terminal.registerMarker(0);
    this.prompt = prompt;
    this.isAhead = false;
    this.start = { marker, x: prompt === before ? buffer.cursorX : this.columnAfter(prompt), prompt };
    this.shown = "";
    this.expected = prompt === before ? "" : null;
  }

  /** Wide characters take two columns. */
  private columnAfter(prompt: string): number {
    const buffer = this.terminal.buffer.active;
    const line = buffer.getLine(buffer.baseY + buffer.cursorY)!;
    let x = 0;
    while (x < buffer.cursorX && line.translateToString(false, 0, x) !== prompt) x++;
    return x;
  }

  /** The command's characters, or `null` when it is no longer where it started. */
  private cells(): { cells: Cell[]; lastRow: number; isAtEnd: boolean } | null {
    const buffer = this.terminal.buffer.active;
    const { start } = this;
    if (!start || buffer.type !== "normal" || start.marker.line < 0) return null;
    let y = start.marker.line;
    let line = buffer.getLine(y);
    if (line?.translateToString(false, 0, start.x) !== start.prompt) return null;
    const cells: Cell[] = [];
    let x = start.x;
    do {
      for (; x < this.terminal.cols; x++) {
        const cell = line.getCell(x);
        const width = cell?.getWidth();
        if (!cell || !width) continue;
        const isColored = !cell.isFgDefault() || cell.isInverse() !== 0;
        cells.push({ x, y, width, text: cell.getChars() || " ", isColored });
      }
      x = 0;
      line = buffer.getLine(++y);
    } while (line?.isWrapped);

    const cursorRow = buffer.baseY + buffer.cursorY;
    const found = cells.findIndex((cell) => cell.y === cursorRow && cell.x >= buffer.cursorX);
    const hasCursor = cursorRow >= start.marker.line && cursorRow < y;
    const cursor = !hasCursor ? 0 : found < 0 ? cells.length : found;
    let end = cursor;
    for (let index = cursor, gap = 0; index < cells.length && gap < RIGHT_PROMPT_GAP; index++) {
      if (cells[index]!.text === " ") gap++;
      else {
        gap = 0;
        end = index + 1;
      }
    }
    return { cells: cells.slice(0, end), lastRow: y - 1, isAtEnd: hasCursor && cursor === end };
  }

  private update(): void {
    if (!this.isOn) return;
    if (!this.start) return this.isAhead ? this.resume() : undefined;
    // A full-screen program is open. The line is still there when it closes.
    if (this.terminal.buffer.active.type !== "normal") return;
    const line = this.cells();
    if (!line) return this.drop();
    const buffer = this.terminal.buffer.active;
    const isLeft = buffer.baseY + buffer.cursorY > line.lastRow;
    const text = line.cells.map((cell) => cell.text).join("");
    this.paint(line.cells, text);
    if (!isLeft) {
      this.settle(text);
      if (!this.ending) this.suggest(line.cells, text, line.isAtEnd);
      return;
    }
    // A space in front asks shells not to remember the command either.
    const command = text.trimEnd();
    if (this.ending === "enter" && this.options.suggest && command && !command.startsWith(" ")) {
      remember(this.owner(), command);
    }
    if (!this.ending) this.isAhead = true;
    this.finished.push(this.runs);
    this.runs = [];
    this.finished = this.finished.filter((runs) => runs.some((run) => !run.marker.isDisposed));
    this.erase(this.finished.splice(0, this.finished.length - COLORED_LINES).flat());
    this.drop();
    // Such as after a list of completions, which moves the unfinished command down.
    if (this.isAhead) this.resume();
  }

  /** Picks the command up again where the shell has drawn it now. */
  private resume(): void {
    const buffer = this.terminal.buffer.active;
    const before = buffer.getLine(buffer.baseY + buffer.cursorY)?.translateToString(false, 0, buffer.cursorX);
    if (!before || before.length <= this.prompt.length || !before.startsWith(this.prompt)) return;
    this.isAhead = false;
    this.begin();
    if (this.start) this.update();
  }

  private settle(text: string): void {
    this.shown = text;
    // Still waiting for the rest of what was typed.
    if (this.expected?.startsWith(text)) return;
    this.expected = text;
  }

  private paint(cells: Cell[], text: string): void {
    if (!this.options.color) return;
    const key = `${this.start!.x} ${text} ${cells.map((cell) => (cell.isColored ? 1 : 0)).join("")}`;
    if (key === this.painted) return;
    this.painted = key;
    this.erase(this.runs);
    this.runs = [];
    let index = 0;
    for (const piece of splitCommand(text)) {
      const runs: { x: number; y: number; width: number }[] = [];
      let isBroken = true;
      for (let length = 0; length < piece.text.length; index++) {
        const { x, y, width, text, isColored } = cells[index]!;
        length += text.length;
        const run = runs.at(-1);
        if (!isColored) {
          if (run && !isBroken && run.y === y) run.width += width;
          else runs.push({ x, y, width });
        }
        isBroken = isColored;
      }
      if (piece.kind) runs.forEach((run) => this.add(run, piece.kind));
    }
  }

  private add({ x, y, width }: { x: number; y: number; width: number }, kind: Kind): void {
    const buffer = this.terminal.buffer.active;
    const marker = this.terminal.registerMarker(y - buffer.baseY - buffer.cursorY);
    const run: Run = { marker, decoration: undefined, x, width, kind };
    this.draw(run);
    this.runs.push(run);
  }

  private draw(run: Run): void {
    run.decoration?.dispose();
    const { marker, x, width, kind } = run;
    if (marker.isDisposed) return;
    run.decoration = this.terminal.registerDecoration({ marker, x, width, foregroundColor: this.options.colors[kind] });
  }

  private suggest(cells: Cell[], text: string, isAtEnd: boolean): void {
    const commands = past.get(this.owner()) ?? [];
    // Shells that colour the line themselves usually suggest too.
    const canSuggest = this.options.suggest && isAtEnd && text.trim() !== "" && !cells.some((cell) => cell.isColored);
    const match = canSuggest && commands.findLast((command) => command !== text && command.startsWith(text));
    const suggestion = match ? match.slice(text.length) : "";
    const buffer = this.terminal.buffer.active;
    const room = this.terminal.cols - buffer.cursorX;
    const at = `${buffer.cursorX} ${buffer.baseY + buffer.cursorY} ${suggestion}`;
    if (this.ghost?.at === at) return;
    this.clearGhost();
    if (!suggestion || room < 1) return;
    this.suggestion = suggestion;
    const marker = this.terminal.registerMarker(0);
    const { fontFamily, fontSize } = this.terminal.options;
    const decoration = this.terminal.registerDecoration({ marker, x: buffer.cursorX, width: room, layer: "top" });
    this.ghost = { marker, decoration, at };
    decoration?.onRender((element) => {
      if (element.firstChild) return;
      element.classList.add("suggestion");
      element.style.fontFamily = fontFamily ?? "";
      element.style.fontSize = `${fontSize}px`;
      const key = document.createElement("kbd");
      key.textContent = "→";
      element.append(suggestion, key);
    });
  }

  private clearGhost(): void {
    if (this.ghost) this.erase([this.ghost]);
    this.ghost = null;
    this.suggestion = "";
  }

  private erase(runs: Pick<Run, "marker" | "decoration">[]): void {
    if (!runs.length) return;
    release(
      this.terminal,
      runs.map(({ decoration }) => decoration),
      runs.map(({ marker }) => marker),
    );
  }

  private drop(): void {
    this.erase(this.runs);
    this.runs = [];
    this.painted = "";
    this.clearGhost();
    this.start?.marker.dispose();
    this.start = null;
    this.ending = null;
  }
}
