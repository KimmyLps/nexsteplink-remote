// Sending saved and broadcast commands. Anything that reaches Production asks first.
import { ENVIRONMENTS } from "../lib/format";
import { openTerminals } from "../terminal/open";
import { serverName, showTab, snippetTarget } from "./sessions";
import { ask, get, say, serverOf, tr, type Pane } from "./store";

function readyTarget(): Pane | undefined {
  const pane = snippetTarget();
  if (pane?.status === "ready") return pane;
  say(tr("เชื่อมต่อเซิร์ฟเวอร์ก่อน แล้วค่อยใส่คำสั่ง", "Connect to a server first, then insert"));
  return undefined;
}

function show(pane: Pane): void {
  const tab = get().tabs.find((tab) => tab.panes.includes(pane.id));
  if (tab) showTab(tab.id, pane.id);
  openTerminals()?.focus(pane.id);
}

/** Puts the command at the prompt and leaves Enter to the user. */
export function insertCommand(command: string): void {
  const pane = readyTarget();
  if (!pane) return;
  const insert = () => {
    show(pane);
    openTerminals()?.insert(pane.id, command);
  };
  if (!openTerminals()?.runsPastedLines(pane.id, command)) return insert();
  ask({
    title: tr("คำสั่งหลายบรรทัดจะทำงานทันที", "These lines will run right away"),
    detail: tr(
      "shell นี้รันทุกบรรทัดยกเว้นบรรทัดสุดท้ายทันทีที่ใส่ โดยไม่รอให้กด Enter",
      "This shell runs every line except the last as soon as it is inserted, without waiting for Enter.",
    ),
    command,
    confirm: tr("ใส่และรัน", "Insert and run"),
    onConfirm: insert,
  });
}

export function runCommand(command: string): void {
  const pane = readyTarget();
  if (!pane) return;
  const run = () => {
    show(pane);
    openTerminals()?.run(pane.id, command);
  };
  if (serverOf(get(), pane.serverId)?.environment !== "production") return run();
  const name = serverName(pane.serverId);
  const production = ENVIRONMENTS.production.name;
  ask({
    title: tr(`รันบน ${name} ซึ่งเป็น ${production}`, `Run on ${name}, a ${production} server`),
    detail: tr("คำสั่งนี้จะทำงานทันที", "This command runs immediately."),
    command,
    confirm: tr(`รันบน ${name}`, `Run on ${name}`),
    onConfirm: run,
  });
}
