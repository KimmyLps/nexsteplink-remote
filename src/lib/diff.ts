// What changed between two texts, line by line.

export interface DiffLine {
  kind: "same" | "added" | "removed";
  /** Numbers in the old and the new text, from 1. */
  old: number | null;
  now: number | null;
  text: string;
}

/** Texts further apart than this are shown as one block replaced by another. */
const MAX_STEPS = 1500;

/** Pairs of equal lines, found the way Myers describes. `null` when there is too little in common. */
function matches(a: string[], b: string[]): [number, number][] | null {
  const trail: Int32Array[] = [];
  const limit = Math.min(a.length + b.length, MAX_STEPS);
  // The furthest place in `a` on each diagonal.
  const reach = new Int32Array(2 * limit + 3);
  const at = (diagonal: number) => diagonal + limit + 1;
  for (let steps = 0; steps <= limit; steps++) {
    trail.push(reach.slice(at(-steps) - 1, at(steps) + 2));
    for (let diagonal = -steps; diagonal <= steps; diagonal += 2) {
      const down = diagonal === -steps || (diagonal !== steps && reach[at(diagonal - 1)]! < reach[at(diagonal + 1)]!);
      let x = down ? reach[at(diagonal + 1)]! : reach[at(diagonal - 1)]! + 1;
      while (x < a.length && x - diagonal < b.length && a[x] === b[x - diagonal]) x++;
      reach[at(diagonal)] = x;
      if (x >= a.length && x - diagonal >= b.length) return walkBack(a.length, b.length, trail);
    }
  }
  return null;
}

function walkBack(endA: number, endB: number, trail: Int32Array[]): [number, number][] {
  const pairs: [number, number][] = [];
  let [x, y] = [endA, endB];
  for (let steps = trail.length - 1; steps >= 0; steps--) {
    const reach = trail[steps]!;
    const at = (diagonal: number) => diagonal + steps + 1;
    const diagonal = x - y;
    const down = diagonal === -steps || (diagonal !== steps && reach[at(diagonal - 1)]! < reach[at(diagonal + 1)]!);
    const before = down ? diagonal + 1 : diagonal - 1;
    const beforeX = steps ? reach[at(before)]! : 0;
    const beforeY = steps ? beforeX - before : 0;
    while (x > beforeX && y > beforeY) pairs.push([--x, --y]);
    [x, y] = [beforeX, beforeY];
  }
  return pairs.reverse();
}

export function diffLines(before: string, after: string): DiffLine[] {
  const a = before.split("\n");
  const b = after.split("\n");
  let start = 0;
  while (start < a.length && start < b.length && a[start] === b[start]) start++;
  let end = 0;
  while (end < a.length - start && end < b.length - start && a[a.length - 1 - end] === b[b.length - 1 - end]) end++;
  const middle = matches(a.slice(start, a.length - end), b.slice(start, b.length - end)) ?? [];
  const pairs = middle.map(([x, y]) => [x + start, y + start] as const);
  const lines: DiffLine[] = a.slice(0, start).map((text, index) => ({ kind: "same", old: index + 1, now: index + 1, text }));
  let [x, y] = [start, start];
  const upTo = (toX: number, toY: number) => {
    while (x < toX) lines.push({ kind: "removed", old: x + 1, now: null, text: a[x++]! });
    while (y < toY) lines.push({ kind: "added", old: null, now: y + 1, text: b[y++]! });
  };
  for (const [nextX, nextY] of pairs) {
    upTo(nextX, nextY);
    lines.push({ kind: "same", old: ++x, now: ++y, text: a[nextX]! });
  }
  upTo(a.length - end, b.length - end);
  while (x < a.length) lines.push({ kind: "same", old: ++x, now: ++y, text: a[x - 1]! });
  return lines;
}

export function countChanges(lines: DiffLine[]): { added: number; removed: number } {
  let [added, removed] = [0, 0];
  for (const { kind } of lines) {
    if (kind === "added") added++;
    else if (kind === "removed") removed++;
  }
  return { added, removed };
}

const AROUND = 2;

/** The changed lines with two around them. A number stands for that many equal lines left out. */
export function aroundChanges(lines: DiffLine[]): (DiffLine | number)[] {
  const near = new Set<number>();
  lines.forEach(({ kind }, index) => {
    if (kind === "same") return;
    for (let at = index - AROUND; at <= index + AROUND; at++) near.add(at);
  });
  const shown: (DiffLine | number)[] = [];
  lines.forEach((line, index) => {
    const last = shown.length - 1;
    if (near.has(index)) shown.push(line);
    else if (typeof shown[last] === "number") shown[last] = shown[last] + 1;
    else shown.push(1);
  });
  return shown;
}

export type Token = [color: "" | "d" | "g" | "m" | "y" | "b", text: string];

/** Longer lines are usually data, and colouring them costs more than it helps. */
const MAX_COLORED = 2000;

/** Colours for settings files of any kind: comments, text in quotes, variables, numbers, first words. */
export function colorLine(line: string): Token[] {
  if (/^\s*(#|\/\/|;)/.test(line)) return [["d", line]];
  if (line.length > MAX_COLORED) return [["", line]];
  const tokens: Token[] = [];
  const pattern = /("[^"]*"|'[^']*')|(\$\w+|\$\{[^}]*\})|\b(\d[\w.:]*)\b|^(\s*)([A-Za-z_][\w.-]*)/g;
  let from = 0;
  for (const match of line.matchAll(pattern)) {
    if (match.index > from) tokens.push(["", line.slice(from, match.index)]);
    if (match[5]) tokens.push(["", match[4]!], ["b", match[5]]);
    else tokens.push([match[1] ? "g" : match[2] ? "m" : "y", match[0]]);
    from = match.index + match[0].length;
  }
  if (from < line.length) tokens.push(["", line.slice(from)]);
  return tokens;
}
