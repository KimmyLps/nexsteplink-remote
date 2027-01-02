import { Activity, Box, CodeXml, Columns2, FolderOpen, Power, RadioTower, X } from "lucide-react";
import { useEffect, useRef, type CSSProperties } from "react";
import { ENVIRONMENTS } from "../lib/format";
import { passedNames } from "../lib/jumps";
import { vpnTo } from "../lib/vpns";
import { closePane, connect, disconnect, focusPane, openBeside, paneName } from "../state/sessions";
import { flipKeep, openLeft } from "../state/kept";
import { paneMark } from "../state/pods";
import { openMonitor } from "../state/monitor";
import { activeTab, environmentOf, say, serverOf, set, useStore, useText, type Pane } from "../state/store";
import { themeVariables } from "../terminal/looks";
import { isAskedInPane, vpnLook, vpnOf } from "../state/vpns";
import { terminals } from "../terminal/terminals";
import { Broadcast } from "./Broadcast";
import { ConnectPanel } from "./ConnectPanel";
import { EditView } from "./EditView";
import { FilesPanel } from "./FilesPanel";
import { FilesView } from "./FilesView";
import { HeldMark, KeptStrips } from "./KeptWork";
import { MonitorStrip } from "./MonitorStrip";
import { IconButton, Led, useServer } from "./parts";
import { PodEndedBar, PodFilesNote, PodPanel, podPlaceText } from "./PodPane";
import { SnippetPanel } from "./SnippetsPage";

export function Workspace() {
  const t = useText();
  const tab = useStore(activeTab);
  const panes = useStore((state) => state.panes);
  const edits = useStore((state) => state.edits);
  const dock = useStore((state) => state.dock);
  const broadcasting = useStore((state) => state.broadcasting);
  if (!tab) return null;
  const contents = tab.panes.flatMap((id) => panes[id] ?? []);
  const edited = contents.find((pane) => pane.kind === "edit");
  if (edited) {
    const edit = edits[edited.id];
    return edit && <EditView key={edited.id} pane={edited} edit={edit} />;
  }
  const files = contents.find((pane) => pane.kind === "files");
  if (files) {
    if (files.status === "ready") return <FilesView key={files.id} pane={files} />;
    return (
      <div className="work">
        <div className="panes">
          <PaneFrame pane={files} focused last={false} />
        </div>
      </div>
    );
  }
  const server = panes[tab.focus]?.serverId;
  const toggle = (name: "files" | "snippets") => set({ dock: dock === name ? null : name });
  return (
    <>
      <div className={`work ${dock ? "dk" : ""}`}>
        <div
          className="panes"
          style={{ gridTemplateColumns: contents.length > 1 ? "repeat(2, minmax(0, 1fr))" : "minmax(0, 1fr)" }}
        >
          {contents.map((pane, index) => (
            <PaneFrame key={pane.id} pane={pane} focused={pane.id === tab.focus} last={index === 2 && contents.length === 3} />
          ))}
        </div>
        {broadcasting && <Broadcast key={tab.id} panes={contents} />}
      </div>
      {dock === "files" && <FilesPanel />}
      {dock === "snippets" && <SnippetPanel />}
      <div className="rail" role="toolbar" aria-label={t("เครื่องมือ", "Tools")}>
        <IconButton label={t("ไฟล์", "Files")} pressed={dock === "files"} onClick={() => toggle("files")}>
          <FolderOpen size={19} />
        </IconButton>
        <IconButton label={t("คำสั่งที่บันทึก", "Snippets")} pressed={dock === "snippets"} onClick={() => toggle("snippets")}>
          <CodeXml size={19} />
        </IconButton>
        <IconButton
          label={t("ส่งหลายเครื่อง", "Broadcast")}
          pressed={broadcasting}
          onClick={() => set({ broadcasting: !broadcasting })}
        >
          <RadioTower size={19} />
        </IconButton>
        {server && (
          <>
            <IconButton label={t("สถานะเครื่อง", "Monitor")} onClick={() => openMonitor(server, "overview")}>
              <Activity size={19} />
            </IconButton>
            <IconButton label="Docker" onClick={() => openMonitor(server, "docker")}>
              <Box size={19} />
            </IconButton>
          </>
        )}
      </div>
    </>
  );
}

