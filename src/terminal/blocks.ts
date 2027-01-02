// Draws the server's own prompt in the app's style and marks each command with its time and result.
// It reads the screen and draws on top. Nothing goes to the shell, and copied text stays as the shell wrote it.
import type { IDecoration, IMarker, Terminal } from "@xterm/xterm";
import type { PromptStyle } from "../ipc/bindings/PromptStyle";
import { beforeErasing, release } from "./decorations";
import type { PromptColors } from "./looks";
import { formatDuration, partOf, promptText, readPrompt, type PartKind, type PromptPart } from "./prompt";
import { splitCommand, type Kind } from "./shell";

export interface BlockOptions {
  style: PromptStyle;
  colors: PromptColors;
  showTimes: boolean;
  showResults: boolean;
  colorCommands: boolean;
  /** Labels of the two buttons beside a command. */
  labels: { copy: string; insert: string; auto: string; autoDetail: string };
}

interface BlockEvents {
  /** A prompt is waiting. `folder` is what it shows, and `isFirstHost` whether it is still the server connected to. */
  onPrompt: (prompt: { folder: string | null; isFirstHost: boolean }) => void;
  onCopy: (output: string, lines: number) => void;
  onInsert: (command: string) => void;
}

interface Block {
  marker: IMarker;
  /** `null` for a prompt only known from the shell's report. It keeps its own look. */
  parts: PromptPart[] | null;
  /** The prompt's text, to notice when something else is drawn over it. */
  text: string;
  /** Where the command starts. Reported prompts can take several lines. */
  start: { marker: IMarker; x: number } | null;
  paint: IDecoration[];
  /** `empty` prompts ran nothing and only keep their look. */
  status: "prompt" | "running" | "done" | "empty";
  startedAt: number;
  clock: string;
  milliseconds: number | null;
  /** What the shell reported: 0 for success, below 0 for a failure without a code. */
  code: number | null;
  /** One of the commands the server runs on connecting. */
  isAuto: boolean;
  /** Rows after the command's first line that belong to it, such as in a loop typed line by line. */
  moreRows: number;
  /** Something was typed before Enter. */
  hasCommand: boolean;
}

const MAX_BLOCKS = 200;
/** The second prompt, shown while a command isn't complete. */
const CONTINUES = /^(\w+ )*(quote|dquote|bquote|cmdsubst)?> /;
export const KIND_CLASSES: Record<Kind, string> = {
  command: "k",
  danger: "r",
  flag: "m",
  path: "b",
  text: "y",
  operator: "d",
  "": "",
};
/** From Lucide. */
const ICONS = {
  copy: '<rect width="14" height="14" x="8" y="8" rx="2"/><path d="M4 16c-1.1 0-2-.9-2-2V4c0-1.1.9-2 2-2h10c1.1 0 2 .9 2 2"/>',
  insert: '<path d="M20 4v7a4 4 0 0 1-4 4H4"/><path d="m9 10-5 5 5 5"/>',
  play: '<polygon points="6 3 20 12 6 21 6 3"/>',
  branch: '<path d="M15 6a9 9 0 0 0-9 9V3"/><circle cx="18" cy="6" r="3"/><circle cx="6" cy="18" r="3"/>',
};

