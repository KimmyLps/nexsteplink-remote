// The part of the VPN page for programs outside the app.
import { Copy, Database, Globe, Pencil, Plus } from "lucide-react";
import type { Destination } from "../ipc/bindings/Destination";
import { BROWSERS, DESTINATION_KINDS } from "../lib/destinations";
import { chosenBrowser, copyForProgram, farAddress, localAddress, openSite, retryPort, withVpn } from "../state/destinations";
import { set, tr, useStore, useText, type State } from "../state/store";
import { goToVpnQuestion, vpnLook, vpnOf } from "../state/vpns";
import { showPane } from "../state/sessions";
import { IconButton } from "./parts";

export function Destinations() {
  const t = useText();
  const destinations = useStore((state) => state.destinations);
  const hasVpns = useStore((state) => state.vpns.length > 0);
  const hasSites = useStore((state) => [...state.destinations.filter(({ kind }) => kind === "web"), ...state.ranchers].some(({ vpnId }) => vpnId));
  const browsers = useStore((state) => state.browsers);
  const browser = useStore(chosenBrowser);
  if (!hasVpns && !destinations.length) return null;
  return (
    <section className="prt">
      <div className="row" style={{ flexWrap: "wrap", gap: 12 }}>
        <div className="grow col" style={{ gap: 4, minWidth: 260 }}>
          <h2>{t("ให้โปรแกรมอื่นใช้ VPN", "Let other programs use a VPN")}</h2>
          <p className="mut" style={{ maxWidth: "76ch" }}>
            {t(
              "เพิ่ม DB หรือเว็บที่อยู่หลัง VPN ครั้งเดียว แล้วโปรแกรม DB หรือเบราว์เซอร์ในเครื่องนี้จะเข้าได้ตลอดที่เปิด Nex Remote ไว้",
              "Add a database or website behind a VPN once. Your database program or browser can then reach it while Nex Remote is open.",
            )}
          </p>
        </div>
        <button className="btn" disabled={!hasVpns} onClick={() => set({ dialog: { kind: "destination", destination: null } })}>
          <Plus size={15} />
          {t("เพิ่มปลายทาง", "Add a destination")}
        </button>
      </div>
      {hasSites && browsers.length > 1 && (
        <div className="row" style={{ flexWrap: "wrap" }}>
          <span>{browser ? t(`เว็บหลัง VPN เปิดด้วย ${BROWSERS[browser]}`, `Websites behind a VPN open in ${BROWSERS[browser]}`) : t("ยังไม่ได้เลือกเบราว์เซอร์สำหรับเว็บหลัง VPN", "No browser picked for websites behind a VPN")}</span>
          <button className="lnk" style={{ textDecoration: "underline" }} onClick={() => set({ dialog: { kind: "browsers", page: null } })}>
            {browser ? t("เปลี่ยนเบราว์เซอร์", "Change browser") : t("เลือกเบราว์เซอร์", "Pick a browser")}
          </button>
        </div>
      )}
      {destinations.length > 0 && (
        <>
          <div className="col tuns">
            {destinations.map((destination) => (
              <Row key={destination.id} destination={destination} />
            ))}
          </div>
          <p className="mut" style={{ maxWidth: "76ch" }}>
            {t("ที่อยู่ 127.0.0.1 ใช้ได้เฉพาะในเครื่องนี้ คนอื่นในเครือข่ายเข้าไม่ได้", "127.0.0.1 works on this computer only. Nobody else on your network can use it.")}
          </p>
        </>
      )}
    </section>
  );
}

/** The state in words, its tone, and the look of the route. */
function describe(state: State, { id, kind, vpnId, localPort }: Destination): [string, string, string] {
  const vpn = vpnOf(state, vpnId);
  const status = state.destinationStatuses[id];
  if (!vpn) return [tr("VPN ที่ใช้ถูกลบไปแล้ว เลือกใหม่", "Its VPN is gone. Pick another."), "err", "err"];
  if (status?.isTaken) return [tr(`โปรแกรมอื่นใช้พอร์ต ${localPort} อยู่`, `Another program holds port ${localPort}`), "err", "err"];
  const count = status?.connections ?? 0;
  switch (vpnLook(state, vpnId)) {
    case "on":
      if (kind === "web" && state.browserWindows[vpnId]?.isSilent) return [tr("หน้าต่างยังไม่ได้ผ่าน VPN", "Its window has not used the VPN yet"), "y", "retry"];
      if (kind === "web" && state.browserWindows[vpnId]?.isOpen) return [tr("หน้าต่างเบราว์เซอร์เปิดอยู่", "Its browser window is open"), "ok", "on"];
      return [count ? tr(`ใช้อยู่ ${count} การเชื่อมต่อ`, `${count} ${count === 1 ? "connection" : "connections"} in use`) : tr("พร้อมใช้", "Ready"), "ok", "on"];
    case "starting":
      return [tr("กำลังเปิด VPN", "Turning on the VPN"), "mut", "busy"];
    case "retrying":
      return [tr("VPN หลุด กำลังต่อใหม่", "The VPN dropped, reconnecting"), "y", "retry"];
    case "asking":
      return [tr(`VPN ${vpn.name} รอคุณเข้าระบบ`, `VPN ${vpn.name} is waiting for you to sign in`), "y", "retry"];
    default:
      if (status?.isKeptOff) return [tr(`คุณปิด VPN ${vpn.name} ไว้ เปิดก่อนแล้วต่อใหม่`, `You turned VPN ${vpn.name} off. Turn it on, then connect again.`), "y", "off"];
      return [
        vpn.auth === "key" && kind !== "web" ? tr(`VPN ${vpn.name} จะเปิดเองเมื่อมีการใช้`, `VPN ${vpn.name} turns on by itself when used`) : tr(`VPN ${vpn.name} ปิดอยู่`, `VPN ${vpn.name} is off`),
        "mut",
        "off",
      ];
  }
}

