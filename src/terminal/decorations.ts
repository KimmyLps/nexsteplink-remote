// xterm keeps its decorations sorted by the line of their marker and finds them by a binary search.
// A marker that is gone is on line -1, so a decoration that outlives its marker, even until the next
// repaint, can hide decorations of other lines. The functions here keep that list in order.
import type { IDecoration, IDisposable, IMarker, Terminal } from "@xterm/xterm";

interface Internals {
  _core?: { _decorationService?: { decorations: Iterable<IDecoration> } };
}

/** The terminal's decorations. xterm removes disposed ones later, or when the list is read. */
export function decorationsOf(terminal: Terminal): IDecoration[] {
  return [...((terminal as unknown as Internals)._core?._decorationService?.decorations ?? [])];
}

/** Removes decorations and the markers they were on. */
export function release(terminal: Terminal, decorations: (IDecoration | undefined)[], markers: (IMarker | undefined)[]): void {
  decorations.forEach((decoration) => decoration?.dispose());
  decorationsOf(terminal);
  markers.forEach((marker) => marker?.dispose());
}

/**
 * Calls `forget` with the lines whose markers the terminal is about to drop, first and last included.
 * The decorations on them have to go before the lines do.
 */
export function beforeErasing(terminal: Terminal, forget: (first: number, last: number) => void): IDisposable[] {
  const { parser, buffer } = terminal;
  const erase = (params: (number | number[])[]): boolean => {
    const { type, baseY, cursorY } = buffer.active;
    if (type !== "normal") return false;
    const cursor = baseY + cursorY;
    const end = baseY + terminal.rows - 1;
    if (params[0] === 1) forget(baseY, cursor - 1);
    else if (params[0] === 2) forget(baseY, end);
    else if (params[0] === 3) forget(0, baseY - 1);
    else forget(cursor + 1, end);
    return false;
  };
  const remove = (params: (number | number[])[]): boolean => {
    const { type, baseY, cursorY } = buffer.active;
    const count = Math.max(1, Number(params[0] ?? 1));
    if (type === "normal") forget(baseY + cursorY, baseY + cursorY + count - 1);
    return false;
  };
  return [
    parser.registerCsiHandler({ final: "J" }, erase),
    parser.registerCsiHandler({ prefix: "?", final: "J" }, erase),
    parser.registerCsiHandler({ final: "M" }, remove),
  ];
}
