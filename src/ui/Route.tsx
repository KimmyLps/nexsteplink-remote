import type { ReactNode } from "react";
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
