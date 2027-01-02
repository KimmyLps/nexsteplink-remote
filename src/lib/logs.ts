// What the log page works out by itself: names, colours, and which part of a line was searched for.
import type { LogPlace } from "../ipc/bindings/LogPlace";
import { keyText } from "./images";

export const LOG_COLORS = ["#4C8BE0", "#D9822B", "#9A6FE0", "#2C9C9C", "#D062A6", "#BC9A10", "#46A364", "#E0675C"];

export function placeKey(place: LogPlace): string {
  switch (place.kind) {
    case "pods":
      return `pods ${keyText(place.workload)}`;
    case "file":
      return `file ${place.serverId} ${place.path}`;
    default:
      return `${place.kind} ${place.serverId} ${place.name}`;
  }
}

export function placeText(place: LogPlace): string {
  switch (place.kind) {
    case "pods":
      return place.workload.namespace;
    case "file":
      return place.path;
    default:
      return place.name;
  }
}

/** What tells lines of one source apart: the pod, or else where the source is. */
export function originText(place: LogPlace, origin: string | null): string {
  return origin ?? (place.kind === "file" ? (place.path.split("/").at(-1) ?? "") : placeText(place));
}

/** The end of a pod's name is what differs, so it stays when there is no room for all of it. */
export function splitOrigin(text: string): [start: string, end: string] {
  const at = text.lastIndexOf("-");
  return at > 0 && text.length - at <= 12 ? [text.slice(0, at), text.slice(at)] : ["", text];
}

/** Keeps the colours that are in use, and gives new sources those that are free. */
export function colorsFor(places: LogPlace[], before: Record<string, string>): Record<string, string> {
  const colors: Record<string, string> = {};
  for (const key of places.map(placeKey)) if (before[key]) colors[key] = before[key];
  const free = () => {
    const used = Object.values(colors);
    const counts = LOG_COLORS.map((color) => used.filter((one) => one === color).length);
    return LOG_COLORS[counts.indexOf(Math.min(...counts))]!;
  };
  for (const key of places.map(placeKey)) colors[key] ??= free();
  return colors;
}

export interface LogPart {
  text: string;
  look: "" | "hit" | "request";
}

/** What a search marks. `null` when it marks nothing. */
export function searchMarks(query: string): RegExp | null {
  const text = query.trim();
  const inner = text.length > 2 && text.startsWith("/") && text.endsWith("/") ? text.slice(1, -1) : null;
  try {
    if (inner) return new RegExp(inner, "gi");
    const words = text.split(/\s+/).filter((word) => word && !word.startsWith("-"));
    return words.length ? new RegExp(words.map((word) => word.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("|"), "gi") : null;
  } catch {
    return null;
  }
}

const REQUEST = /\b(?:req|request|trace|correlation)[-_]?(?:id)?[=:]\s?"?[\w-]{4,64}/gi;

/** Cuts a line at requests, which can be followed, and at what was searched for. */
export function logParts(text: string, marks: RegExp | null): LogPart[] {
  const parts: LogPart[] = [];
  const add = (from: number, to: number) => {
    let at = from;
    if (marks) {
      const piece = text.slice(from, to);
      for (const { index, 0: found } of piece.matchAll(marks)) {
        if (!found) continue;
        if (from + index > at) parts.push({ text: text.slice(at, from + index), look: "" });
        parts.push({ text: found, look: "hit" });
        at = from + index + found.length;
      }
    }
    if (to > at) parts.push({ text: text.slice(at, to), look: "" });
  };
  let at = 0;
  for (const { index, 0: found } of text.matchAll(REQUEST)) {
    add(at, index);
    parts.push({ text: found, look: "request" });
    at = index + found.length;
  }
  add(at, text.length);
  return parts;
}

/** What to search for to follow one request: only its id, because each program writes it its own way. */
export function requestId(part: string): string {
  return part.split(/[=:]\s?"?/).at(-1) ?? part;
}
