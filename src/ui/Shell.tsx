import {
  ArrowLeftRight,
  Cable,
  CloudDownload,
  Code,
  FolderSync,
  KeyRound,
  Plus,
  Search,
  Server,
  Settings,
  Ship,
  ShipWheel,
  Shield,
  SquareTerminal,
  Sun,
  TextAlignStart,
  X,
} from "lucide-react";
import { useEffect, useRef } from "react";
import { ENVIRONMENTS } from "../lib/format";
import { trackLabel } from "../lib/release";
import type { VpnLook } from "../lib/vpns";
import { tunnelsOn } from "../state/automation";
import { changeSettings } from "../state/data";
import { paneMark } from "../state/pods";
import { findTrack, openRelease, runToShow } from "../state/release";
import { isInRound, openRound } from "../state/round";
import { closeTab, openServer, showPane, showTab } from "../state/sessions";
import { activeTab, environmentOf, focusedPane, isOpenTransfer, serverOf, set, useStore, useText, type Screen } from "../state/store";
import { openUpdate } from "../state/updates";
import { goToVpnQuestion, isAskedInPane, vpnLook } from "../state/vpns";
import { BellButton } from "./Bell";
import { MarkTape } from "./Rollout";
import { IconButton, Led, overallStatus, serverStatus, Tape } from "./parts";

export const PALETTE_KEY = navigator.userAgent.includes("Mac") ? "⌘K" : "Ctrl Shift K";

export function openPalette(): void {
  set({ palette: true, dialog: null });
}

export function TopBar() {
  const t = useText();
  const state = useStore();
  const { tabs, panes, screen } = state;
  const active = useRef<HTMLDivElement>(null);
  useEffect(() => {
    active.current?.scrollIntoView({ block: "nearest", inline: "nearest" });
  }, [state.activeTab, tabs.length]);
  return (
    <header className="top" data-moves-window>
      <div className="brand">
        <svg width="24" height="24" viewBox="44 44 168 168" aria-hidden="true">
          <path d="M60 196V60h36l56 86v50h-14L96 131v65z" fill="var(--acc)" />
          <rect x="159" y="60" width="37" height="136" rx="4" fill="var(--prod)" />
        </svg>
        <span>Nex Remote</span>
      </div>
      <div className="tabs">
        {tabs.map((tab) => {
          const contents = tab.panes.flatMap((id) => panes[id] ?? []);
          const current = (screen === "tabs" || screen === "monitor") && tab.id === state.activeTab;
          return (
            <div key={tab.id} ref={current ? active : undefined} className={`tab ${current ? "on" : ""}`}>
              <button onClick={() => showTab(tab.id)} aria-current={current ? "page" : undefined}>
                <Led status={contents.some((pane) => isAskedInPane(state, pane)) ? "prompt" : overallStatus(contents)} />
                <span className="cut">
                  {tab.title}
                  {contents[0]?.kind === "files" && t(" ไฟล์", " files")}
                </span>
                {contents[0]?.pod ? (
                  <MarkTape mark={paneMark(state, contents[0])} short />
                ) : (
                  <Tape environment={environmentOf(state, contents[0]?.serverId ?? null)} short />
                )}
              </button>
              <IconButton className="x" label={t("ปิดแท็บ", "Close tab")} onClick={() => closeTab(tab.id)}>
                <X size={13} />
              </IconButton>
            </div>
          );
        })}
        <div style={{ alignSelf: "center", marginLeft: 4 }}>
          <IconButton label={t("เปิดแท็บใหม่", "New tab")} onClick={openPalette}>
            <Plus size={18} />
          </IconButton>
        </div>
      </div>
      {state.hasUpdate && (
        <button
          className="btn update"
          title={t("มีเวอร์ชันใหม่ กดเพื่อไปอัปเดตใน Microsoft Store", "A new version is ready. Update it in the Microsoft Store.")}
          onClick={openUpdate}
        >
          <CloudDownload size={16} />
          <span>{t("มีอัปเดต", "Update")}</span>
        </button>
      )}
      <BellButton />
      <button className="find" onClick={openPalette}>
        <Search size={15} />
        <span className="grow cut">{t("ไปที่ หรือสั่งงาน", "Go to or run")}</span>
        <span className="kbd">{PALETTE_KEY}</span>
      </button>
    </header>
  );
}

