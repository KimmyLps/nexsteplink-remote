import { useState } from "react";
import { serverName } from "../state/sessions";
import { serverOf, useStore, useText, type Pane } from "../state/store";
import { terminals } from "../terminal/terminals";
import { environmentOf, Tape } from "./parts";

/** Sends one command to several panes. This computer never takes part. */
export function Broadcast({ panes }: { panes: Pane[] }) {
  const t = useText();
  const state = useStore();
  const [command, setCommand] = useState("");
  const [skipped, setSkipped] = useState<string[]>([]);
  const [confirming, setConfirming] = useState(false);
  const candidates = panes.filter((pane) => pane.status === "ready" && pane.serverId !== null);
  const targets = candidates.filter((pane) => !skipped.includes(pane.id));
  const production = targets.filter((pane) => serverOf(state, pane.serverId)?.environment === "production");
  const ready = command.trim() !== "" && targets.length > 0;
  const run = () => {
    targets.forEach((pane) => terminals.run(pane.id, command));
    setCommand("");
    setConfirming(false);
  };
  const send = () => {
    if (!ready) return;
    if (production.length) setConfirming(true);
    else run();
  };
  const runText = t(`รันบน ${targets.length} เครื่อง`, `Run on ${targets.length}`);
  return (
    <div className="cast">
      <div className="row" style={{ flexWrap: "wrap", gap: "6px 14px" }}>
        <h2>{t("ส่งคำสั่งเดียวไปหลายเครื่อง", "Send one command to many")}</h2>
        {candidates.map((pane) => (
          <label key={pane.id} className="row">
            <input
              type="checkbox"
              checked={!skipped.includes(pane.id)}
              onChange={(event) => {
                setSkipped(event.target.checked ? skipped.filter((id) => id !== pane.id) : [...skipped, pane.id]);
                // What was about to be confirmed has changed.
                setConfirming(false);
              }}
            />
            <span>{serverName(pane.serverId)}</span>
            <Tape environment={environmentOf(state, pane.serverId)} />
          </label>
        ))}
        {candidates.length < 2 && (
          <span className="mut">
            {t(
              "เพิ่มเซิร์ฟเวอร์ในแท็บนี้ได้จากช่องค้นหา เลือกแล้วกด Shift Enter",
              "To add servers to this tab, pick one in the search box and press Shift Enter",
            )}
          </span>
        )}
      </div>
      {confirming ? (
        <div className="warn" role="alertdialog" aria-label={t("ยืนยันก่อนรันบน Production", "Confirm on Production")}>
          <span className="grow" style={{ minWidth: 200 }}>
            {t(
              `กำลังจะรันบน Production ${production.length} เครื่อง:`,
              `About to run on ${production.length} Production servers:`,
            )}{" "}
            <span className="mono">{command}</span>
          </span>
          <button className="btn" onClick={run}>
            {runText}
          </button>
          <button className="btn alt" autoFocus onClick={() => setConfirming(false)}>
            {t("กลับไปแก้", "Edit")}
          </button>
        </div>
      ) : (
        <form
          className="row"
          onSubmit={(event) => {
            event.preventDefault();
            send();
          }}
        >
          <input
            className="inp mono"
            autoFocus
            spellCheck={false}
            autoCapitalize="off"
            placeholder={t("พิมพ์คำสั่ง", "Type a command")}
            aria-label={t("คำสั่งที่จะส่ง", "Command to send")}
            value={command}
            onChange={(event) => setCommand(event.target.value)}
          />
          <button className="btn pri" disabled={!ready}>
            {runText}
          </button>
        </form>
      )}
    </div>
  );
}
