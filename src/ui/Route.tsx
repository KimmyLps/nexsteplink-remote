import { Shield } from "lucide-react";
import { Fragment, type ReactNode } from "react";
import type { Environment } from "../ipc/bindings/Environment";
import type { TunnelRoute } from "../ipc/bindings/TunnelRoute";
import { ENVIRONMENTS } from "../lib/format";
import { address } from "../lib/tunnels";
import type { TunnelLook } from "../state/automation";
import { serverName } from "../state/sessions";
import { environmentOf, useStore, useText } from "../state/store";

const LOOKS: Record<TunnelLook, string> = {
  on: "on",
  starting: "busy",
  retrying: "retry",
  failed: "err",
  signIn: "off",
  off: "off",
};

/** The server's end of a cable, in the colour of its environment. */
export function ServerEnd({ serverId, children }: { serverId: string; children?: ReactNode }) {
  const environment = useStore((state) => environmentOf(state, serverId));
  return (
    <span className={`rtm ${ENVIRONMENTS[environment].tape}`}>
      <b className="cut">{serverName(serverId)}</b>
      {children}
    </span>
  );
}

export type DrawnRoute = Pick<TunnelRoute, "kind"> & { listenPort: number | null; target: { host: string; port: number | null } | null };

/** A tunnel as a cable between this computer, the server and what it reaches. */
export function Route({ route, serverId, look }: { route: DrawnRoute; serverId: string; look: TunnelLook }) {
  const t = useText();
  const { kind, listenPort, target } = route;
  const isRemote = kind === "remote";
  const listens = address("localhost", listenPort ?? "…");
  const reaches = target ? address(target.host || "localhost", target.port ?? "…") : t("ทุกปลายทาง", "Any address");
  return (
    <div className={`rt ${LOOKS[look]} ${isRemote ? "rev" : ""}`}>
      <span className="rtn">
        <b>{t("เครื่องนี้", "This computer")}</b>
        <span className="mono">{isRemote ? reaches : listens}</span>
      </span>
      <i className="cbl" />
      <ServerEnd serverId={serverId}>{isRemote && <span className="mono">{listens}</span>}</ServerEnd>
      {!isRemote && (
        <>
          <i className="cbl s" />
          <span className="rtn mono" title={reaches}>{reaches}</span>
        </>
      )}
    </div>
  );
}

export type HopState = "planned" | "waiting" | "working" | "asking" | "done" | "failed";

const HOP_CLASSES: Record<HopState, string> = { planned: "pl", waiting: "wt", working: "nw", asking: "st", done: "dn", failed: "bd" };

export interface Hop {
  id: string;
  name: string;
  environment: Environment;
  state: HopState;
  text: string;
  /** The cable that leads to it, when that is in another state than the machine. */
  cable?: HopState;
}

/** The way to a server through other machines, as one cable from this computer. */
export function Hops({ hops, vpn }: { hops: Hop[]; vpn?: { name: string; state: HopState } }) {
  const t = useText();
  const vpnTexts: Record<HopState, string> = {
    planned: "",
    waiting: t("รอ", "Waiting"),
    working: t("กำลังเปิด", "Turning on"),
    asking: t("รอคุณ", "Needs you"),
    done: t("VPN เปิดแล้ว", "VPN on"),
    failed: t("ไม่ผ่าน", "Stopped"),
  };
  return (
    <ol className="rt hopr" aria-label={t("เส้นทางการเชื่อมต่อ", "Connection route")}>
      <li className="hop">
        <span className="rtn">
          <b className="cut">{t("เครื่องนี้", "This computer")}</b>
        </span>
      </li>
      {vpn && (
        <>
          <li className={`cbl ${HOP_CLASSES[vpn.state]}`} aria-hidden="true" />
          <li className={`hop vp ${HOP_CLASSES[vpn.state]}`} aria-current={["working", "asking", "failed"].includes(vpn.state) ? "step" : undefined}>
            <span className="rtn vpg">
              <Shield size={13} />
              <b className="cut" title={vpn.name}>VPN {vpn.name}</b>
            </span>
            <small>{vpnTexts[vpn.state]}</small>
          </li>
        </>
      )}
      {hops.map(({ id, name, environment, state, text, cable = state }) => {
        const { tape } = ENVIRONMENTS[environment];
        return (
          <Fragment key={id}>
            <li className={`cbl ${HOP_CLASSES[cable]}`} aria-hidden="true" />
            <li
              className={`hop ${tape} ${HOP_CLASSES[state]}`}
              aria-current={["working", "asking", "failed"].includes(state) ? "step" : undefined}
            >
              <span className={`rtm ${tape}`}>
                <b className="cut" title={name}>{name}</b>
              </span>
              <small>{text}</small>
            </li>
          </Fragment>
        );
      })}
    </ol>
  );
}
