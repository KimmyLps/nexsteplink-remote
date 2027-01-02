import { Pencil, Plus } from "lucide-react";
import { useEffect, useState } from "react";
import type { VpnView } from "../ipc/bindings/VpnView";
import { ENVIRONMENTS } from "../lib/format";
import { authText, duration, isVpnUp, sharedNetwork, VPN_KINDS, type VpnLook } from "../lib/vpns";
import { errorText } from "../state/errors";
import { get, set, tr, useStore, useText, type State } from "../state/store";
import { goToVpnQuestion, readVpnStatuses, startVpn, toggleVpn, vpnLook, vpnUses } from "../state/vpns";
import { showPane } from "../state/sessions";
import { Empty, IconButton } from "./parts";

const POLL_MS = 5000;

const ROUTES: Record<VpnLook, string> = {
  on: "on",
  starting: "busy",
  asking: "retry",
  retrying: "retry",
  expired: "retry",
  failed: "err",
  off: "off",
};

export function newVpn(): void {
  set({ palette: false, screen: "vpn", dialog: { kind: "vpn", vpn: null } });
}

export function VpnPage() {
  const t = useText();
  const state = useStore();
  const { vpns } = state;
  const isAnyUp = vpns.some(({ id }) => isVpnUp(vpnLook(state, id)));
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    if (!isAnyUp) return;
    const look = () => void readVpnStatuses().then(() => setNow(Date.now()));
    look();
    const timer = setInterval(look, POLL_MS);
    return () => clearInterval(timer);
  }, [isAnyUp]);
  const on = vpns.filter(({ id }) => vpnLook(state, id) === "on").length;
  const shared = sharedNetwork(vpns.map((vpn) => ({ name: vpn.name, networks: networksOf(state, vpn) })));
  return (
    <section className="page">
      <div className="row" style={{ flexWrap: "wrap", gap: 12 }}>
        <div className="grow col" style={{ gap: 4, minWidth: 260 }}>
          <h1>VPN</h1>
          <p className="mut">
            {on > 0 && t(`เปิดอยู่ ${on} จาก ${vpns.length} `, `${on} of ${vpns.length} on. `)}
            {t(
              "เปิดพร้อมกันได้หลายตัว และเปิดให้เองเมื่อเชื่อมต่อเซิร์ฟเวอร์ที่ต้องใช้",
              "Several can be on at once, and each turns on by itself when a server needs it.",
            )}
          </p>
        </div>
        <button className="btn" onClick={newVpn}>
          <Plus size={15} />
          {t("เพิ่ม VPN", "Add VPN")}
        </button>
      </div>
      {vpns.length > 0 ? (
        <>
          <div className="col tuns">
            {vpns.map((vpn) => (
              <VpnRow key={vpn.id} vpn={vpn} now={now} />
            ))}
          </div>
          {shared && (
            <p style={{ maxWidth: "76ch" }}>
              {t(
                `${listed(shared.names, " และ ")} ใช้ช่วงที่อยู่ ${shared.network} เหมือนกัน เปิดพร้อมกันได้ เพราะแต่ละเซิร์ฟเวอร์ไปตาม VPN ที่เลือกไว้เท่านั้น`,
                `${listed(shared.names, " and ")} use the same address range, ${shared.network}. They can be on together, because each server only goes through the VPN you picked for it.`,
              )}
            </p>
          )}
          <p className="mut" style={{ maxWidth: "76ch" }}>
            {t(
              "VPN เหล่านี้อยู่ในโปรแกรมนี้เท่านั้น จึงไม่ต้องใช้สิทธิ์ผู้ดูแลเครื่อง และเบราว์เซอร์หรือโปรแกรมอื่นไม่ผ่าน VPN ไปด้วย ถ้าโปรแกรมอื่นต้องเข้าเครื่องหลัง VPN ให้สร้าง tunnel แล้วต่อที่ localhost",
              "These VPNs live inside this app only, so they need no admin rights, and your browser and other programs do not go through them. If another program must reach a server behind a VPN, create a tunnel and connect it to localhost.",
            )}{" "}
            <button className="lnk" style={{ textDecoration: "underline" }} onClick={() => set({ screen: "tunnels" })}>
              {t("ไปที่ Tunnel", "Go to Tunnels")}
            </button>
          </p>
        </>
      ) : (
        <Empty
          title={t("ต่อ VPN จากในโปรแกรมนี้ได้เลย", "Connect your VPNs from inside this app")}
          detail={t(
            "รองรับ WireGuard, OpenVPN และ FortiGate แล้วเลือกให้แต่ละเซิร์ฟเวอร์ว่าจะผ่านตัวไหน",
            "WireGuard, OpenVPN and FortiGate. Then pick which one each server goes through.",
          )}
        >
          <button className="btn pri" onClick={newVpn}>{t("เพิ่ม VPN", "Add VPN")}</button>
        </Empty>
      )}
    </section>
  );
}

const listed = (names: string[], and: string) => names.slice(0, -1).join(", ") + and + names.at(-1);

/** What the gateway said this time, or else what the file says. */
function networksOf(state: State, { id, summary }: VpnView): string[] {
  const given = state.vpnStatuses[id]?.networks ?? [];
  return given.length ? given : summary.networks;
}

