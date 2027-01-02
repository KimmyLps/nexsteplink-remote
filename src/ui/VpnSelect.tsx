import { vpnTo } from "../lib/vpns";
import { useStore, useText } from "../state/store";
import { vpnName } from "../state/vpns";
import { wayTo } from "../lib/jumps";

const GONE = "gone";

/** Which VPN something goes through. One that was deleted stays chosen until the user picks another. */
export function VpnSelect(props: { value: string | null; onChange: (vpnId: string | null) => void; none: string; label?: string; isLong?: boolean }) {
  const t = useText();
  const vpns = useStore((state) => state.vpns);
  const isGone = props.value !== null && !vpns.some(({ id }) => id === props.value);
  return (
    <select
      className="inp"
      aria-label={props.label}
      value={isGone ? GONE : (props.value ?? "")}
      onChange={(event) => event.target.value !== GONE && props.onChange(event.target.value || null)}
    >
      {isGone && <option value={GONE}>{t("VPN เดิมถูกลบ เลือกใหม่", "Old VPN is gone, pick again")}</option>}
      <option value="">{props.none}</option>
      {vpns.map(({ id, name }) => (
        <option key={id} value={id}>
          {props.isLong ? t(`ผ่าน VPN ${name}`, `Through VPN ${name}`) : name}
        </option>
      ))}
    </select>
  );
}

/** The VPN of a server. Behind a jump server it is the one of the first machine on the way. */
export function ServerVpnField(props: { vpnId: string | null; jumpServerId: string | null; onChange: (vpnId: string | null) => void }) {
  const t = useText();
  const servers = useStore((state) => state.servers);
  const hasVpns = useStore((state) => state.vpns.length > 0);
  if (!hasVpns && !props.vpnId) return null;
  if (props.jumpServerId) {
    const first = wayTo(servers, props.jumpServerId)[0];
    const used = vpnTo(servers, props.jumpServerId);
    if (!first) return null;
    return (
      <div className="fld">
        <span>VPN</span>
        <p className="mut" style={{ fontWeight: 400 }}>
          {used
            ? t(`ใช้ VPN ${vpnName(used)} ตาม ${first.name}`, `Uses VPN ${vpnName(used)}, set on ${first.name}`)
            : t(`ตั้งที่ ${first.name} ซึ่งเป็นเครื่องแรกที่ไปถึง`, `Set on ${first.name}, the first machine on the way`)}
        </p>
      </div>
    );
  }
  return (
    <label className="fld">
      <span>VPN</span>
      <VpnSelect value={props.vpnId} none={t("ไม่ใช้", "None")} onChange={props.onChange} />
    </label>
  );
}
