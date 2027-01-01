// Terminals live outside React, so switching tabs keeps their screen and scrollback.
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal, type ITheme } from "@xterm/xterm";
import type { Snapshot } from "../ipc/bindings/Snapshot";
import type { TerminalSize } from "../ipc/bindings/TerminalSize";
import { ipc } from "../ipc/client";
import { fontsLoaded, terminalFont } from "../lib/fonts";
import { folderFromReport } from "../lib/paths";
import { environmentOf, get, patchPane, say, tr } from "../state/store";
import { Blocks, type BlockOptions } from "./blocks";
import { CommandLine, forgetCommands, type CommandLineOptions } from "./commandLine";
import { isLight, promptColors, themeVariables, type Colors } from "./looks";
import { OnConnectRunner } from "./onConnect";
import { hooks } from "./open";
import { bashSetup } from "./prompt";
import { resync } from "./resync";

/** Rust takes 64 KiB per write, and a UTF-16 unit needs at most 3 bytes. */
const MAX_INPUT_UNITS = 20_000;
const ACKNOWLEDGE_BYTES = 64 * 1024;
/** Leaves mouse reporting and bracketed paste, and shows the cursor. */
const RESET_MODES = "\x1b[0m\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[?2004l\x1b[?25h\r\n";
const isMac = navigator.userAgent.includes("Mac");

interface Entry {
  terminal: Terminal;
  fit: FitAddon;
  host: HTMLDivElement;
  line: CommandLine;
  blocks: Blocks;
  /** The folder in the shell's latest report, until its prompt appears. */
  folder: string | null;
  /** The next first prompt gets the line that makes the server's shell report results. */
  needsSetup: boolean;
  /** Types the server's saved commands. */
  onConnect: OnConnectRunner | null;
  /** tmux at the server answers what programs ask of their terminal, so this one must not. */
  isKept: boolean;
  /** Output that came while a snapshot waits for its turn. */
  held: (Uint8Array | Snapshot)[] | null;
  promptCount: number;
  webgl: WebglAddon | null;
  sessionId: string | null;
  /** Bytes drawn but not yet reported to Rust. */
  drawn: number;
  /** Bytes received but not yet drawn. */
  waiting: number;
  input: string;
  sending: boolean;
  /** Output can arrive before the session's id. Windows shells wait for the answer to theirs. */
  opening: boolean;
  /** The font size and family the grid was measured with. */
  measured: string;
  resizeTimer?: ReturnType<typeof setTimeout>;
}

const entries = new Map<string, Entry>();

/** The chosen theme's colours, and the app's for everything it leaves out. */
function themeColors(): Colors {
  const root = document.querySelector(".nx");
  const style = root && getComputedStyle(root);
  const chosen = themeVariables(get().settings.terminal.theme);
  return (name) => chosen[name] ?? style?.getPropertyValue(name).trim() ?? "";
}

function blockOptions(paneId: string): BlockOptions {
  const { promptStyle, showTimes, commandResults, colorCommands } = get().settings.terminal;
  return {
    style: promptStyle,
    colors: promptColors(themeColors(), environmentOf(get(), get().panes[paneId]?.serverId ?? null)),
    showTimes,
    showResults: commandResults !== "off",
    colorCommands,
    labels: {
      copy: tr("คัดลอกผลลัพธ์", "Copy output"),
      insert: tr("ใส่คำสั่งนี้อีกครั้ง", "Insert this command again"),
      auto: tr("รันเอง", "Auto"),
      autoDetail: tr("รันเองตอนเชื่อมต่อ", "Ran by itself on connect"),
    },
  };
}

function lineOptions(): CommandLineOptions {
  const color = themeColors();
  const { colorCommands, suggestCommands } = get().settings.terminal;
  return {
    color: colorCommands,
    suggest: suggestCommands,
    colors: {
      command: color("--c-k"),
      danger: color("--c-r"),
      flag: color("--c-m"),
      path: color("--c-b"),
      text: color("--c-y"),
      operator: color("--mut"),
    },
  };
}

