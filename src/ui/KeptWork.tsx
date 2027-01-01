// Work that goes on at a server without a connection: the switch, the strips in a terminal and the list of
// what was left.
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { Activity, X } from "lucide-react";
import { useState } from "react";
import type { KeepCheck } from "../ipc/bindings/KeepCheck";
import { asAppError } from "../ipc/client";
import { ENVIRONMENTS } from "../lib/format";
import { errorText } from "../state/errors";
import { checkAgain, comeBack, flipKeep, openLeft, stopLeft, told } from "../state/kept";
import { addTab, connect, newPane, serverName } from "../state/sessions";
import { get, patchPane, say, serverOf, set, tr, useStore, useText, type LeftItem, type Pane } from "../state/store";
import { openTerminals } from "../terminal/open";
import { closeOverlays, IconButton, Modal, Tape } from "./parts";

const LINGER = "loginctl enable-linger";

export function KeepSection({ serverId }: { serverId: string }) {
  const t = useText();
  const on = useStore((state) => serverOf(state, serverId)?.keepsWork ?? false);
  const check = useStore((state) => state.keepChecks[serverId]);
  const [isBusy, setBusy] = useState(false);
  const flip = () => {
    setBusy(true);
    void flipKeep(serverId).finally(() => setBusy(false));
  };
  let detail = t("ตอนนี้งานจะหยุดเมื่อสายหลุด", "Work stops when the connection drops");
  if (check && !check.canKeep) detail = t("ต้องติดตั้ง tmux บนเครื่องนี้ก่อน", "Needs tmux on this server first");
  if (on) {
    detail = t(
      "งานอยู่บนเซิร์ฟเวอร์ต่อแม้สายหลุดหรือปิดโปรแกรม แต่ไม่รอดถ้าเซิร์ฟเวอร์รีสตาร์ต",
      "Work stays on the server through a drop or after the app closes, but not through a server restart.",
    );
  }
  if (isBusy) detail = t("กำลังตรวจเซิร์ฟเวอร์", "Checking the server");
  const title = t("งานทำต่อเมื่อสายหลุด", "Keep work running through drops");
  return (
    <div className="row" style={{ gap: 11, alignItems: "flex-start" }}>
      <button className={`tgl ${on ? "on" : ""}`} role="switch" aria-checked={on} aria-label={title} disabled={isBusy} onClick={flip}>
        <i />
      </button>
      <span className="col grow" style={{ minWidth: 0, lineHeight: 1.45 }}>
        <b style={{ fontWeight: 600 }}>{title}</b>
        <span className="mut" style={{ fontSize: 12.5 }}>{detail}</span>
        {on && check?.endsAtLogout && <BriefNote />}
      </span>
    </div>
  );
}

function BriefNote() {
  const t = useText();
  return (
    <span className="err" style={{ fontSize: 12.5 }}>
      {t("เครื่องนี้ตั้งให้ปิดทุกงานเมื่อออกจากระบบ งานจึงไม่รอดจนกว่าจะรัน ", "This server ends all work when you sign out, so nothing survives until you run ")}
      <span className="mono">{LINGER}</span>
    </span>
  );
}