function PaneFrame({ pane, focused, last }: { pane: Pane; focused: boolean; last: boolean }) {
  const t = useText();
  const server = useServer(pane.serverId);
  const environment = useStore((state) => (pane.pod ? paneMark(state, pane) : environmentOf(state, pane.serverId)));
  const { tape, name } = environment ? ENVIRONMENTS[environment] : { tape: "none", name: t("ยังไม่ระบุ", "Not marked") };
  const title = paneName(pane);
  const passed = useStore((state) => passedNames(state.servers, pane.serverId));
  const vpn = useStore((state) => (pane.pod ? undefined : vpnOf(state, vpnTo(state.servers, pane.serverId))));
  const isAsked = useStore((state) => isAskedInPane(state, pane));
  const isTerminal = pane.kind === "terminal";
  // A terminal that has run once keeps showing its text; anything it needs is asked on top.
  const showsTerminal = isTerminal && (pane.status === "ready" || pane.status === "closed");
  return (
    <section
      className={`pane ${tape} ${focused ? "foc" : ""} ${last ? "wide" : ""} ${pane.away ? "net" : ""}`}
      aria-label={title}
      onPointerDown={() => focusPane(pane.id)}
    >
      <div className="ph">
        <div className="nm">
          <Led status={isAsked ? "prompt" : pane.status} />
          {title}
          <span style={{ fontWeight: 500 }}>{name}</span>
        </div>
        <span className="mut grow cut">
          {pane.pod && podPlaceText(pane.pod)}
          {!pane.pod && (server ? `${server.username}@${server.hostname}` : t("shell ของเครื่องคุณ", "your own shell"))}
          {vpn && t(` ผ่าน VPN ${vpn.name}`, ` through VPN ${vpn.name}`)}
          {passed && vpn && `, ${passed}`}
          {passed && !vpn && t(` ผ่าน ${passed}`, ` through ${passed}`)}
        </span>
        {pane.kept && pane.status === "ready" && <HeldMark />}
        {pane.status === "ready" && (server || pane.pod) && (
          <IconButton label={t("ตัดการเชื่อมต่อ", "Disconnect")} onClick={() => disconnect(pane.id)}>
            <Power size={15} />
          </IconButton>
        )}
        {isTerminal && (
          <IconButton
            label={t("แบ่งจอ", "Split")}
            onClick={() => {
              focusPane(pane.id);
              openBeside(pane.serverId, pane.pod);
            }}
          >
            <Columns2 size={15} />
          </IconButton>
        )}
        <IconButton label={t("ปิดช่องนี้", "Close pane")} onClick={() => closePane(pane.id)}>
          <X size={14} />
        </IconButton>
      </div>
      {isTerminal && <TerminalScreen paneId={pane.id} hidden={!showsTerminal} focused={focused && pane.status === "ready"} />}
      {vpn && pane.status === "ready" && <VpnDropStrip vpnId={vpn.id} name={vpn.name} />}
      {isTerminal && pane.status === "ready" && <OnConnectStrip pane={pane} />}
      {isTerminal && server && <KeptStrips pane={pane} />}
      {isTerminal && server && pane.status === "ready" && <MonitorStrip server={server.id} paneId={pane.id} />}
      {pane.pod && pane.status === "ready" && !pane.knowsPodFiles && <PodFilesNote paneId={pane.id} />}
      {!showsTerminal && (pane.pod ? <PodPanel pane={pane} target={pane.pod} /> : <ConnectPanel pane={pane} />)}
      {pane.status === "closed" && !pane.away && isTerminal && (pane.pod ? <PodEndedBar pane={pane} target={pane.pod} /> : <EndedBar pane={pane} />)}
    </section>
  );
}