function theme(): ITheme {
  const root = document.querySelector(".nx");
  if (!root) return {};
  const color = themeColors();
  const [red, green, yellow, blue, magenta] = ["--c-r", "--c-g", "--c-y", "--c-b", "--c-m"].map(color);
  const [ink, muted, cyan] = [color("--ink"), color("--mut"), color("--acc")];
  const light = isLight(color("--term"));
  const [black, white] = light ? [ink, muted] : [color("--line"), ink];
  return {
    background: color("--term"),
    foreground: ink,
    cursor: cyan,
    cursorAccent: color("--term"),
    selectionBackground: color("--accSoft"),
    black,
    red,
    green,
    yellow,
    blue,
    magenta,
    cyan,
    white,
    brightBlack: muted,
    brightRed: red,
    brightGreen: green,
    brightYellow: yellow,
    brightBlue: blue,
    brightMagenta: magenta,
    brightCyan: cyan,
    brightWhite: ink,
  };
}

/**
 * Measures the character grid with the chosen font, once that has loaded. xterm measures only when an
 * option changes, so the font is changed even if it already has the right name.
 */
async function settleFont(entry: Entry): Promise<void> {
  const chosen = () => {
    const { fontFamily, fontSize } = get().settings.terminal;
    return { fontFamily: terminalFont(fontFamily), fontSize };
  };
  const { fontFamily } = chosen();
  await fontsLoaded(fontFamily);
  const { terminal, host, webgl } = entry;
  const now = chosen();
  // Hidden terminals can't be measured. They come here again when shown.
  if (!host.isConnected || now.fontFamily !== fontFamily) return;
  const measured = `${now.fontSize} ${fontFamily}`;
  if (entry.measured === measured) return;
  entry.measured = measured;
  terminal.options.fontFamily = "monospace";
  terminal.options.fontFamily = fontFamily;
  webgl?.clearTextureAtlas();
  if (hasRoom(host)) fitted(entry);
}

/** Gives the terminal the size its place has room for. */
function fitted({ terminal, fit, line }: Entry): void {
  if (fit.proposeDimensions()?.cols === terminal.cols) return fit.fit();
  line.lift();
  fit.fit();
  line.configure(lineOptions());
}

function hasRoom(element: HTMLElement): boolean {
  return element.clientWidth > 40 && element.clientHeight > 20;
}

/**
 * Asks for the git branch over a channel of its own, and prepares the server's shell the first time.
 * Returns whether the prompt is still free: preparing the shell uses it up and brings a new one.
 */
async function promptAppeared(paneId: string, entry: Entry, folder: string | null): Promise<boolean> {
  const { sessionId, blocks, needsSetup } = entry;
  const count = ++entry.promptCount;
  const { showBranch } = get().settings.terminal;
  if (!sessionId || !folder || (!showBranch && !needsSetup)) return true;
  entry.needsSetup = false;
  // Without an answer, such as from an account that may only open a terminal, nothing is shown.
  const info = await ipc.describeFolder(sessionId, folder).catch(() => null);
  if (entry.sessionId !== sessionId || entries.get(paneId) !== entry) return false;
  const isCurrent = entry.promptCount === count;
  if (!info) return isCurrent;
  const width = blocks.untouchedPrompt();
  const prepares = needsSetup && info.shell === "bash" && width !== null;
  if (prepares) send(entry, `${bashSetup(width, entry.terminal.cols)}\r`);
  if (isCurrent) blocks.setBranch(showBranch ? info.branch : null);
  return isCurrent && !prepares;
}