/** The app installs nothing by itself. It shows the command, and can type it into a terminal. */
export function NeedsTmuxDialog({ serverId, check }: { serverId: string; check: KeepCheck }) {
  const t = useText();
  const [error, setError] = useState<string | null>(null);
  const [isBusy, setBusy] = useState(false);
  const name = serverName(serverId);
  const command = check.install;
  const title = check.version
    ? t(`tmux บน ${name} เก่าเกินไป`, `tmux on ${name} is too old`)
    : t(`${name} ยังไม่มี tmux`, `${name} does not have tmux`);
  const open = async () => {
    const pane = newPane(serverId, "terminal");
    addTab(name, [pane]);
    await connect(pane.id);
    // The prompt follows the connection.
    setTimeout(() => {
      if (get().panes[pane.id]?.status === "ready" && command) openTerminals()?.insert(pane.id, command);
    }, 900);
  };
  const again = () => {
    setBusy(true);
    setError(null);
    checkAgain(serverId)
      .then(
        (isThere) => !isThere && setError(tr("ยังไม่พบ tmux ที่ใช้ได้บนเครื่องนี้", "There is still no usable tmux on this server")),
        (reason: unknown) => setError(errorText(asAppError(reason))),
      )
      .finally(() => setBusy(false));
  };
  return (
    <Modal label={title} width={500}>
      <div className="col" style={{ padding: "22px 24px", gap: 14 }}>
        <h1>{title}</h1>
        <p>
          {check.version
            ? t(`มีรุ่น ${check.version} แต่ต้องใช้ 2.6 ขึ้นไป`, `It has version ${check.version}, and 2.6 or later is needed.`)
            : t(
                "tmux เป็นโปรแกรมที่ดูแลงานไว้บนเซิร์ฟเวอร์ให้เมื่อสายหลุด Nex Remote ไม่ติดตั้งให้เอง คุณเป็นคนรันคำสั่งนี้",
                "tmux looks after work on the server when the connection drops. Nex Remote does not install it for you. You run this command.",
              )}
        </p>
        {command ? (
          <div className="fp mono">{command}</div>
        ) : (
          <p className="mut">{t("ติดตั้ง tmux ด้วยวิธีของระบบบนเครื่องนี้ แล้วกดตรวจอีกครั้ง", "Install tmux the way this system does, then check again.")}</p>
        )}
        {error && <p className="err" role="alert">{error}</p>}
        <div className="row" style={{ justifyContent: "flex-end", flexWrap: "wrap" }}>
          <button className="btn" onClick={closeOverlays}>{t("ปิด", "Close")}</button>
          {command && (
            <>
              <button
                className="btn"
                onClick={() => void writeText(command).then(() => say(tr("คัดลอกคำสั่งแล้ว", "Command copied")), () => {})}
              >
                {t("คัดลอก", "Copy")}
              </button>
              <button className="btn" onClick={() => void open()}>{t("เปิดเทอร์มินัลพร้อมคำสั่งนี้", "Open a terminal with it")}</button>
            </>
          )}
          <button className="btn pri" data-autofocus disabled={isBusy} onClick={again}>{t("ตรวจอีกครั้ง", "Check again")}</button>
        </div>
      </div>
    </Modal>
  );
}

/** In a pane's header. */
export function HeldMark() {
  const t = useText();
  return (
    <span className="hld" title={t("งานทำต่อบนเซิร์ฟเวอร์แม้สายหลุด", "Work carries on at the server through a drop")}>
      <Activity size={13} />
      <span>{t("งานทำต่อแม้สายหลุด", "Survives a drop")}</span>
    </span>
  );
}

const SMALL = { height: 26, padding: "0 10px" };

/** What there is to say about kept work in this pane. */
export function KeptStrips({ pane }: { pane: Pane }) {
  const t = useText();
  const left = useStore((state) => state.left).find((item) => item.serverId === pane.serverId);
  const hidden = useStore((state) => state.leftHidden).has(pane.id);
  const { away, returned, keeping, serverId } = pane;
  if (away) {
    const tries = Math.max(1, away.tries);
    return (
      <div className="bstrip off" role="status">
        <i className="led ask" />
        <span className="grow">
          {t("สายหลุด งานยังทำอยู่บนเซิร์ฟเวอร์ ", "Connection lost. The work carries on at the server. ")}
          <span className="mut">{t(`กำลังต่อใหม่ ครั้งที่ ${tries}`, `Reconnecting, try ${tries}`)}</span>
        </span>
        <button className="btn" style={SMALL} disabled={pane.attemptId !== null} onClick={() => void comeBack(pane.id)}>
          {t("ต่อใหม่ตอนนี้", "Reconnect now")}
        </button>
      </div>
    );
  }
  if (pane.status !== "ready" || !serverId) return null;
  const strips = [];
  if (returned) {
    const text = {
      same: t("ต่อกลับมาที่หน้าจอเดิมแล้ว", "Back on the same screen"),
      here: t("กลับเข้ามาที่งานเดิม", "Back in the same work"),
      gone: t("งานเดิมไม่อยู่แล้ว เปิด shell ใหม่ให้", "The earlier work is gone. This is a new shell."),
    }[returned];
    const detail = {
      same: t("ผลที่ออกระหว่างหลุดอยู่ครบด้านบน", "Everything printed while you were away is above"),
      here: t("ผลที่ออกไปแล้วอยู่ด้านบน", "What it printed is above"),
      gone: t("เซิร์ฟเวอร์อาจรีสตาร์ต หรืองานถูกปิดจากที่อื่น", "The server may have restarted, or it was ended elsewhere"),
    }[returned];
    strips.push(
      <div key="returned" className="bstrip" role="status">
        <i className={`led ${returned === "gone" ? "fail" : "ready"}`} />
        <span className="grow">{text} <span className="mut">{detail}</span></span>
        <IconButton label={t("ปิด", "Close")} onClick={() => told(pane.id, null)}>
          <X size={14} />
        </IconButton>
      </div>,
    );
  }
  if (keeping === "noTmux" || keeping === "oldTmux" || keeping === "failed" || keeping === "brief") {
    strips.push(
      <div key="keeping" className="bstrip" role="status">
        <i className="led ask" />
        <span className="grow">
          {keeping === "brief" ? (
            <BriefNote />
          ) : keeping === "failed" ? (
            t("เปิด tmux บนเครื่องนี้ไม่ได้ งานในช่องนี้จะหยุดเมื่อสายหลุด", "tmux did not start on this server, so work here stops when the connection drops")
          ) : (
            t("เครื่องนี้ไม่มี tmux ที่ใช้ได้ งานในช่องนี้จะหยุดเมื่อสายหลุด", "This server has no usable tmux, so work here stops when the connection drops")
          )}
        </span>
        {(keeping === "noTmux" || keeping === "oldTmux") && (
          <button className="btn" style={SMALL} onClick={() => void howToInstall(serverId)}>{t("วิธีติดตั้ง", "How to install it")}</button>
        )}
        <IconButton label={t("ปิด", "Close")} onClick={() => patchPane(pane.id, { keeping: null })}>
          <X size={14} />
        </IconButton>
      </div>,
    );
  }
  if (left && !hidden) {
    strips.push(
      <div key="left" className="bstrip" role="status">
        <i className={`led ${left.isRunning ? "busy" : "ready"}`} />
        <span className="grow">
          {left.isRunning
            ? t("มีงานค้างไว้บนเครื่องนี้ ", "Work was left on this server ")
            : t("งานที่ค้างไว้บนเครื่องนี้เสร็จแล้ว ", "Work left on this server is done ")}
          <span className="mono mut" style={{ overflowWrap: "anywhere" }}>{left.command ?? left.folder}</span>
        </span>
        <button className="btn" style={SMALL} onClick={() => openLeft(left)}>{left.isRunning ? t("กลับเข้าไป", "Go back in") : t("ดูผล", "See the result")}</button>
        <IconButton label={t("ปิด", "Close")} onClick={() => set(({ leftHidden }) => ({ leftHidden: new Set([...leftHidden, pane.id]) }))}>
          <X size={14} />
        </IconButton>
      </div>,
    );
  }
  return strips.length > 0 ? <>{strips}</> : null;
}