function TerminalScreen({ paneId, hidden, focused }: { paneId: string; hidden: boolean; focused: boolean }) {
  const inner = useRef<HTMLDivElement>(null);
  const theme = useStore((state) => state.settings.terminal.theme);
  useEffect(() => {
    return terminals.attach(paneId, inner.current!);
  }, [paneId]);
  useEffect(() => {
    if (focused) terminals.focus(paneId);
    else terminals.blur(paneId);
  }, [focused, paneId]);
  // Hidden without `display: none`, so the terminal knows its size before the session opens.
  const place: CSSProperties = hidden ? { position: "absolute", inset: "32px 0 0", visibility: "hidden" } : {};
  return (
    <div className="term" style={{ ...(themeVariables(theme) as CSSProperties), ...place }}>
      <div ref={inner} />
    </div>
  );
}

/** The terminal stays as it is while the VPN comes back, and carries on if it does in time. */
function VpnDropStrip({ vpnId, name }: { vpnId: string; name: string }) {
  const t = useText();
  const state = useStore((state) => state.vpnStatuses[vpnId]?.state);
  if (state?.kind !== "retrying") return null;
  return (
    <div className="bstrip off row" role="status">
      <i className="led ask" />
      <b>{t(`VPN ${name} หลุด`, `VPN ${name} dropped`)}</b>
      <span className="grow">
        {t(
          `กำลังต่อใหม่ ครั้งที่ ${state.tries} ถ้า VPN ให้เข้าระบบใหม่ เซสชันนี้จะปิด`,
          `Reconnecting, try ${state.tries}. If the VPN asks for a new sign-in, this session closes.`,
        )}
      </span>
    </div>
  );
}