export function Sidebar() {
  const t = useText();
  const state = useStore();
  const pages: [Screen, string, typeof Server][] = [
    ["servers", t("เซิร์ฟเวอร์", "Servers"), Server],
    ["snippets", t("คำสั่งที่บันทึก", "Snippets"), Code],
    ["vpn", "VPN", Shield],
    ["tunnels", t("Tunnel", "Tunnels"), Cable],
    ["sync", t("ซิงก์โฟลเดอร์", "Folder sync"), FolderSync],
    ["release", t("ออกเวอร์ชัน", "Releases"), Ship],
    ["rancher", "Rancher", ShipWheel],
    ["logs", "Log", TextAlignStart],
    ["credentials", t("รหัสและคีย์", "Credentials"), KeyRound],
    ["settings", t("ตั้งค่า", "Settings"), Settings],
  ];
  const parents: Partial<Record<Screen, Screen>> = { look: "settings", notify: "settings", move: "settings", config: "release", import: "servers" };
  const current = parents[state.screen] ?? state.screen;
  const pinned = state.servers.filter((server) => server.isPinned);
  return (
    <nav className="side" aria-label={t("เมนูหลัก", "Main")}>
      {pages.map(([screen, name, Icon]) => (
        <button
          key={screen}
          className={`nav ${current === screen ? "on" : ""}`}
          aria-current={current === screen ? "page" : undefined}
          title={name}
          onClick={() => set({ screen })}
        >
          <Icon size={18} />
          <span>{name}</span>
        </button>
      ))}
      <button className="nav" title={t("เทอร์มินัลเครื่องนี้", "This computer")} onClick={() => openServer(null)}>
        <SquareTerminal size={18} />
        <span>{t("เทอร์มินัลเครื่องนี้", "This computer")}</span>
      </button>
      {pinned.length > 0 && <div className="sideh">{t("ปักหมุดไว้", "Pinned")}</div>}
      {pinned.map((server) => (
        <button key={server.id} className="nav pinrow" title={server.hostname} onClick={() => openServer(server.id)}>
          <Led status={serverStatus(state, server.id)} />
          <span className="grow cut">{server.name}</span>
          <Tape environment={server.environment} short />
        </button>
      ))}
    </nav>
  );
}

export function StatusBar({ light }: { light: boolean }) {
  const t = useText();
  const state = useStore();
  const pane = activeTab(state) ? focusedPane(state) : undefined;
  // The monitor screen is about one server, whichever pane is behind it.
  const serverId = state.screen === "monitor" ? state.monitorServer : pane?.serverId;
  const server = serverOf(state, serverId ?? null);
  const connected = new Set(
    Object.values(state.panes).flatMap((pane) => (pane.status === "ready" && pane.serverId ? pane.serverId : [])),
  ).size;
  const open = Object.values(state.transfers).filter(isOpenTransfer);
  const tunnels = tunnelsOn(state);
  let text = t(`เชื่อมต่ออยู่ ${connected} เซิร์ฟเวอร์`, connected === 1 ? "1 server connected" : `${connected} servers connected`);
  if (server) text = `${server.username}@${server.hostname}`;
  else if (pane?.pod) text = `${pane.pod.workload.namespace} / ${pane.pod.pod}`;
  else if (pane) text = t("เทอร์มินัลของเครื่องนี้", "Terminal on this computer");
  const environment = server ? server.environment : pane && !pane.pod && environmentOf(state, pane.serverId);
  return (
    <footer className="status">
      {!server && pane?.pod && <MarkTape mark={paneMark(state, pane)} />}
      {environment && <Tape environment={environment} />}
      <span className="cut" title={environment ? ENVIRONMENTS[environment].name : undefined}>
        {text}
      </span>
      <span className="grow" />
      {open.length > 0 && (
        <button className="row" onClick={() => open[0]?.serverId && openServer(open[0].serverId, "files")}>
          <ArrowLeftRight size={14} />
          {t(`โอนไฟล์ค้างอยู่ ${open.length}`, `Transfers open: ${open.length}`)}
        </button>
      )}
      {state.screen !== "release" && <ReleaseStatus />}
      <VpnStatusItem />
      {tunnels > 0 && (
        <button className="row" onClick={() => set({ screen: "tunnels" })}>
          <Cable size={14} />
          {t(`tunnel เปิดอยู่ ${tunnels}`, `Tunnels on: ${tunnels}`)}
        </button>
      )}
      <button
        className={`row hide-m ${state.vaultAvailable ? "" : "y"}`}
        onClick={() => set({ screen: "credentials" })}
      >
        <KeyRound size={14} />
        {state.vaultAvailable
          ? t("ที่เก็บรหัสของระบบพร้อมใช้", "System keychain ready")
          : t("ที่เก็บรหัสของระบบใช้ไม่ได้", "System keychain unavailable")}
      </button>
      <button
        className="row"
        aria-label={t("สลับธีมสว่างและมืด", "Switch light and dark")}
        onClick={() => switchTheme(light)}
      >
        <Sun size={14} />
        {light ? t("สว่าง", "Light") : t("มืด", "Dark")}
      </button>
    </footer>
  );
}