function create(paneId: string): Entry {
  const { fontSize, cursorBlink, scrollback } = get().settings.terminal;
  const terminal = new Terminal({
    fontFamily: terminalFont(get().settings.terminal.fontFamily),
    fontSize,
    cursorBlink,
    cursorStyle: "bar",
    cursorWidth: 2,
    scrollback,
    lineHeight: 1.25,
    theme: theme(),
    macOptionIsMeta: true,
    minimumContrastRatio: 4.5,
    // Decorations, which colour the command line, are still marked as proposed.
    allowProposedApi: true,
  });
  const fit = new FitAddon();
  terminal.loadAddon(fit);
  const host = document.createElement("div");
  const line = new CommandLine(terminal, () => (get().panes[paneId]?.pod ? "pod" : (get().panes[paneId]?.serverId ?? "")), lineOptions());
  const blocks = new Blocks(
    terminal,
    blockOptions(paneId),
    {
      onPrompt: ({ folder, isFirstHost }) => {
        const current = entry.folder ?? folder;
        entry.folder = null;
        void promptAppeared(paneId, entry, isFirstHost ? current : null).then((isFree) => {
          // Something the user started typing isn't mixed with a saved command.
          if (isFree && blocks.untouchedPrompt() !== null) entry.onConnect?.promptIsFree();
        });
      },
      onCopy: (output, lines) => {
        if (!output) return say(tr("คำสั่งนี้ไม่มีผลลัพธ์", "This command has no output"));
        void writeText(output)
          .then(() => say(tr(`คัดลอกผลลัพธ์ ${lines} บรรทัดแล้ว`, `Copied ${lines} lines of output`)))
          .catch(() => {});
      },
      onInsert: (command) => insertAgain(entry, command),
    },
    () => line.startsAt,
  );
  const entry: Entry = {
    terminal,
    fit,
    host,
    line,
    blocks,
    folder: null,
    needsSetup: false,
    onConnect: null,
    isKept: false,
    held: null,
    promptCount: 0,
    webgl: null,
    sessionId: null,
    drawn: 0,
    waiting: 0,
    input: "",
    sending: false,
    opening: false,
    measured: "",
  };

  terminal.onData((data) => send(entry, data));
  terminal.onResize(({ cols, rows }) => {
    clearTimeout(entry.resizeTimer);
    entry.resizeTimer = setTimeout(() => {
      if (entry.sessionId) void ipc.resizeTerminal(entry.sessionId, { columns: cols, rows }).catch(() => {});
    }, 60);
  });
  terminal.parser.registerOscHandler(7, (report) => {
    const folder = folderFromReport(report);
    if (folder) patchPane(paneId, { folder });
    entry.folder = folder;
    return true;
  });
  // xterm would draw the colours of the usual screen's lines on the screen of a full-screen program too.
  terminal.buffer.onBufferChange(({ type }) => {
    if (type === "alternate") {
      line.lift();
      blocks.lift();
    } else {
      line.configure(lineOptions());
      blocks.configure(blockOptions(paneId));
    }
  });
  const isAnswered = () => entry.isKept;
  for (const id of [
    { final: "c" },
    { prefix: ">", final: "c" },
    { prefix: "=", final: "c" },
    { final: "n" },
    { prefix: "?", final: "n" },
    { prefix: ">", final: "q" },
    { intermediates: "$", final: "p" },
    { prefix: "?", intermediates: "$", final: "p" },
  ]) {
    terminal.parser.registerCsiHandler(id, isAnswered);
  }
  terminal.parser.registerDcsHandler({ intermediates: "$", final: "q" }, isAnswered);
  terminal.attachCustomKeyEventHandler((event) => {
    if (hooks.onAppKey(event)) return false;
    if (entry.blocks.key(event)) {
      event.preventDefault();
      return false;
    }
    const isPlain = !event.shiftKey && !event.ctrlKey && !event.altKey && !event.metaKey;
    if (event.type === "keydown" && event.key === "ArrowRight" && isPlain && entry.line.accept()) {
      event.preventDefault();
      return false;
    }
    const chord = isMac ? event.metaKey && !event.ctrlKey : event.ctrlKey && event.shiftKey;
    if (!chord || event.altKey || (event.code !== "KeyC" && event.code !== "KeyV")) return true;
    if (event.type === "keydown") {
      event.preventDefault();
      if (event.code === "KeyV") void readText().then((text) => terminal.paste(text)).catch(() => {});
      else if (terminal.hasSelection()) void writeText(terminal.getSelection()).catch(() => {});
    }
    return false;
  });
  host.addEventListener("focusin", () => hooks.onFocus(paneId));
  entries.set(paneId, entry);
  return entry;
}