function EndedBar({ pane }: { pane: Pane }) {
  const t = useText();
  const isLocal = pane.serverId === null;
  const left = useStore((state) => state.left).find((item) => pane.isLeft && item.id === pane.kept);
  const vpn = useStore((state) => vpnOf(state, vpnTo(state.servers, pane.serverId)));
  const isVpnOn = useStore((state) => vpn !== undefined && vpnLook(state, vpn.id) === "on");
  const holdsNext = useStore((state) => serverOf(state, pane.serverId)?.keepsWork ?? false);
  if (pane.isLeft && left) {
    const name = paneName(pane);
    return (
      <div className="foot row" style={{ flexDirection: "row", flexWrap: "wrap" }}>
        <p className="grow" style={{ minWidth: 180 }}>
          {left.isRunning
            ? t(`ตัดการเชื่อมต่อแล้ว งานยังทำอยู่บน ${name}`, `Disconnected. The work carries on at ${name}.`)
            : t(`งานบน ${name} เสร็จแล้ว`, `The work on ${name} has finished`)}
        </p>
        <button className="btn pri" onClick={() => openLeft(left)}>
          {left.isRunning ? t("กลับเข้าไป", "Go back in") : t("ดูผล", "See the result")}
        </button>
      </div>
    );
  }
  const lost = pane.error && !isLocal ? pane.work : null;
  let text = t("การเชื่อมต่อปิดแล้ว ข้อความด้านบนยังอยู่ครบ", "Session ended. Everything above is kept.");
  if (isLocal) text = t("shell นี้จบแล้ว ข้อความด้านบนยังอยู่ครบ", "This shell has ended. Everything above is kept.");
  if (pane.error) text = t("การเชื่อมต่อหลุด ข้อความด้านบนยังอยู่ครบ", "Connection lost. Everything above is kept.");
  if (lost !== null) {
    const command = lost || t("คำสั่งที่รันอยู่", "the running command");
    text = t(
      `สายหลุด ${command} หยุดไปพร้อมกัน ตรวจก่อนว่าทำไปถึงไหนแล้วค่อยรันใหม่`,
      `The connection dropped and ${command} stopped with it. Check how far it got before you run it again.`,
    );
  }
  let again = isLocal ? t("เปิด shell ใหม่", "Restart shell") : t("เชื่อมต่อใหม่", "Reconnect");
  if (vpn && pane.vpnEnd) {
    const isExpired = pane.vpnEnd === "expired";
    const reason = isExpired
      ? t(`VPN ${vpn.name} หมดเวลาเข้าระบบ เซสชันนี้จึงหยุด`, `The ${vpn.name} VPN sign-in expired, so this session stopped.`)
      : t(`ปิด VPN ${vpn.name} แล้ว เซสชันนี้จึงหยุด`, `VPN ${vpn.name} is off, so this session stopped.`);
    const command = lost || t("คำสั่งที่รันอยู่", "the running command");
    text =
      lost === null
        ? t(`${reason} ข้อความด้านบนยังอยู่ครบ`, `${reason} Everything above is kept.`)
        : t(
            `${reason} ${command} หยุดไปพร้อมกัน ตรวจก่อนว่าทำไปถึงไหนแล้วค่อยรันใหม่`,
            `${reason} So did ${command}. Check how far it got before you run it again.`,
          );
    if (!isVpnOn) again = isExpired ? t("เข้าระบบ VPN แล้วต่อใหม่", "Sign in and reconnect") : t("เปิด VPN แล้วต่อใหม่", "Turn it on and reconnect");
  }
  return (
    <div className="foot row" style={{ flexDirection: "row", flexWrap: "wrap" }}>
      <p className="grow" style={{ minWidth: 180 }}>
        {text}
        {pane.exitCode !== null && pane.exitCode !== 0 && ` (exit ${pane.exitCode})`}
      </p>
      {lost !== null && !holdsNext && pane.serverId && (
        <button className="btn" onClick={() => void flipKeep(pane.serverId!)}>
          {t("ให้งานทำต่อเมื่อสายหลุด", "Keep work running through drops")}
        </button>
      )}
      <button className="btn pri" onClick={() => void connect(pane.id)}>
        {again}
      </button>
    </div>
  );
}

/** Which of the server's own commands is running, with a way to stop the rest. */
function OnConnectStrip({ pane }: { pane: Pane }) {
  const t = useText();
  const run = pane.onConnect;
  if (!run) return null;
  const { commands, sent, status } = run;
  const isWaiting = status === "waiting";
  if (!isWaiting && (status !== "running" || !sent)) return null;
  const height = { height: 26, padding: "0 10px" };
  const stop = () => {
    terminals.stopOnConnect(pane.id);
    terminals.focus(pane.id);
    if (sent < commands.length) say(t("หยุดแล้ว คำสั่งที่เหลือจะไม่รัน", "Stopped. The remaining commands will not run."));
  };
  return (
    <div className="bstrip" role="status">
      <i className={`led ${isWaiting ? "ask" : "busy"}`} />
      <span className="cut">
        {isWaiting
          ? t("ยังไม่เห็น prompt กลับมา คำสั่งถัดไปรออยู่", "The prompt has not come back. Next in line:")
          : t(`กำลังรันคำสั่งเริ่มต้น ${sent} จาก ${commands.length}`, `Running start command ${sent} of ${commands.length}`)}
      </span>
      <span className="mono mut cut grow">{commands[isWaiting ? sent : sent - 1]}</span>
      {isWaiting && (
        <button
          className="btn"
          style={height}
          onClick={() => {
            terminals.sendNextOnConnect(pane.id);
            terminals.focus(pane.id);
          }}
        >
          {t("ส่งคำสั่งถัดไป", "Send the next one")}
        </button>
      )}
      <button className="btn" style={height} onClick={stop}>
        {t("หยุด", "Stop")}
      </button>
    </div>
  );
}