function icon(name: keyof typeof ICONS, size: number): string {
  return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${ICONS[name]}</svg>`;
}

function element(tag: string, className: string, text = ""): HTMLElement {
  const made = document.createElement(tag);
  made.className = className;
  made.textContent = text;
  return made;
}

/** The classes that draw a prompt as page elements, in the settings and in the command held at the top. */
export const PART_CLASSES: Record<PartKind, string> = {
  lead: "",
  open: "ps po",
  user: "pu",
  host: "ph2",
  gap: "ps",
  path: "pp",
  end: "ps pe",
};

export class Blocks {
  private blocks: Block[] = [];
  /** Where the shell said that a prompt starts. */
  private announced: IMarker | null = null;
  /** The prompt that waits was wiped off the screen, and the shell is about to draw it again. */
  private isWiped = false;
  /** Something was typed since the last prompt appeared or the last command started. */
  private isTyped = false;
  private firstHost: string | null = null;
  private branch: string | null = null;
  private selected: Block | null = null;
  private hovered: Block | null = null;
  private layer: HTMLDivElement | null = null;
  private drawn = new Map<Block, { bar: HTMLElement; head: HTMLElement; key: string }>();
  private branchLabel: HTMLElement | null = null;

  constructor(
    private readonly terminal: Terminal,
    private options: BlockOptions,
    private readonly events: BlockEvents,
    /** Where the user started typing, for prompts that aren't recognised. */
    private readonly typingStart: () => { line: number; x: number } | null,
  ) {
    terminal.onData((data) => this.typed(data));
    terminal.onWriteParsed(() => this.update());
    terminal.onRender(() => this.draw());
    terminal.onScroll(() => this.draw());
    terminal.parser.registerOscHandler(133, (report) => this.reported(report));
    beforeErasing(terminal, (first, last) => {
      this.wipe(this.blocks.filter(({ marker }) => marker.line >= first && marker.line <= last));
    });
    // A reset of the whole terminal.
    terminal.parser.registerEscHandler({ final: "c" }, () => {
      this.wipe(this.blocks);
      this.announced?.dispose();
      this.announced = null;
      return false;
    });
  }

  /** Puts the page elements beside the terminal's canvas. */
  mount(host: HTMLElement): void {
    this.layer = document.createElement("div");
    this.layer.className = "blocks";
    host.append(this.layer);
    host.addEventListener("mousemove", (event) => this.hover(this.blockAt(event)));
    host.addEventListener("mouseleave", () => this.hover(null));
  }

  configure(options: BlockOptions): void {
    this.options = options;
    this.blocks.forEach((block) => this.dress(block));
    this.clearLayer();
    this.draw();
  }

  /** Takes the prompts' colours off. `configure` puts them back. */
  lift(): void {
    release(this.terminal, this.blocks.flatMap(({ paint }) => paint), []);
    this.blocks.forEach((block) => (block.paint = []));
  }

  /** The command was sent without a key press. `isAuto` when nobody asked for it just now. */
  entered(isAuto = false): void {
    this.typed("\r");
    const last = this.blocks.at(-1);
    if (isAuto && last?.status === "running") last.isAuto = true;
  }

  /** The shell is gone. What it ran keeps its marks. */
  ended(): void {
    const last = this.blocks.at(-1);
    if (last?.status === "running") last.status = "done";
    if (last?.status === "prompt") last.status = "empty";
    this.announced?.dispose();
    Object.assign(this, { announced: null, branch: null, isTyped: false });
    this.draw();
  }

  setBranch(branch: string | null): void {
    this.branch = branch;
    this.draw();
  }

  /** The width of an untouched prompt that is waiting for its first command. */
  untouchedPrompt(): number | null {
    const last = this.blocks.at(-1);
    const { type, cursorX } = this.terminal.buffer.active;
    if (type !== "normal" || last?.status !== "prompt" || !last.parts || this.isTyped) return null;
    return cursorX === last.start?.x ? cursorX : null;
  }

  get isRunning(): boolean {
    return this.blocks.at(-1)?.status === "running";
  }

  /** The shell waits for a command. */
  get isWaiting(): boolean {
    return this.blocks.at(-1)?.status === "prompt";
  }

  /** What runs right now, as it was typed. Empty when only that something runs is known. */
  get running(): string | null {
    const last = this.blocks.at(-1);
    return last?.status === "running" ? this.commandOf(last).trim() : null;
  }

  /** Handles the keys that step through commands. Returns whether the shell must not get this one. */
  key(event: KeyboardEvent): boolean {
    if (event.type !== "keydown" || this.terminal.buffer.active.type !== "normal") return false;
    const { key } = event;
    const isStep = (event.ctrlKey || event.metaKey) && !event.shiftKey && !event.altKey;
    if (isStep && (key === "ArrowUp" || key === "ArrowDown")) {
      // A program that draws its own screen may use these keys itself.
      if (this.isRunning && this.terminal.modes.applicationCursorKeysMode) return false;
      return this.step(key === "ArrowUp" ? -1 : 1);
    }
    if (!this.selected || event.ctrlKey || event.metaKey || event.altKey) return false;
    if (key === "Escape") {
      this.select(null);
      this.terminal.scrollToBottom();
      return true;
    }
    if (key !== "Tab" || event.shiftKey) return false;
    this.drawn.get(this.selected)?.head.querySelector("button")?.focus();
    return true;
  }

  private step(by: number): boolean {
    const commands = this.commands();
    if (!commands.length) return false;
    const at = this.selected ? commands.indexOf(this.selected) : commands.length;
    const next = commands[Math.max(0, at + by)];
    this.select(next ?? null);
    if (next) this.terminal.scrollToLine(next.marker.line);
    else this.terminal.scrollToBottom();
    return true;
  }

  private commands(): Block[] {
    return this.blocks.filter(({ status }) => status === "running" || status === "done");
  }

  private select(block: Block | null): void {
    this.selected = block;
    this.draw();
  }

  private hover(block: Block | null): void {
    if (this.hovered === block) return;
    this.hovered = block;
    this.draw();
  }

  /** The command whose line, or held line, is under the pointer. */
  private blockAt(event: MouseEvent): Block | null {
    const { height, top } = this.box();
    const row = Math.floor((event.clientY - top) / height);
    const { viewportY } = this.terminal.buffer.active;
    for (const [block, { head }] of this.drawn) {
      if (head.dataset.row === String(row) && head.dataset.at === String(viewportY)) return block;
    }
    return null;
  }

  private typed(data: string): void {
    if (this.selected) this.select(null);
    const last = this.blocks.at(-1);
    if (data !== "\r") {
      this.isTyped = true;
      return;
    }
    const hasCommand = this.isTyped;
    this.isTyped = false;
    const buffer = this.terminal.buffer.active;
    if (!last || buffer.type !== "normal") return;
    if (last.status === "running") {
      const line = this.lineText(buffer.baseY + buffer.cursorY);
      const row = buffer.baseY + buffer.cursorY - last.marker.line;
      if (CONTINUES.test(line) && row === last.moreRows + this.rowsOf(last)) {
        last.moreRows++;
        last.startedAt = performance.now();
      }
      return;
    }
    if (last.status !== "prompt") return;
    if (!last.start) {
      const start = this.typingStart();
      if (start) last.start = { marker: this.markerAt(start.line), x: start.x };
    }
    last.status = "running";
    last.hasCommand = hasCommand;
    last.startedAt = performance.now();
    const now = new Date();
    last.clock = [now.getHours(), now.getMinutes()].map((part) => String(part).padStart(2, "0")).join(":");
  }

  /** Shell integration marks: `A` starts a prompt, and `D;1` ends a command with its exit code. */
  private reported(report: string): boolean {
    const [kind, code] = report.split(";");
    if ((kind !== "A" && kind !== "D") || this.terminal.buffer.active.type !== "normal") return true;
    const last = this.blocks.at(-1);
    if (kind === "D" && last?.status === "running" && code && /^-?\d{1,10}$/.test(code)) {
      last.code = Number(code);
      last.milliseconds = performance.now() - last.startedAt;
    }
    this.announced?.dispose();
    this.announced = this.terminal.registerMarker(0);
    return true;
  }

  private markerAt(line: number): IMarker {
    const { baseY, cursorY } = this.terminal.buffer.active;
    return this.terminal.registerMarker(line - baseY - cursorY);
  }

  private lineText(line: number, end = this.terminal.cols): string {
    return this.terminal.buffer.active.getLine(line)?.translateToString(false, 0, end) ?? "";
  }

  private update(): void {
    const buffer = this.terminal.buffer.active;
    if (buffer.type !== "normal") return;
    this.forgetOverwritten();
    const line = buffer.baseY + buffer.cursorY;
    // Windows passes the report on before it clears the screen, which leaves it on a line far below.
    const isLeftBehind = this.announced !== null && this.announced.line > line && this.isBlank(this.announced.line, buffer.length);
    if ((isLeftBehind || (this.isWiped && !this.announced)) && !this.isBlank(line, line + 1)) {
      this.announced?.dispose();
      this.announced = this.markerAt(this.topOfText(line));
    }
    let last = this.blocks.at(-1);
    if (last?.parts && last.marker.line === line && !this.isPromptAgain(last)) return;
    const parts = readPrompt(this.lineText(line, buffer.cursorX), this.isTyped);
    const isPlain = parts && this.hasPlainBackground(line, promptText(parts).length);
    if (!isPlain && !this.announced) return;
    if (last && !last.parts && last.status === "prompt" && !this.isTyped) {
      // Only the start of this prompt had arrived.
      if (!isPlain) return;
      this.remove([last]);
      last = this.blocks.at(-1);
    }
    if (last) this.finish(last);
    const marker = isPlain ? this.terminal.registerMarker(0) : this.markerAt(this.announced!.line);
    // Prompts only go down the screen, so what was on these lines is no longer there.
    this.remove(this.blocks.filter((block) => block.marker.line >= marker.line));
    this.announced?.dispose();
    this.announced = null;
    this.add(marker, isPlain ? parts : null);
  }

  /** The screen was cleared, and the new prompt took the place of the one that did it. */
  private isPromptAgain(block: Block): boolean {
    if (block.status !== "running") return block.status !== "prompt";
    return block.hasCommand && this.terminal.buffer.active.cursorX === block.start?.x && !this.commandOf(block).trim();
  }

  private add(marker: IMarker, parts: PromptPart[] | null): void {
    const text = parts ? promptText(parts) : "";
    const block: Block = {
      marker,
      parts,
      text,
      start: parts && { marker, x: text.length },
      paint: [],
      status: "prompt",
      startedAt: 0,
      clock: "",
      milliseconds: null,
      code: null,
      moreRows: 0,
      isAuto: false,
      hasCommand: false,
    };
    this.blocks.push(block);
    this.isWiped = false;
    this.remove(this.blocks.slice(0, -MAX_BLOCKS));
    this.isTyped = false;
    const host = partOf(parts, "host");
    this.firstHost ??= host;
    this.branch = null;
    this.dress(block);
    this.events.onPrompt({ folder: partOf(parts, "path"), isFirstHost: this.isFirstHost(block) });
  }

  private isFirstHost(block: Block): boolean {
    return partOf(block.parts, "host") === this.firstHost;
  }

  /** The next prompt is here, so whatever ran before it has ended. */
  private finish(block: Block): void {
    if (block.status === "prompt") {
      if (!block.parts) return this.remove([block]);
      block.status = "empty";
    }
    if (block.status !== "running") return;
    block.milliseconds ??= performance.now() - block.startedAt;
    block.status = block.start && !this.commandOf(block).trim() ? "empty" : "done";
  }

  /** Clearing the screen, or a program that draws on it, takes the prompt's line away. */
  private forgetOverwritten(): void {
    const { baseY, cursorY, length } = this.terminal.buffer.active;
    const isGone = ({ marker: { line }, text }: Block, index: number) => {
      if (line < 0) return true;
      if (line < baseY) return false;
      if (text) return !this.lineText(line).startsWith(text);
      // Only the place of this prompt is known. Windows clears the screen by writing empty lines.
      return line > baseY + cursorY && this.isBlank(line, this.blocks[index + 1]?.marker.line ?? length);
    };
    this.wipe(this.blocks.filter(isGone));
  }

  /** Removes what is no longer on the screen. */
  private wipe(blocks: Block[]): void {
    const last = this.blocks.at(-1);
    if (last?.status === "prompt" && !last.parts && blocks.includes(last)) this.isWiped = true;
    this.remove(blocks);
  }

  private isBlank(from: number, to: number): boolean {
    for (let line = from; line < to; line++) {
      if (this.lineText(line).trim()) return false;
    }
    return true;
  }

  /** The first of the lines with text that lead to this one. */
  private topOfText(line: number): number {
    const { baseY } = this.terminal.buffer.active;
    while (line > baseY && !this.isBlank(line - 1, line)) line--;
    return line;
  }

  private remove(blocks: Block[]): void {
    if (!blocks.length) return;
    const markers = blocks.flatMap(({ marker, start }) => [marker, start?.marker]);
    release(this.terminal, blocks.flatMap(({ paint }) => paint), markers);
    this.blocks = this.blocks.filter((block) => !blocks.includes(block));
    if (this.selected && blocks.includes(this.selected)) this.selected = null;
    if (this.hovered && blocks.includes(this.hovered)) this.hovered = null;
    blocks.forEach((block) => this.undraw(block));
  }

  /** Prompts with a background of their own, such as Powerline ones, already have a look. */
  private hasPlainBackground(line: number, width: number): boolean {
    const row = this.terminal.buffer.active.getLine(line);
    return Array.from({ length: width }, (_, x) => row?.getCell(x)).every((cell) => cell?.isBgDefault() && !cell.isInverse());
  }

  /** Rows taken by the command's first line, from the start of the prompt. */
  private rowsOf(block: Block): number {
    const buffer = this.terminal.buffer.active;
    const first = block.start?.marker.line ?? block.marker.line;
    let next = first + 1;
    while (buffer.getLine(next)?.isWrapped) next++;
    return next - block.marker.line;
  }

  private commandOf(block: Block): string {
    const { start } = block;
    if (!start || start.marker.line < 0) return "";
    const first = this.joined(start.marker.line, start.marker.line + 1);
    const cells = this.lineText(start.marker.line, start.x).length;
    const after = block.marker.line + this.rowsOf(block);
    const more = Array.from({ length: block.moreRows }, (_, row) => this.lineText(after + row).replace(CONTINUES, "").trimEnd());
    return [first.slice(cells).trimEnd(), ...more].join("\n");
  }

  /** The text from one line up to another, with lines that only wrapped joined again. */
  private joined(from: number, to: number): string {
    const buffer = this.terminal.buffer.active;
    const lines: string[] = [];
    for (let line = from; line < to || buffer.getLine(line)?.isWrapped; line++) {
      const row = buffer.getLine(line);
      if (!row) break;
      const text = row.translateToString(!buffer.getLine(line + 1)?.isWrapped);
      if (row.isWrapped && lines.length) lines[lines.length - 1] += text;
      else lines.push(text);
    }
    return lines.join("\n");
  }

  /** The line after a command's output. */
  private endOf(block: Block): number {
    const { baseY, cursorY } = this.terminal.buffer.active;
    return this.blocks[this.blocks.indexOf(block) + 1]?.marker.line ?? baseY + cursorY + 1;
  }

  private outputOf(block: Block): string {
    return this.joined(block.marker.line + this.rowsOf(block) + block.moreRows, this.endOf(block)).trimEnd();
  }

  /* The prompt */

  private dress(block: Block): void {
    block.paint.forEach((decoration) => decoration.dispose());
    block.paint = [];
    const { style, colors } = this.options;
    if (!block.parts || style === "raw" || block.marker.isDisposed) return;
    const isFilled = style !== "plain";
    // The app knows the environment of the server it connected to, not of one reached from there.
    const host = this.isFirstHost(block) ? colors.host : colors.user;
    const hostInk = this.isFirstHost(block) ? colors.hostInk : colors.ink;
    const looks: Partial<Record<PartKind, { fill: string; ink: string }>> = isFilled
      ? {
          user: { fill: colors.user, ink: colors.ink },
          host: { fill: host, ink: hostInk },
          path: { fill: colors.path, ink: colors.ink },
        }
      : {
          user: { fill: "", ink: colors.muted },
          host: { fill: "", ink: colors.ink },
          path: { fill: "", ink: colors.folder },
        };
    let x = 0;
    let before = "";
    block.parts.forEach(({ kind, text }, index) => {
      // Drawing happens later, when these have moved on.
      const [at, last] = [x, before];
      const next = looks[block.parts![index + 1]?.kind ?? "end"]?.fill ?? "";
      const look = looks[kind];
      if (look) {
        const isFirst = !last && isFilled && (index === 0 || block.parts![index - 1]!.kind === "lead");
        if (isFirst) this.shape(block, Math.max(0, at - 1), 1, (cell) => this.drawCap(cell, look.fill, at > 0));
        this.shape(block, x, text.length, kind === "host" && !isFilled ? (cell) => this.underline(cell, host) : null, look);
        before = look.fill;
      } else if (kind !== "lead") {
        // The last one also covers the space after the prompt.
        const width = text.length + (kind === "end" ? 1 : 0);
        this.shape(block, x, width, (cell) => this.drawGap(cell, kind, text, last, next));
      }
      x += text.length;
    });
  }

  private shape(
    block: Block,
    x: number,
    width: number,
    draw: ((cell: HTMLElement) => void) | null,
    look?: { fill: string; ink: string },
  ): void {
    const decoration = this.terminal.registerDecoration({
      marker: block.marker,
      x,
      width,
      layer: draw ? "top" : "bottom",
      backgroundColor: look?.fill || undefined,
      foregroundColor: look?.ink,
    });
    if (!decoration) return;
    block.paint.push(decoration);
    decoration.onRender((cell) => {
      cell.style.pointerEvents = "none";
      if (cell.dataset.drawn) return;
      cell.dataset.drawn = "1";
      draw?.(cell);
    });
  }

  private underline(cell: HTMLElement, color: string): void {
    const line = element("i", "pline");
    line.style.background = color;
    cell.append(line);
  }

  /** The rounded start, in the margin or in the space before it. */
  private drawCap(cell: HTMLElement, color: string, isInside: boolean): void {
    const cap = element("i", isInside ? "pcap in" : "pcap");
    cap.style.background = color;
    cell.append(cap);
  }

  /** What stands in place of the characters between the parts, which the copied text still has. */
  private drawGap(cell: HTMLElement, kind: PartKind, text: string, before: string, next: string): void {
    const { style, colors } = this.options;
    cell.style.background = colors.background;
    if (style === "plain") {
      const mark = kind === "end" ? "❯" : text;
      const label = element("span", "pmark", mark);
      label.style.color = kind === "end" ? colors.accent : colors.muted;
      cell.append(label);
      this.useTerminalFont(cell);
      return;
    }
    if (kind === "open") return this.drawCap(cell, next, true);
    if (style === "ribbon") {
      cell.style.background = next || colors.background;
      const arrow = element("i", "parrow");
      arrow.style.cssText = `background:${before};width:${this.box().width}px`;
      cell.append(arrow);
      return;
    }
    const left = element("i", "pcap end");
    left.style.background = before;
    cell.append(left);
    if (next) this.drawCap(cell, next, true);
    if (kind === "end") {
      const label = element("span", "pmark late", "❯");
      label.style.color = colors.accent;
      cell.append(label);
      this.useTerminalFont(cell);
    }
  }

  private useTerminalFont(target: HTMLElement): void {
    const { fontFamily, fontSize } = this.terminal.options;
    target.style.fontFamily = fontFamily ?? "";
    target.style.fontSize = `${fontSize}px`;
  }

  /* The marks beside commands */

  /** The size of a character cell, and where the grid starts. */
  private box(): { width: number; height: number; top: number } {
    const screen = this.terminal.element?.querySelector(".xterm-screen");
    const { width = 0, height = 0, top = 0 } = screen?.getBoundingClientRect() ?? {};
    return { width: width / this.terminal.cols, height: height / this.terminal.rows || 1, top };
  }

  private clearLayer(): void {
    this.drawn.clear();
    this.layer?.replaceChildren();
    this.branchLabel = null;
  }

  private undraw(block: Block): void {
    const shown = this.drawn.get(block);
    shown?.bar.remove();
    shown?.head.remove();
    this.drawn.delete(block);
  }

  private draw(): void {
    const { layer, terminal } = this;
    if (!layer?.isConnected) return;
    const buffer = terminal.buffer.active;
    const isShown = buffer.type === "normal";
    layer.hidden = !isShown;
    if (!isShown) return;
    const { height } = this.box();
    const top = buffer.viewportY;
    const bottom = top + terminal.rows;
    this.blocks.forEach((block, index) => {
      const from = block.marker.line;
      const isCommand = block.status === "running" || block.status === "done";
      const to = Math.min(this.blocks[index + 1]?.marker.line ?? buffer.baseY + buffer.cursorY + 1, bottom);
      // One row alone would hide the end of its own output.
      const isHeld = from < top;
      if (!isCommand || from >= bottom || to <= (isHeld ? top + 1 : top)) return this.undraw(block);
      this.place(block, Math.max(from, top) - top, to - top, height, isHeld);
    });
    this.placeBranch(top, height);
  }

  private place(block: Block, row: number, end: number, height: number, isHeld: boolean): void {
    const { showResults, showTimes } = this.options;
    const code = showResults ? block.code : null;
    const isSelected = this.selected === block;
    const isActive = isSelected || this.hovered === block;
    const key = [block.status, code, block.milliseconds, isHeld, isActive, isSelected, this.terminal.cols].join();
    let shown = this.drawn.get(block);
    if (shown?.key !== key) {
      const hadFocus = shown?.head.contains(document.activeElement);
      this.undraw(block);
      const bar = element("i", "bbar");
      const head = element("div", "bhead");
      const result = code === null ? "" : code === 0 ? " yes" : " no";
      bar.className += result + (isSelected ? " sel" : "");
      head.className += (isHeld ? " held" : "") + (isSelected ? " sel" : "");
      this.useTerminalFont(head);
      if (isHeld) head.append(this.heldLine(block));
      if (isActive) head.append(this.buttons(block, isSelected));
      else if (showTimes || block.isAuto) head.append(this.times(block, code, isHeld));
      this.layer!.append(bar, head);
      shown = { bar, head, key };
      this.drawn.set(block, shown);
      if (hadFocus) head.querySelector("button")?.focus();
    }
    const { bar, head } = shown;
    bar.style.top = `${row * height + 2}px`;
    bar.style.height = `${(end - row) * height - 4}px`;
    head.style.top = `${row * height}px`;
    head.style.height = `${height}px`;
    head.style.lineHeight = `${height}px`;
    head.dataset.row = String(row);
    head.dataset.at = String(this.terminal.buffer.active.viewportY);
  }

  private times(block: Block, code: number | null, isHeld: boolean): HTMLElement {
    const label = element("span", "btimes");
    if (block.isAuto) {
      const auto = element("span", "auto");
      auto.title = this.options.labels.autoDetail;
      auto.innerHTML = icon("play", 11);
      auto.append(this.options.labels.auto);
      label.append(auto);
    }
    if (block.status !== "done" || !this.options.showTimes) return label;
    if (code !== null) label.append(element("span", code === 0 ? "ok" : "err", code === 0 ? "✓" : code < 0 ? "✕" : `✕ ${code}`));
    if (block.milliseconds !== null) label.append(element("span", "", formatDuration(block.milliseconds)), element("span", "", block.clock));
    // The command itself matters more than its time.
    const length = (label.textContent?.length ?? 0) + 6;
    const used = this.lineText(block.marker.line).trimEnd().length;
    return isHeld || used + length <= this.terminal.cols ? label : element("span", "btimes");
  }

  private buttons(block: Block, isSelected: boolean): HTMLElement {
    const group = element("span", "btools");
    const { labels } = this.options;
    const button = (name: "copy" | "insert", onClick: () => void) => {
      const made = element("button", "ico") as HTMLButtonElement;
      made.type = "button";
      made.tabIndex = isSelected ? 0 : -1;
      made.title = labels[name];
      made.setAttribute("aria-label", labels[name]);
      made.innerHTML = icon(name, 14);
      made.addEventListener("click", onClick);
      group.append(made);
    };
    button("copy", () => {
      const output = this.outputOf(block);
      this.events.onCopy(output, output ? output.split("\n").length : 0);
      this.terminal.focus();
    });
    if (this.commandOf(block).trim()) {
      button("insert", () => {
        const command = this.commandOf(block).trim();
        this.select(null);
        this.terminal.scrollToBottom();
        this.terminal.focus();
        this.events.onInsert(command);
      });
    }
    group.addEventListener("keydown", (event) => {
      if (event.key !== "Escape") return;
      this.select(null);
      this.terminal.scrollToBottom();
      this.terminal.focus();
    });
    return group;
  }

  /** The command's own line, kept in sight while its output scrolls. */
  private heldLine(block: Block): HTMLElement {
    const line = element("span", "bline");
    // The terminal rounds its cells to whole pixels of the screen, and page text doesn't.
    const measure = document.createElement("canvas").getContext("2d");
    if (measure) {
      measure.font = `${this.terminal.options.fontSize}px ${this.terminal.options.fontFamily}`;
      line.style.letterSpacing = `${this.box().width - measure.measureText("m".repeat(20)).width / 20}px`;
    }
    const { style, colorCommands } = this.options;
    if (block.parts) {
      const prompt = element("span", `pm ${style}${this.isFirstHost(block) ? "" : " far"}`);
      prompt.append(...block.parts.map(({ kind, text }) => element("span", PART_CLASSES[kind], text)));
      line.append(prompt, " ");
    }
    const [command = ""] = this.commandOf(block).split("\n");
    line.append(...splitCommand(command).map(({ kind, text }) => element("span", colorCommands ? KIND_CLASSES[kind] : "", text)));
    return line;
  }

  private placeBranch(top: number, height: number): void {
    const last = this.blocks.at(-1);
    const row = last ? last.marker.line - top : -1;
    const used = last ? this.lineText(last.marker.line).trimEnd().length : 0;
    const hasRoom = this.branch !== null && used + this.branch.length + 6 <= this.terminal.cols;
    if (last?.status !== "prompt" || !hasRoom || row < 0 || row >= this.terminal.rows) {
      this.branchLabel?.remove();
      this.branchLabel = null;
      return;
    }
    if (this.branchLabel?.textContent !== this.branch) {
      this.branchLabel?.remove();
      this.branchLabel = element("span", "bbranch");
      this.branchLabel.innerHTML = icon("branch", 13);
      this.branchLabel.append(this.branch!);
      this.useTerminalFont(this.branchLabel);
      this.layer!.append(this.branchLabel);
    }
    Object.assign(this.branchLabel.style, { top: `${row * height}px`, height: `${height}px` });
  }
}
