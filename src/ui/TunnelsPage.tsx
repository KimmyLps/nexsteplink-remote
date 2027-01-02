import { Copy, Pencil, Plus } from "lucide-react";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import type { Tunnel } from "../ipc/bindings/Tunnel";
import { entrance } from "../lib/tunnels";
import { isTunnelOn, movePort, signInForTunnel, startTunnel, toggleTunnel, tunnelLook, tunnelsOn } from "../state/automation";
import { errorText } from "../state/errors";
import { vpnName } from "../state/vpns";
import { serverName } from "../state/sessions";
import { say, set, tr, useStore, useText, type State } from "../state/store";
import { Empty, IconButton } from "./parts";
import { Route } from "./Route";

export function newTunnel(serverId?: string): void {
  set({ palette: false, screen: "tunnels", dialog: { kind: "tunnel", tunnel: null, serverId } });
}

export function TunnelsPage() {
  const t = useText();
  const tunnels = useStore((state) => state.tunnels);
  const hasServers = useStore((state) => state.servers.length > 0);
  const on = useStore(tunnelsOn);
  const count = on > 0 ? t(`เปิดอยู่ ${on} จาก ${tunnels.length} `, `${on} of ${tunnels.length} on. `) : "";
  return (
    <section className="page">
      <div className="row" style={{ flexWrap: "wrap", gap: 12 }}>
        <div className="grow col" style={{ gap: 4, minWidth: 260 }}>
          <h1>{t("Tunnel", "Tunnels")}</h1>
          <p className="mut">
            {count}
            {t(
              "เปิดให้เฉพาะ localhost เครื่องอื่นในเครือข่ายเข้าไม่ได้ และไม่ต้องเปิดเทอร์มินัลค้างไว้",
              "Open on localhost only, so other machines cannot use them. No terminal has to stay open.",
            )}
          </p>
        </div>
        <button className="btn" disabled={!hasServers} onClick={() => newTunnel()}>
          <Plus size={15} />
          {t("สร้าง tunnel", "New tunnel")}
        </button>
      </div>
      {tunnels.length > 0 ? (
        <div className="col tuns">
          {tunnels.map((tunnel) => (
            <TunnelRow key={tunnel.id} tunnel={tunnel} />
          ))}
        </div>
      ) : (
        <Empty
          title={t("ยังไม่มี tunnel", "No tunnels yet")}
          detail={
            hasServers
              ? t(
                  "ใช้ต่อฐานข้อมูลหรือเว็บที่เปิดไว้เฉพาะในเซิร์ฟเวอร์ โดยไม่ต้องเปิดพอร์ตสู่อินเทอร์เน็ต",
                  "Reach a database or site that only listens inside a server, without opening it to the internet.",
                )
              : t("เพิ่มเซิร์ฟเวอร์ก่อน แล้วค่อยสร้าง tunnel ผ่านเครื่องนั้น", "Add a server first, then make a tunnel through it.")
          }
        />
      )}
    </section>
  );
}

/** The state in words, and its tone. */
function describe(state: State, tunnel: Tunnel): [string, string] {
  const { look, status } = tunnelLook(state, tunnel.id);
  const reason = status?.error && errorText(status.error);
  const { listenPort } = tunnel;
  switch (look) {
    case "on":
      if (reason) return [tr(`เปิดอยู่ แต่ครั้งล่าสุดไปไม่ถึง: ${reason}`, `On, but the last try did not get through. ${reason}`), "y"];
      return [tr("เปิดอยู่", "On"), "ok"];
    case "starting":
      return [tr("กำลังเปิด", "Starting"), "mut"];
    case "retrying":
      return [tr("สายหลุด กำลังต่อใหม่เอง", "Lost the connection, reconnecting"), "y"];
    case "signIn":
      return [tr(`ต้องเข้าสู่ระบบ ${serverName(tunnel.serverId)} ก่อน`, `Sign in to ${serverName(tunnel.serverId)} first`), "y"];
    case "failed":
      if (status?.error?.code === "TUNNEL_PORT_IN_USE") {
        return tunnel.kind === "remote"
          ? [tr(`พอร์ต ${listenPort} บนเซิร์ฟเวอร์ถูกใช้อยู่`, `Port ${listenPort} on the server is in use`), "err"]
          : [tr(`พอร์ต ${listenPort} บนเครื่องนี้ถูกใช้อยู่`, `Port ${listenPort} on this computer is in use`), "err"];
      }
      return [reason ?? tr("เปิดไม่สำเร็จ", "Could not start"), "err"];
    case "off":
      return [tr("ปิดอยู่", "Off"), "mut"];
  }
}