/** The state in words, and its tone. */
function describe(state: State, { id, kind }: VpnView, now: number): [string, string] {
  const status = state.vpnStatuses[id];
  const it = status?.state;
  switch (it?.kind) {
    case "on": {
      const time = duration(now - it.since, tr);
      const reply = status?.lastReply;
      // Only WireGuard stays silent when the gateway is gone.
      if (kind === "wireguard" && reply != null) {
        return [tr(`เปิดอยู่ ${time} ตอบล่าสุด ${duration(reply * 1000, tr)}ก่อน`, `On for ${time}, last reply ${duration(reply * 1000, tr)} ago`), "ok"];
      }
      return [tr(`เปิดอยู่ ${time}`, `On for ${time}`), "ok"];
    }
    case "starting":
      return [tr("กำลังเปิด", "Turning on"), "mut"];
    case "asking":
      return [tr("รอคุณเข้าระบบ", "Waiting for you to sign in"), "y"];
    case "retrying":
      return [tr(`หลุด กำลังต่อใหม่ ครั้งที่ ${it.tries}`, `Dropped, reconnecting, try ${it.tries}`), "y"];
    case "expired":
      return [tr("หมดเวลาเข้าระบบ", "Sign-in expired"), "y"];
    case "failed":
      return [errorText(it.error), "err"];
    default:
      return [tr("ปิดอยู่", "Off"), "mut"];
  }
}

function VpnRow({ vpn, now }: { vpn: VpnView; now: number }) {
  const t = useText();
  const state = useStore();
  const { id, name, kind, auth, gateway } = vpn;
  const look = vpnLook(state, id);
  const isUp = isVpnUp(look);
  const [text, tone] = describe(state, vpn, now);
  const servers = state.servers.filter((server) => server.vpnId === id);
  const { ranchers } = vpnUses(state, id);
  const networks = networksOf(state, vpn);
  const address = look === "on" || look === "retrying" ? state.vpnStatuses[id]?.address : null;
  const fixes: Partial<Record<VpnLook, [string, () => void]>> = {
    asking: [t("เข้าระบบ", "Sign in"), () => goToVpnQuestion(id, showPane)],
    expired: [t("เข้าระบบอีกครั้ง", "Sign in again"), () => startVpn(id)],
    failed: [t("ดูวิธีแก้", "See what to do"), () => set({ dialog: { kind: "vpnSignIn", vpnId: id } })],
  };
  const fix = vpn.hasKey || kind === "forti_ssl" || vpn.ike?.proof === "certificate" ? fixes[look] : undefined;
  const edit = () => set({ dialog: { kind: "vpn", vpn } });
  const small = { fontSize: 12.5 };
  return (
    <div className="tun vpn">
      <button
        className={`tgl ${isUp ? "on" : ""}`}
        role="switch"
        aria-checked={isUp}
        aria-label={t(`เปิดหรือปิด VPN ${name}`, `Turn VPN ${name} on or off`)}
        onClick={() => toggleVpn(vpn)}
      >
        <i />
      </button>
      <div className="col" style={{ minWidth: 0 }}>
        <b className="wrap">{name}</b>
        <span className="mut" style={small}>
          {VPN_KINDS[kind]}
          {auth !== "key" && `, ${authText(auth, t)}`}
        </span>
        <span className={tone} role="status">{text}</span>
        {vpn.startsWithApp && <span className="mut" style={small}>{t("เปิดเองพร้อมโปรแกรม", "Starts with the app")}</span>}
        {fix && (
          <button className="btn" style={{ height: 28, alignSelf: "flex-start", marginTop: 5 }} onClick={fix[1]}>
            {fix[0]}
          </button>
        )}
        {!fix && !isUp && !vpn.hasKey && kind !== "forti_ssl" && vpn.ike?.proof !== "certificate" && (
          <button className="btn" style={{ height: 28, alignSelf: "flex-start", marginTop: 5 }} onClick={edit}>
            {vpn.ike ? t("ใส่ pre-shared key", "Enter the pre-shared key") : t("ใส่ไฟล์", "Add its file")}
          </button>
        )}
      </div>
      <div className={`rt vrt ${ROUTES[look]}`}>
        <span className="rtn" style={{ flex: "none" }}>
          <b>{t("เครื่องนี้", "This computer")}</b>
          {address && <span className="mono">{address}</span>}
        </span>
        <i className="cbl" />
        <span className="rtn">
          <b className="mono" style={{ whiteSpace: "normal" }}>{gateway}</b>
          {networks.slice(0, 3).map((network) => (
            <span key={network} className="mono mut" style={{ display: "block" }}>
              {network === "0.0.0.0/0" ? t("ทุกที่อยู่", "Every address") : network}
            </span>
          ))}
          {networks.length > 3 && (
            <span className="mut" title={networks.slice(3).join("\n")}>{t(`และอีก ${networks.length - 3} ช่วง`, `and ${networks.length - 3} more`)}</span>
          )}
        </span>
        <i className="cbl" />
        <span className="vus">
          {servers.map(({ id, name, environment }) => (
            <button
              key={id}
              className={`rtm ${ENVIRONMENTS[environment].tape}`}
              onClick={() => set({ screen: "servers", selectedServer: id })}
            >
              {name}
            </button>
          ))}
          {ranchers.length > 0 && (
            <button className="rtn" onClick={() => showRancher(ranchers[0]!.id)}>Rancher</button>
          )}
          {!servers.length && !ranchers.length && <span className="mut">{t("ยังไม่มีเซิร์ฟเวอร์ที่ใช้", "No server uses it yet")}</span>}
        </span>
      </div>
      <IconButton label={t(`แก้ไข ${name}`, `Edit ${name}`)} onClick={edit}>
        <Pencil size={15} />
      </IconButton>
    </div>
  );
}

function showRancher(id: string): void {
  const { rancherPlace, clusters } = get();
  const place = rancherPlace?.startsWith(`${id}/`) ? rancherPlace : `${id}/${clusters[id]?.[0]?.id ?? ""}`;
  set({ screen: "rancher", rancherPlace: place, selectedWorkload: null });
}