/** Only ever types the command. Running it stays with the user. */
function insertAgain({ terminal, blocks }: Entry, command: string): void {
  if (blocks.isRunning) return say(tr("รอให้คำสั่งที่รันอยู่จบก่อน", "Wait for the running command to finish"));
  if (command.includes("\n") && !terminal.modes.bracketedPasteMode) {
    return say(tr("shell นี้จะรันคำสั่งหลายบรรทัดทันที จึงไม่ได้ใส่ให้", "This shell would run several lines at once, so nothing was inserted"));
  }
  terminal.paste(command);
}

// Icons in prompts load when first drawn, which leaves a blank in the font texture until it is made again.
document.fonts?.addEventListener("loadingdone", () => entries.forEach(({ webgl }) => webgl?.clearTextureAtlas()));

function entryOf(paneId: string): Entry {
  return entries.get(paneId) ?? create(paneId);
}

/** Sends one piece at a time, which keeps typing in order. */
function send(entry: Entry, data: string): void {
  if (!entry.sessionId && !entry.opening) return;
  entry.input += data;
  if (entry.sending || !entry.sessionId) return;
  entry.sending = true;
  void (async () => {
    while (entry.input && entry.sessionId) {
      let end = Math.min(MAX_INPUT_UNITS, entry.input.length);
      // Never split a character that takes two units.
      if (end < entry.input.length && /[\uD800-\uDBFF]/.test(entry.input[end - 1]!)) end--;
      const piece = entry.input.slice(0, end);
      entry.input = entry.input.slice(end);
      try {
        await ipc.writeTerminal(entry.sessionId, piece);
      } catch {
        // The session is ending, and its close event tells the user.
        entry.input = "";
      }
    }
    entry.sending = false;
  })();
}

/** Lets Rust send more once output is on screen. */
function acknowledge(entry: Entry): void {
  if (!entry.sessionId || !entry.drawn) return;
  if (entry.drawn < ACKNOWLEDGE_BYTES && entry.waiting > 0) return;
  void ipc.acknowledge(entry.sessionId, entry.drawn).catch(() => {});
  entry.drawn = 0;
}

function draw(entry: Entry, data: Uint8Array): void {
  entry.waiting += data.length;
  entry.terminal.write(data, () => {
    entry.waiting -= data.length;
    entry.drawn += data.length;
    acknowledge(entry);
  });
}

/** Labels for the place where a screen goes on, by pane. */
const returns = new Map<string, string>();

/** Brings the screen to where the server's is, once everything before it is drawn. */
function show(paneId: string, entry: Entry, snapshot: Snapshot, isFresh: boolean): void {
  const { terminal } = entry;
  entry.isKept = true;
  entry.held = [];
  terminal.write("", () => {
    const isDrawn = terminal.buffer.active.type === "alternate";
    const label = returns.get(paneId);
    returns.delete(paneId);
    // Its rows only fit a screen of the same size.
    const { cols, rows } = terminal;
    const isOther = snapshot.columns !== cols || snapshot.rows !== rows;
    if (isOther) terminal.resize(snapshot.columns, snapshot.rows);
    const { data, same, row } = resync(terminal, snapshot, isFresh);
    const isMarked = label !== undefined && same !== null && !isDrawn && snapshot.drawn === null;
    const { baseY, cursorY } = terminal.buffer.active;
    const top = isMarked ? terminal.registerMarker(row - cursorY) : null;
    const before = baseY + cursorY;
    terminal.write(data, () => {
      if (top && !top.isDisposed) markFrom(terminal, top.line, same ?? 0, before, label ?? "");
      top?.dispose();
      if (isOther && terminal.cols === snapshot.columns && terminal.rows === snapshot.rows) terminal.resize(cols, rows);
    });
    const held = entry.held ?? [];
    entry.held = null;
    held.forEach((piece) => {
      if (entry.held) entry.held.push(piece);
      else if (piece instanceof Uint8Array) draw(entry, piece);
      else show(paneId, entry, piece, false);
    });
  });
}