async function howToInstall(serverId: string): Promise<void> {
  await checkAgain(serverId).then(
    (isThere) => {
      const check = get().keepChecks[serverId];
      if (!isThere && check) set({ dialog: { kind: "needsTmux", serverId, check } });
    },
    (reason: unknown) => say(errorText(asAppError(reason))),
  );
}

/** What was left running on servers, or has finished there and waits to be read. */
export function LeftList() {
  const t = useText();
  const left = useStore((state) => state.left);
  if (!left.length) return null;
  return (
    <div className="box col" style={{ gap: 12 }}>
      <h2>{t("งานที่ค้างไว้บนเซิร์ฟเวอร์", "Work left on servers")}</h2>
      {left.map((item) => (
        <LeftRow key={item.id} item={item} />
      ))}
    </div>
  );
}

function LeftRow({ item }: { item: LeftItem }) {
  const t = useText();
  const environment = useStore((state) => serverOf(state, item.serverId)?.environment ?? "production");
  const clock = item.startedAt === null ? null : startText(item.startedAt);
  return (
    <div className="lft">
      <i className={`led ${item.isRunning ? "busy" : "ready"}`} />
      <Tape environment={environment} />
      <div className="col" style={{ minWidth: 0, lineHeight: 1.45 }}>
        <span className="mono" style={{ fontSize: 13, overflowWrap: "anywhere" }}>{item.command ?? item.folder}</span>
        <span className="mut" style={{ fontSize: 12.5 }}>
          {serverName(item.serverId)} ({ENVIRONMENTS[environment].name}){" "}
          <span className={item.isRunning ? "" : "ok"}>
            {!item.isRunning
              ? t("เสร็จแล้ว", "Finished")
              : clock
                ? t(`ทำงานอยู่ เริ่ม ${clock}`, `Running since ${clock}`)
                : t("ทำงานอยู่", "Running")}
          </span>
        </span>
      </div>
      <button className="btn" onClick={() => openLeft(item)}>{item.isRunning ? t("กลับเข้าไป", "Go back in") : t("ดูผล", "See the result")}</button>
      <button className="btn ghost" onClick={() => stopLeft(item)}>{item.isRunning ? t("หยุดงาน", "Stop it") : t("ปิดทิ้ง", "Discard")}</button>
    </div>
  );
}

function startText(at: number): string {
  const { language } = get().settings.appearance;
  const date = new Date(at);
  const isToday = date.toDateString() === new Date().toDateString();
  const options: Intl.DateTimeFormatOptions = { hour: "2-digit", minute: "2-digit", hour12: false };
  return date.toLocaleString(language === "th" ? "th-TH" : "en-GB", isToday ? options : { day: "numeric", month: "short", ...options });
}
