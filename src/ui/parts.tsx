import { Check, Minus, X } from "lucide-react";
import { useEffect, useRef, type ReactNode } from "react";
import type { ServerView } from "../ipc/bindings/ServerView";
import type { Environment } from "../ipc/bindings/Environment";
import type { ServerTag } from "../ipc/bindings/ServerTag";
import { ENVIRONMENTS } from "../lib/format";
import { groupTree, NO_GROUP } from "../lib/groups";
import { activeTab, get, serverOf, set, useStore, useText, type Pane, type PaneStatus, type State } from "../state/store";

export function Tape({ environment, short }: { environment: Environment | "local"; short?: boolean }) {
  const { tape, short: brief, name } = ENVIRONMENTS[environment];
  return <span className={`tape ${tape}`}>{short ? brief : name}</span>;
}

const LEDS: Record<PaneStatus, string> = {
  idle: "",
  closed: "",
  connecting: "busy",
  ready: "ready",
  unknownHost: "ask",
  credential: "ask",
  prompt: "ask",
  changedHost: "fail",
  revokedHost: "fail",
  failed: "fail",
};

export function Led({ status }: { status: PaneStatus }) {
  const t = useText();
  const names: Record<string, string> = {
    "": t("ไม่ได้เชื่อมต่อ", "Not connected"),
    busy: t("กำลังเชื่อมต่อ", "Connecting"),
    ready: t("เชื่อมต่ออยู่", "Connected"),
    ask: t("รอคุณตอบ", "Waiting for you"),
    fail: t("เชื่อมต่อไม่ได้", "Couldn't connect"),
  };
  const kind = LEDS[status];
  return <i className={`led ${kind}`} role="img" aria-label={names[kind]} />;
}

/** The most telling status among a server's sessions. */
export function overallStatus(panes: Pane[]): PaneStatus {
  for (const led of ["ready", "busy", "ask", "fail"]) {
    const pane = panes.find((pane) => LEDS[pane.status] === led);
    if (pane) return pane.status;
  }
  return "idle";
}

export function serverStatus(state: State, serverId: string): PaneStatus {
  return overallStatus(Object.values(state.panes).filter((pane) => pane.serverId === serverId));
}

export function IconButton(props: {
  label: string;
  onClick: () => void;
  children: ReactNode;
  className?: string;
  pressed?: boolean;
  disabled?: boolean;
}) {
  return (
    <button
      type="button"
      className={`ico ${props.className ?? ""} ${props.pressed ? "on" : ""}`}
      aria-label={props.label}
      title={props.label}
      aria-pressed={props.pressed}
      disabled={props.disabled}
      onClick={props.onClick}
    >
      {props.children}
    </button>
  );
}

export function Segments<T extends string>(props: {
  label: string;
  value: T;
  options: [T, string][];
  onChange: (value: T) => void;
  className?: string;
}) {
  return (
    <div className={`seg ${props.className ?? ""}`} role="group" aria-label={props.label}>
      {props.options.map(([value, name]) => (
        <button
          key={value}
          type="button"
          className={value === props.value ? "on" : ""}
          aria-pressed={value === props.value}
          onClick={() => props.onChange(value)}
        >
          {name}
        </button>
      ))}
    </div>
  );
}

export function TagDot({ color }: { color: string | null }) {
  return <i className="dot" style={{ background: color ?? "var(--mut)" }} />;
}

export function TagName({ tag }: { tag: ServerTag }) {
  return (
    <span className="tg">
      <TagDot color={tag.color} />
      <span className="cut">{tag.name}</span>
    </span>
  );
}

/** The groups as options, indented by depth. `root` names the choice of no group. */
export function GroupOptions({ root, skip }: { root: string; skip?: string }) {
  const groups = useStore((state) => state.groups);
  return (
    <>
      <option value={NO_GROUP}>{root}</option>
      {groupTree(groups, skip).map(({ group, depth }) => (
        <option key={group.id} value={group.id}>
          {"\u2003".repeat(depth) + group.name}
        </option>
      ))}
    </>
  );
}

export type CheckState = "all" | "some" | "none";

export function CheckMark({ state }: { state: CheckState }) {
  return (
    <span className={`cb ${state === "none" ? "" : "on"}`}>
      {state === "all" && <Check size={13} strokeWidth={3} />}
      {state === "some" && <Minus size={13} strokeWidth={3} />}
    </span>
  );
}

export const ARIA_CHECKED = { all: true, some: "mixed", none: false } as const;

/** Closes the open overlay, or returns to the dialog a question was asked from. */
export function closeOverlays(): void {
  set(({ dialog }) => ({
    dialog: (dialog?.kind === "question" && dialog.question.back) || null,
    palette: false,
  }));
}

const FOCUSABLE = "button:not([tabindex='-1']):not(:disabled), input:not(:disabled), textarea, select";

/**
 * Keeps the keyboard inside, focuses `data-autofocus`, and closes on Escape. One that `isLight` holds nothing
 * typed that could be lost, so a press outside closes it too.
 */
export function Modal(props: { label: string; children: ReactNode; className?: string; alert?: boolean; width?: number; isLight?: boolean; onClose?: () => void }) {
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const before = document.activeElement;
    const place = () => {
      const state = get();
      return `${state.screen} ${activeTab(state)?.focus}`;
    };
    const opened = place();
    box.current?.querySelector<HTMLElement>("[data-autofocus]")?.focus();
    return () => {
      // After moving to another pane, the old terminal must not take what is typed next.
      if (place() === opened && before instanceof HTMLElement && before.isConnected) before.focus();
    };
  }, []);
  return (
    <div
      className="ov"
      onPointerDown={(event) => {
        const isOutside = event.target instanceof Node && !box.current?.contains(event.target);
        if (props.isLight && isOutside) closeOverlays();
      }}
    >
      <div className="ovd" data-moves-window />
      <div
        ref={box}
        className={`dlg ${props.className ?? ""}`}
        style={{ maxWidth: props.width }}
        role={props.alert ? "alertdialog" : "dialog"}
        aria-modal="true"
        aria-label={props.label}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.preventDefault();
            (props.onClose ?? closeOverlays)();
          }
          if (event.key !== "Tab") return;
          const items = [...event.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE)];
          const index = items.indexOf(document.activeElement as HTMLElement);
          const leaving = event.shiftKey ? index <= 0 : index === items.length - 1;
          if (leaving && items.length) {
            event.preventDefault();
            items.at(event.shiftKey ? -1 : 0)!.focus();
          }
        }}
      >
        {props.children}
      </div>
    </div>
  );
}

export function CloseButton() {
  const t = useText();
  return (
    <IconButton label={t("ปิด", "Close")} onClick={closeOverlays}>
      <X size={16} />
    </IconButton>
  );
}

export function useServer(serverId: string | null) {
  return useStore((state) => serverOf(state, serverId));
}

/** What a page shows when it has nothing to list: why, and what to do next. */
export function Empty(props: { title: string; detail?: string; children?: ReactNode }) {
  return (
    <div className="empt">
      <h2>{props.title}</h2>
      {props.detail && <p>{props.detail}</p>}
      {props.children && (
        <div className="row" style={{ flexWrap: "wrap" }}>
          {props.children}
        </div>
      )}
    </div>
  );
}

/** Servers as options, with their environments. All of them unless told which. */
export function ServerOptions({ servers }: { servers?: ServerView[] }) {
  const all = useStore((state) => state.servers);
  return (servers ?? all).map(({ id, name, environment }) => (
    <option key={id} value={id}>
      {name} ({ENVIRONMENTS[environment].name})
    </option>
  ));
}