/** Puts a line with a label above the first line that is new. */
function markFrom(terminal: Terminal, top: number, same: number, before: number, label: string): void {
  const buffer = terminal.buffer.active;
  let line = top;
  for (let left = same; left > 0 && line < buffer.length; line++) {
    if (!buffer.getLine(line + 1)?.isWrapped) left--;
  }
  const end = buffer.baseY + buffer.cursorY;
  if (line > end || (line === end && line <= before)) return;
  const marker = terminal.registerMarker(line - end);
  const decoration = terminal.registerDecoration({ marker, width: terminal.cols, layer: "top" });
  decoration?.onRender((element) => {
    element.classList.add("tback");
    element.dataset.label = label;
  });
}

/** The addon (0.19) forgets the timer of its blinking cursor, which then keeps the whole terminal in memory. */
interface WebglInternals {
  _renderer?: { _cursorBlinkStateManager?: { dispose: () => void } };
}

function dropWebgl(entry: Entry): void {
  const { webgl } = entry;
  entry.webgl = null;
  (webgl as WebglInternals | null)?._renderer?._cursorBlinkStateManager?.dispose();
  webgl?.dispose();
}

export const terminals = {
  /** Shows a pane's terminal inside `container` and keeps it fitted. Returns the cleanup. */
  attach(paneId: string, container: HTMLElement): () => void {
    const entry = entryOf(paneId);
    container.append(entry.host);
    if (!entry.terminal.element) {
      entry.terminal.open(entry.host);
      entry.blocks.mount(entry.host);
    }
    entry.blocks.configure(blockOptions(paneId));
    entry.terminal.options.theme = theme();
    try {
      const webgl = new WebglAddon();
      webgl.onContextLoss(() => dropWebgl(entry));
      entry.terminal.loadAddon(webgl);
      entry.webgl = webgl;
    } catch {
      // Without WebGL, xterm draws with the DOM.
    }
    const refit = () => {
      if (hasRoom(container)) fitted(entry);
    };
    const observer = new ResizeObserver(refit);
    observer.observe(container);
    refit();
    void settleFont(entry);
    return () => {
      observer.disconnect();
      // Browsers allow only a few WebGL contexts, so hidden terminals give theirs back.
      dropWebgl(entry);
      entry.host.remove();
    };
  },

  size(paneId: string): TerminalSize {
    const { cols, rows } = entryOf(paneId).terminal;
    return { columns: cols, rows };
  },

  /** Where Rust sends a session's output. `commands` are typed once the shell is ready for them. */
  output(paneId: string, commands: string[] = []): (data: Uint8Array | Snapshot) => void {
    const entry = entryOf(paneId);
    entry.onConnect = commands.length
      ? new OnConnectRunner(
          commands,
          (command) => terminals.run(paneId, command, true),
          (onConnect) => patchPane(paneId, { onConnect }),
        )
      : null;
    const isServer = get().panes[paneId]?.serverId !== null;
    const needsSetup = isServer && get().settings.terminal.commandResults === "all";
    Object.assign(entry, { opening: true, input: "", folder: null, needsSetup, isKept: false, held: null });
    let isFresh = true;
    return (data) => {
      if (entry.held) return void entry.held.push(data);
      if (data instanceof Uint8Array) return draw(entry, data);
      if (isFresh && data.isBack) {
        // Its shell is prepared, and ran the server's own commands long ago.
        entry.onConnect?.stop();
        Object.assign(entry, { needsSetup: false, onConnect: null });
      }
      show(paneId, entry, data, isFresh && !data.isBack);
      isFresh = false;
    };
  },

  /** What to call when a terminal comes back to the pane that had it. What is typed meanwhile is left out. */
  outputAgain(paneId: string): (data: Uint8Array | Snapshot) => void {
    const receive = terminals.output(paneId);
    const entry = entryOf(paneId);
    Object.assign(entry, { opening: false, needsSetup: false });
    return receive;
  },

  /** The connection dropped, and the work in the terminal goes on. */
  away(paneId: string): void {
    const entry = entries.get(paneId);
    if (!entry) return;
    entry.onConnect?.stop();
    Object.assign(entry, { sessionId: null, opening: false, drawn: 0, input: "", onConnect: null });
  },

  /** What runs in a terminal, as far as its screen tells. */
  running(paneId: string): string | null {
    return entries.get(paneId)?.blocks.running ?? null;
  },

  /** Whether the shell waits for a command, as far as the screen tells. */
  isWaiting(paneId: string): boolean {
    return entries.get(paneId)?.blocks.isWaiting ?? false;
  },

  /** Marks where the next snapshot goes on from what was on screen. */
  markReturn(paneId: string, label: string): void {
    returns.set(paneId, label);
  },

  started(paneId: string, sessionId: string): void {
    const entry = entryOf(paneId);
    Object.assign(entry, { sessionId, opening: false });
    acknowledge(entry);
    send(entry, "");
    // The window may have changed size while connecting.
    const { cols, rows } = entry.terminal;
    void ipc.resizeTerminal(sessionId, { columns: cols, rows }).catch(() => {});
  },

  ended(paneId: string): void {
    const entry = entries.get(paneId);
    if (!entry) return;
    entry.onConnect?.stop();
    Object.assign(entry, { sessionId: null, opening: false, drawn: 0, input: "", onConnect: null, isKept: false });
    // Once everything before it is drawn. Leaving the full-screen buffer also moves the cursor,
    // so it is only done when a program left it open.
    entry.terminal.write("", () => {
      entry.blocks.ended();
      const isFullScreen = entry.terminal.buffer.active.type === "alternate";
      entry.terminal.write(isFullScreen ? `\x1b[?1049l${RESET_MODES}` : RESET_MODES);
    });
  },

  dispose(paneId: string): void {
    const entry = entries.get(paneId);
    if (!entry) return;
    clearTimeout(entry.resizeTimer);
    entries.delete(paneId);
    returns.delete(paneId);
    entry.onConnect?.stop();
    dropWebgl(entry);
    entry.terminal.dispose();
    entry.host.remove();
  },

  blur(paneId: string): void {
    entries.get(paneId)?.terminal.blur();
  },

  focus(paneId: string): void {
    entries.get(paneId)?.terminal.focus();
  },

  /** Whether the shell would run the lines of a multi-line paste at once. */
  runsPastedLines(paneId: string, text: string): boolean {
    return /[\r\n]/.test(text.trimEnd()) && !entries.get(paneId)?.terminal.modes.bracketedPasteMode;
  },

  /** Puts text at the prompt without running it. */
  insert(paneId: string, text: string): void {
    entries.get(paneId)?.terminal.paste(text.trimEnd());
  },

  /** `isAuto` for commands nobody asked for just now, which are marked. */
  run(paneId: string, command: string, isAuto = false): void {
    const entry = entries.get(paneId);
    if (!entry) return;
    entry.terminal.paste(command.trimEnd());
    entry.line.entered();
    entry.blocks.entered(isAuto);
    send(entry, "\r");
  },

  /** Types the next of the server's saved commands without waiting for a prompt. */
  sendNextOnConnect(paneId: string): void {
    entries.get(paneId)?.onConnect?.sendNext();
  },

  /** Leaves the rest of the server's saved commands untyped. */
  stopOnConnect(paneId: string): void {
    entries.get(paneId)?.onConnect?.stop();
  },

  /** Applies changed settings or colours to every terminal. */
  refresh(): void {
    if (!get().settings.terminal.suggestCommands) forgetCommands();
    const { fontSize, cursorBlink, scrollback } = get().settings.terminal;
    for (const [paneId, entry] of entries) {
      const { terminal, host } = entry;
      Object.assign(terminal.options, { fontSize, cursorBlink, scrollback, theme: theme() });
      entry.line.configure(lineOptions());
      entry.blocks.configure(blockOptions(paneId));
      if (host.isConnected) fitted(entry);
      void settleFont(entry);
    }
  },
};