function Row({ destination }: { destination: Destination }) {
  const t = useText();
  const state = useStore();
  const { id, name, kind, vpnId, localPort } = destination;
  const vpn = vpnOf(state, vpnId);
  const isWeb = kind === "web";
  const isTaken = !!state.destinationStatuses[id]?.isTaken;
  const [text, tone, route] = describe(state, destination);
  const look = vpnLook(state, vpnId);
  const edit = () => set({ dialog: { kind: "destination", destination } });
  const copies = t(`คัดลอก ${localAddress(destination)}`, `Copy ${localAddress(destination)}`);
  const canTurnOn = vpn && !isWeb && !isTaken && (vpn.auth !== "key" || state.destinationStatuses[id]?.isKeptOff) && ["off", "expired", "failed"].includes(look);
  return (
    <div className="tun vpn dst">
      <span className="dic">{isWeb ? <Globe size={20} /> : <Database size={20} />}</span>
      <div className="col" style={{ minWidth: 0 }}>
        <b className="wrap">{name}</b>
        <span className="mut" style={{ fontSize: 12.5 }}>{isWeb ? t("เว็บ", "Website") : DESTINATION_KINDS[kind].name}</span>
        <span className={tone} role="status">{text}</span>
      </div>
      <div className="col dway" style={{ gap: 8, minWidth: 0 }}>
        <div className={`rt vrt ${route}`}>
          {isWeb ? (
            <span className="rtn">{t("หน้าต่างเบราว์เซอร์แยก", "Separate browser window")}</span>
          ) : (
            <button className="rtn cpa" aria-label={copies} title={copies} onClick={() => void copyForProgram(localAddress(destination))}>
              <b className="mono">{localAddress(destination)}</b>
              <Copy size={14} />
            </button>
          )}
          <i className="cbl" />
          <span className="rtn">{vpn ? `VPN ${vpn.name}` : t("ไม่มี VPN", "No VPN")}</span>
          <i className="cbl" />
          <span className="rtn mono">{farAddress(destination)}</span>
        </div>
        {isTaken && (
          <p className="mut">
            {t(
              `ปิดโปรแกรมที่ใช้พอร์ต ${localPort} แล้วลองอีกครั้ง หรือเปลี่ยนพอร์ตที่นี่ แล้วแก้ในโปรแกรมของคุณให้ตรงกัน`,
              `Close the program that holds port ${localPort} and try again, or change the port here and then in your own program too.`,
            )}
          </p>
        )}
      </div>
      <div className="row dac">
        {isTaken && <button className="btn" onClick={() => retryPort(destination)}>{t("ลองอีกครั้ง", "Try again")}</button>}
        {canTurnOn && <button className="btn" onClick={() => withVpn(vpnId, () => {})}>{t("เปิด VPN", "Turn on VPN")}</button>}
        {look === "asking" && vpn && <button className="btn" onClick={() => goToVpnQuestion(vpnId, showPane)}>{t("เข้าระบบ", "Sign in")}</button>}
        {!vpn ? (
          <button className="btn" onClick={edit}>{t("เลือก VPN", "Pick a VPN")}</button>
        ) : isWeb ? (
          <button className="btn" onClick={() => openSite(destination)}>{t("เปิดเว็บ", "Open")}</button>
        ) : (
          <button className="btn" onClick={() => set({ dialog: { kind: "destinationUse", id } })}>{t("วิธีใช้และทดสอบ", "How to use and test")}</button>
        )}
        <IconButton label={t(`แก้ไข ${name}`, `Edit ${name}`)} onClick={edit}>
          <Pencil size={15} />
        </IconButton>
      </div>
    </div>
  );
}
