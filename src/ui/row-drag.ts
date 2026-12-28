// Dragging table rows onto groups. Pointer events, because the webviews disagree on HTML
// drag and drop: with Tauri's file-drop handling on, WebView2 never reports it to the page.
import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { NO_GROUP } from "../lib/groups";

export type Dragged = { serverIds: string[] } | { groupId: string };

interface Drag {
  what: Dragged;
  label: string;
}

const THRESHOLD = 5;
const EDGE = 48;

/**
 * Rows that can be dropped on carry `data-group`. Returns what is being dragged, and `over`:
 * the group under the pointer, `null` for no group, `undefined` for nowhere.
 */
export function useRowDrag(
  describe: (row: HTMLElement) => Drag | null,
  canDrop: (what: Dragged, groupId: string | null) => boolean,
  drop: (what: Dragged, groupId: string | null) => void,
) {
  const [drag, setDrag] = useState<Drag | null>(null);
  const [over, setOver] = useState<string | null>();
  const ghost = useRef<HTMLDivElement>(null);
  const stop = useRef<() => void>(undefined);
  useEffect(() => () => stop.current?.(), []);

  const onPointerDown = (event: ReactPointerEvent<HTMLElement>) => {
    const target = event.target as HTMLElement;
    const row = target.closest("tr");
    // Buttons other than the row's name keep their own press.
    if (event.button !== 0 || event.pointerType === "touch" || !row || target.closest("button:not(.cellb)")) return;
    const start = describe(row);
    if (!start) return;
    stop.current?.();
    const from = { x: event.clientX, y: event.clientY };
    let at = from;
    let dragging = false;
    let frame = 0;
    const scroller = row.closest<HTMLElement>(".page");

    const update = () => {
      if (ghost.current) ghost.current.style.transform = `translate(${at.x + 14}px, ${at.y + 10}px)`;
      const key = document.elementFromPoint(at.x, at.y)?.closest<HTMLElement>("tr[data-group]")?.dataset.group;
      const group = key === undefined ? undefined : key === NO_GROUP ? null : key;
      const target = group !== undefined && canDrop(start.what, group) ? group : undefined;
      setOver(target);
      return target;
    };
    const scroll = () => {
      frame = requestAnimationFrame(scroll);
      if (!scroller) return;
      const { top, bottom } = scroller.getBoundingClientRect();
      const distance = Math.min(0, at.y - top - EDGE) + Math.max(0, at.y - bottom + EDGE);
      if (!distance) return;
      scroller.scrollTop += Math.max(-14, Math.min(14, distance / 3));
      update();
    };
    const move = (event: PointerEvent) => {
      at = { x: event.clientX, y: event.clientY };
      if (!dragging) {
        if (Math.hypot(at.x - from.x, at.y - from.y) < THRESHOLD) return;
        dragging = true;
        setDrag(start);
        frame = requestAnimationFrame(scroll);
      }
      update();
    };
    const end = () => {
      window.removeEventListener("pointermove", move);
      window.removeEventListener("pointerup", up);
      window.removeEventListener("pointercancel", end);
      window.removeEventListener("blur", end);
      window.removeEventListener("keydown", key, true);
      cancelAnimationFrame(frame);
      stop.current = undefined;
      setDrag(null);
      setOver(undefined);
    };
    const up = () => {
      const target = dragging ? update() : undefined;
      if (dragging) {
        // Letting go is not a click on whatever is underneath.
        const swallow = (event: MouseEvent) => event.stopPropagation();
        window.addEventListener("click", swallow, { capture: true, once: true });
        setTimeout(() => window.removeEventListener("click", swallow, true));
      }
      end();
      if (target !== undefined) drop(start.what, target);
    };
    const key = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || !dragging) return;
      event.preventDefault();
      event.stopPropagation();
      end();
    };
    window.addEventListener("pointermove", move);
    window.addEventListener("pointerup", up);
    window.addEventListener("pointercancel", end);
    window.addEventListener("blur", end);
    window.addEventListener("keydown", key, true);
    stop.current = end;
  };

  return { drag, over, ghost, onPointerDown };
}