export function TunnelSwitch({ tunnel }: { tunnel: Tunnel }) {
  const t = useText();
  const on = useStore((state) => isTunnelOn(tunnelLook(state, tunnel.id).look));
  return (
    <button
      className={`tgl ${on ? "on" : ""}`}
      role="switch"
      aria-checked={on}
      aria-label={t(`เปิดหรือปิด ${tunnel.name}`, `Turn ${tunnel.name} on or off`)}
      onClick={() => toggleTunnel(tunnel.id)}
    >
      <i />
    </button>
  );
}

function TunnelRow({ tunnel }: { tunnel: Tunnel }) {
  const t = useText();
  const state = useStore();
  const { look, status } = tunnelLook(state, tunnel.id);
  const [text, tone] = describe(state, tunnel);
  const error = look === "failed" ? status?.error : null;
  const lockedVpn = error && ["VPN_EXPIRED", "VPN_SIGN_IN_NEEDED"].includes(error.code) ? error.vpnId : null;
  const free = look === "failed" && status?.error?.details?.kind === "freePort" ? status.error.details.port : null;
  const copied = entrance(tunnel);
  const copy = () =>
    void writeText(copied).then(
      () => say(t(`คัดลอก ${copied} แล้ว`, `Copied ${copied}`)),
      () => {},
    );
  const fix = { height: 28, alignSelf: "flex-start", marginTop: 5 };
  return (
    <div className="tun">
      <TunnelSwitch tunnel={tunnel} />
      <div className="col" style={{ minWidth: 0, gap: 1 }}>
        <b className="cut" title={tunnel.name}>{tunnel.name}</b>
        <span className={tone} role="status">{text}</span>
        {tunnel.startWithApp && (
          <span className="mut" style={{ fontSize: 12 }}>{t("เปิดเองพร้อมโปรแกรม", "Starts with the app")}</span>
        )}
        {lockedVpn && (
          <button className="btn" style={fix} onClick={() => void startTunnel(tunnel.id)}>
            {t(`เปิด VPN ${vpnName(lockedVpn)}`, `Turn on VPN ${vpnName(lockedVpn)}`)}
          </button>
        )}
        {look === "signIn" && (
          <button className="btn" style={fix} onClick={() => signInForTunnel(tunnel)}>
            {t("เชื่อมต่อ", "Connect")}
          </button>
        )}
        {free !== null && (
          <button className="btn" style={fix} onClick={() => void movePort(tunnel, free)}>
            {t(`ใช้พอร์ต ${free} แทน`, `Use port ${free} instead`)}
          </button>
        )}
      </div>
      <Route route={tunnel} serverId={tunnel.serverId} look={look} />
      <div className="row" style={{ gap: 2, justifyContent: "flex-end" }}>
        <IconButton label={t(`คัดลอก ${copied}`, `Copy ${copied}`)} onClick={copy}>
          <Copy size={16} />
        </IconButton>
        <IconButton label={t(`แก้ไข ${tunnel.name}`, `Edit ${tunnel.name}`)} onClick={() => set({ dialog: { kind: "tunnel", tunnel } })}>
          <Pencil size={15} />
        </IconButton>
      </div>
    </div>
  );
}
