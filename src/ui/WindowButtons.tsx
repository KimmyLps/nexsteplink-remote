// The app's own title bar: the top bar moves the window, and these stand at its end. macOS keeps its own.
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useEffect, useRef, useState } from "react";
import { ipc, type MaximizeState } from "../ipc/client";
import { useText } from "../state/store";

const { userAgent } = navigator;
const IS_WINDOWS = userAgent.includes("Windows");
const IS_MAC = userAgent.includes("Mac");
/** For the styles that leave room for the buttons, at the left or the right. */
export const WINDOW_CLASS = IS_MAC ? "mac" : IS_WINDOWS ? "win" : "lin";

/** Whether a press here takes the window along: on `data-moves-window`, but not on anything to press or read in it. */
function isHandle(target: EventTarget | null): boolean {
  const found = target instanceof Element && target.closest("button, a, input, [data-stays], [data-moves-window]");
  return found instanceof HTMLElement && "movesWindow" in found.dataset;
}

/** Tauri's own drag regions start at the press, so a quick click on Linux leaves the window stuck to the pointer. */
function moveByTopBar(): () => void {
  let from: { x: number; y: number } | null = null;
  const handlers = {
    pointerdown: ({ button, target, clientX, clientY }: MouseEvent) => {
      from = button === 0 && isHandle(target) ? { x: clientX, y: clientY } : null;
    },
    pointermove: ({ buttons, clientX, clientY }: MouseEvent) => {
      if (!from || Math.hypot(clientX - from.x, clientY - from.y) < 4) return;
      from = null;
      if (buttons === 1) void getCurrentWindow().startDragging();
    },
    pointerup: () => {
      from = null;
    },
    // The keyboard stays where it was, as with any title bar.
    mousedown: (event: MouseEvent) => {
      if (isHandle(event.target)) event.preventDefault();
    },
    dblclick: ({ button, target }: MouseEvent) => {
      if (button === 0 && isHandle(target)) void getCurrentWindow().toggleMaximize();
    },
  };
  const all = Object.entries(handlers) as [keyof typeof handlers, (event: MouseEvent) => void][];
  for (const [name, handler] of all) window.addEventListener(name, handler);
  return () => {
    for (const [name, handler] of all) window.removeEventListener(name, handler);
  };
}

export function WindowButtons() {
  const t = useText();
  const [isMaximized, setMaximized] = useState(false);
  const [state, setState] = useState<MaximizeState>("idle");
  const maximize = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (IS_MAC) return;
    const update = () => {
      void getCurrentWindow().isMaximized().then(setMaximized, () => {});
      if (!IS_WINDOWS || !maximize.current) return;
      const { x, y, width, height } = maximize.current.getBoundingClientRect();
      const [left, top, right, bottom] = [x, y, x + width, y + height].map((side) => Math.round(side * devicePixelRatio));
      void ipc.placeMaximizeButton({ x: left!, y: top!, width: right! - left!, height: bottom! - top! }).catch(() => {});
    };
    update();
    window.addEventListener("resize", update);
    return () => window.removeEventListener("resize", update);
  }, []);
  useEffect(() => {
    if (!IS_WINDOWS) return;
    const stop = ipc.onMaximizeButton((next) => {
      setState(next);
      // Whatever closes on a press elsewhere has to hear of this one too.
      if (next === "down") maximize.current?.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    });
    return () => void stop.then((off) => off(), () => {});
  }, []);
  useEffect(moveByTopBar, []);
  if (IS_MAC) return null;
  const names = [
    t("ย่อหน้าต่าง", "Minimize"),
    isMaximized ? t("คืนขนาดเดิม", "Restore") : t("ขยายเต็มจอ", "Maximize"),
    t("ปิดหน้าต่าง", "Close window"),
  ];
  const line = { fill: "none", stroke: "currentColor", strokeWidth: 1, "aria-hidden": true, width: 10, height: 10, viewBox: "0 0 10 10" } as const;
  return (
    <div className="wb">
      <button aria-label={names[0]} title={names[0]} onClick={() => void getCurrentWindow().minimize()}>
        <svg {...line}>
          <path d="M0 5.5h10" />
        </svg>
      </button>
      <button
        ref={maximize}
        className={state}
        aria-label={names[1]}
        // On Windows the snap layouts show here instead.
        title={IS_WINDOWS ? undefined : names[1]}
        onClick={() => void getCurrentWindow().toggleMaximize()}
      >
        <svg {...line}>{isMaximized ? <path d="M.5 2.5h7v7h-7zM2.5 2.5v-2h7v7h-2" /> : <path d="M.5.5h9v9h-9z" />}</svg>
      </button>
      <button className="cl" aria-label={names[2]} title={names[2]} onClick={() => void getCurrentWindow().close()}>
        <svg {...line}>
          <path d="M.5.5l9 9M9.5.5l-9 9" />
        </svg>
      </button>
    </div>
  );
}