/** One that waits for the user comes first, then one in trouble, then how many are on. */
function VpnStatusItem() {
  const t = useText();
  const state = useStore();
  const find = (...looks: VpnLook[]) => state.vpns.find(({ id }) => looks.includes(vpnLook(state, id)));
  const asking = find("asking");
  const bad = asking ?? find("expired") ?? find("retrying");
  const on = state.vpns.filter(({ id }) => vpnLook(state, id) === "on").length;
  if (!bad && !on) return null;
  let text = t(`VPN เปิดอยู่ ${on}`, `VPNs on: ${on}`);
  if (asking) text = t(`VPN ${asking.name} รอคุณเข้าระบบ`, `VPN ${asking.name} waits for you to sign in`);
  else if (bad && vpnLook(state, bad.id) === "expired") text = t(`VPN ${bad.name} ต้องเข้าระบบใหม่`, `VPN ${bad.name} needs a new sign-in`);
  else if (bad) text = t(`VPN ${bad.name} กำลังต่อใหม่`, `VPN ${bad.name} reconnecting`);
  const open = () => (asking ? goToVpnQuestion(asking.id, showPane) : set({ screen: "vpn" }));
  return (
    <button className={`row ${bad ? "y" : ""}`} onClick={open}>
      <Shield size={14} />
      {text}
    </button>
  );
}

/** A release may wait for a yes while the user is on another page. */
function ReleaseStatus() {
  const t = useText();
  const run = useStore(runToShow);
  const isRound = useStore((state) => isInRound(state, run?.trackId ?? ""));
  const round = useStore((state) => state.round);
  const found = useStore((state) => findTrack(state, run?.trackId ?? null)?.track);
  const app = useStore((state) => findTrack(state, run?.trackId ?? null)?.app);
  if (round && (isRound || round.state === "asking" || round.state === "halted")) {
    const isWaiting = round.state === "asking" || run?.question != null;
    const count = round.tracks.length;
    let text = t(`กำลังออก ${count} app`, `releasing ${count} apps`);
    if (isWaiting) text = t("รอคุณ", "waiting for you");
    else if (round.state === "halted") text = t("หยุดอยู่", "stopped");
    return (
      <button className={`row ${isWaiting || round.state === "halted" ? "y" : ""}`} onClick={openRound}>
        <Ship size={14} />
        {t("ออกหลาย app", "Group release")}: {text}
      </button>
    );
  }
  if (!run || !found || !app) return null;
  const { state, tag } = run;
  const isWaiting = state === "waiting" || state === "moved" || run.question !== null;
  let text = t(`กำลังออก ${tag ?? ""}`, `releasing ${tag ?? ""}`);
  if (run.question) text = t("รอคุณตอบ", "waiting for your answer");
  else if (isWaiting) text = t("รอคุณกดไปต่อ", "waiting for you");
  else if (state === "unwell") text = t("pod ล้ม", "a pod fell over");
  else if (state === "watching") text = t(`เฝ้าดู ${tag ?? ""}`, `watching ${tag ?? ""}`);
  else if (state === "failed") text = t("หยุดอยู่", "stopped");
  else if (state === "goingBack") text = t("กำลังย้อนกลับ", "going back");
  return (
    <button className={`row ${isWaiting || state === "failed" || state === "unwell" ? "y" : ""}`} onClick={() => openRelease(run.trackId)}>
      <Ship size={14} />
      {trackLabel(app, found)}: {text}
    </button>
  );
}

export function switchTheme(light: boolean): void {
  changeSettings((settings) => ({
    ...settings,
    appearance: { ...settings.appearance, theme: light ? "dark" : "light" },
  }));
}
