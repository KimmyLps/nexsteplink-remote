// Terminals live outside React, so switching tabs keeps their screen and scrollback.
import { readText, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { FitAddon } from "@xterm/addon-fit";
import { WebglAddon } from "@xterm/addon-webgl";
import { Terminal, type ITheme } from "@xterm/xterm";
import "@xterm/xterm/css/xterm.css";
import type { TerminalSize } from "../ipc/bindings/TerminalSize";
import { ipc } from "../ipc/client";
import { fontsLoaded, terminalFont } from "../lib/fonts";
import { folderFromReport } from "../lib/paths";
import { get, patchPane } from "../state/store";
import { CommandLine, forgetCommands, type CommandLineOptions } from "./commandLine";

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
let onFocus: (paneId: string) => void = () => {};
let onAppKey: (event: KeyboardEvent) => boolean = () => false;

/** Connects the terminals to the app: focus changes, and shortcuts the shell must not see. */
export function configureTerminals(options: {
  onFocus: (paneId: string) => void;
  onAppKey: (event: KeyboardEvent) => boolean;
}): void {
  ({ onFocus, onAppKey } = options);
}

function themeColors(): (name: string) => string {
  const root = document.querySelector(".nx");
  const style = root && getComputedStyle(root);
  return (name) => style?.getPropertyValue(name).trim() ?? "";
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
  const light = root.classList.contains("light");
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
  const { terminal, fit, host, webgl } = entry;
  const now = chosen();
  // Hidden terminals can't be measured. They come here again when shown.
  if (!host.isConnected || now.fontFamily !== fontFamily) return;
  const measured = `${now.fontSize} ${fontFamily}`;
  if (entry.measured === measured) return;
  entry.measured = measured;
  terminal.options.fontFamily = "monospace";
  terminal.options.fontFamily = fontFamily;
  webgl?.clearTextureAtlas();
  if (hasRoom(host)) fit.fit();
}

function hasRoom(element: HTMLElement): boolean {
  return element.clientWidth > 40 && element.clientHeight > 20;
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
  const entry: Entry = {
    terminal,
    fit,
    host,
    line: new CommandLine(terminal, () => get().panes[paneId]?.serverId ?? "", lineOptions()),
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
    return true;
  });
  terminal.attachCustomKeyEventHandler((event) => {
    if (onAppKey(event)) return false;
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
  host.addEventListener("focusin", () => onFocus(paneId));
  entries.set(paneId, entry);
  return entry;
}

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

export const terminals = {
  /** Shows a pane's terminal inside `container` and keeps it fitted. Returns the cleanup. */
  attach(paneId: string, container: HTMLElement): () => void {
    const entry = entryOf(paneId);
    container.append(entry.host);
    if (!entry.terminal.element) entry.terminal.open(entry.host);
    entry.terminal.options.theme = theme();
    try {
      const webgl = new WebglAddon();
      webgl.onContextLoss(() => {
        webgl.dispose();
        entry.webgl = null;
      });
      entry.terminal.loadAddon(webgl);
      entry.webgl = webgl;
    } catch {
      // Without WebGL, xterm draws with the DOM.
    }
    const refit = () => {
      if (hasRoom(container)) entry.fit.fit();
    };
    const observer = new ResizeObserver(refit);
    observer.observe(container);
    refit();
    void settleFont(entry);
    return () => {
      observer.disconnect();
      // Browsers allow only a few WebGL contexts, so hidden terminals give theirs back.
      entry.webgl?.dispose();
      entry.webgl = null;
      entry.host.remove();
    };
  },

  size(paneId: string): TerminalSize {
    const { cols, rows } = entryOf(paneId).terminal;
    return { columns: cols, rows };
  },

  /** Where Rust sends a session's output. */
  output(paneId: string): (data: Uint8Array) => void {
    const entry = entryOf(paneId);
    Object.assign(entry, { opening: true, input: "" });
    return (data) => {
      entry.waiting += data.length;
      entry.terminal.write(data, () => {
        entry.waiting -= data.length;
        entry.drawn += data.length;
        acknowledge(entry);
      });
    };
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
    Object.assign(entry, { sessionId: null, opening: false, drawn: 0, input: "" });
    // Once everything before it is drawn. Leaving the full-screen buffer also moves the cursor,
    // so it is only done when a program left it open.
    entry.terminal.write("", () => {
      const isFullScreen = entry.terminal.buffer.active.type === "alternate";
      entry.terminal.write(isFullScreen ? `\x1b[?1049l${RESET_MODES}` : RESET_MODES);
    });
  },

  dispose(paneId: string): void {
    const entry = entries.get(paneId);
    if (!entry) return;
    clearTimeout(entry.resizeTimer);
    entries.delete(paneId);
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

  run(paneId: string, command: string): void {
    const entry = entries.get(paneId);
    if (!entry) return;
    entry.terminal.paste(command.trimEnd());
    entry.line.entered();
    send(entry, "\r");
  },

  /** Applies changed settings or colours to every terminal. */
  refresh(): void {
    if (!get().settings.terminal.suggestCommands) forgetCommands();
    const { fontSize, cursorBlink, scrollback } = get().settings.terminal;
    for (const entry of entries.values()) {
      const { terminal, fit, host } = entry;
      Object.assign(terminal.options, { fontSize, cursorBlink, scrollback, theme: theme() });
      entry.line.configure(lineOptions());
      if (host.isConnected) fit.fit();
      void settleFont(entry);
    }
  },
};
