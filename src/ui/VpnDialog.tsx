import { FileText } from "lucide-react";
import { useEffect, useState, type FormEvent, type ReactNode } from "react";
import type { IkeSettings } from "../ipc/bindings/IkeSettings";
import type { VpnAuth } from "../ipc/bindings/VpnAuth";
import type { VpnKind } from "../ipc/bindings/VpnKind";
import type { VpnReading } from "../ipc/bindings/VpnReading";
import type { VpnView } from "../ipc/bindings/VpnView";
import { asAppError, ipc } from "../ipc/client";
import { parsePort } from "../lib/tunnels";
import { authText, hasProfile, isGuessable, problemText } from "../lib/vpns";
import { attempt } from "../state/errors";
import { get, useStore, useText } from "../state/store";
import { deleteVpn, saveError, saveVpn } from "../state/vpns";
import { CloseButton, Modal, Segments } from "./parts";

const USUAL_PORTS: Partial<Record<VpnKind, number>> = { forti_ssl: 443, forti_ipsec: 500 };
const SAMPLES: Partial<Record<VpnKind, string>> = {
  wireguard: "[Interface]\nPrivateKey = …\nAddress = 10.8.0.10/32\n\n[Peer]\nPublicKey = …\nEndpoint = vpn.example.com:51820\nAllowedIPs = 10.20.0.0/16",
  openvpn: "client\ndev tun\nremote vpn.example.com 1194 udp\n<ca>\n…\n</ca>",
};
const DH_GROUPS: [number, string][] = [
  [31, "31 (Curve25519)"],
  [20, "20 (ECP 384)"],
  [19, "19 (ECP 256)"],
  [16, "16 (4096 bit)"],
  [15, "15 (3072 bit)"],
  [14, "14 (2048 bit)"],
  [5, "5 (1536 bit)"],
];
const FRESH_IKE: IkeSettings = { version: "v2", mode: "aggressive", proof: "shared_key", peerId: null, group: null, ssoPort: null };
/** Long enough to paste or type without reading each letter. */
const READ_MS = 250;

interface Props {
  vpn: VpnView | null;
  /** The gateway turned out to need another type. */
  kindTo?: "forti_ipsec";
}

export function VpnDialog({ vpn, kindTo }: Props) {
  const t = useText();
  const id = vpn?.id ?? null;
  const [kind, setKind] = useState<VpnKind>(kindTo ?? vpn?.kind ?? "wireguard");
  const [name, setName] = useState(vpn?.name ?? "");
  const [text, setText] = useState("");
  const [file, setFile] = useState<string | null>(null);
  const [reading, setReading] = useState<VpnReading | null>(null);
  const [gateway, setGateway] = useState(vpn?.gateway ?? "");
  const [port, setPort] = useState(() => {
    const own = vpn && !kindTo && USUAL_PORTS[vpn.kind] !== vpn.port ? vpn.port : null;
    return String(own ?? "");
  });
  const [auth, setAuth] = useState<VpnAuth>(vpn && vpn.auth !== "key" ? vpn.auth : "password");
  const [joinsCode, setJoinsCode] = useState(vpn?.joinsCode ?? false);
  const [username, setUsername] = useState(vpn?.username ?? "");
  const [ike, setIke] = useState<IkeSettings>(vpn?.ike ?? FRESH_IKE);
  const [ssoPort, setSsoPort] = useState(String(vpn?.ike?.ssoPort ?? ""));
  const [sharedKey, setSharedKey] = useState("");
  const [startsWithApp, setStartsWithApp] = useState(vpn?.startsWithApp ?? false);
  const [forgets, setForgets] = useState(false);
  const [uses, setUses] = useState(() => new Set(get().servers.flatMap((server) => (id && server.vpnId === id ? [server.id] : []))));
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const isFile = hasProfile(kind);
  const isSecure = kind === "forti_ipsec";
  const isSso = auth === "sso";
  const hasOldKey = vpn !== null && vpn.kind === kind && vpn.hasKey;
  const usable = reading?.result === "usable" ? reading : null;
  const signIn = usable?.auth ?? vpn?.auth ?? "key";
  // A file that only speaks of a password can still need a code behind it.
  const mayAddCode = kind === "openvpn" && signIn !== "key" && usable?.auth !== "code";
  const fileAuth: VpnAuth = !mayAddCode ? signIn : auth === "code" ? "code" : "password";
  const change = (action: () => void) => {
    action();
    setError(null);
  };
  const changeIke = (part: Partial<IkeSettings>) => change(() => setIke((current) => ({ ...current, ...part })));

  useEffect(() => {
    if (!text.trim()) return;
    let isCurrent = true;
    const timer = setTimeout(() => {
      void attempt(async () => {
        const reading = await ipc.readVpn(kind, text);
        if (isCurrent) setReading(reading);
      });
    }, READ_MS);
    return () => {
      isCurrent = false;
      clearTimeout(timer);
    };
  }, [kind, text]);

  const startOver = (kind: VpnKind) =>
    change(() => {
      setKind(kind);
      setFile(null);
      setReading(null);
    });
  const pick = () =>
    void attempt(async () => {
      const picked = await ipc.pickVpn(kind);
      if (!picked) return;
      change(() => {
        setText("");
        setFile(picked.name);
        setReading(picked.reading);
        if (!name) setName(picked.name.replace(/\.[^.]+$/, ""));
      });
    });

  const problem = (): string | null => {
    if (isFile) {
      if (reading?.result === "problem") return problemText(reading, t);
      if (!file && !text.trim() && !hasOldKey) return t("เลือกไฟล์หรือวางข้อความในไฟล์ก่อน", "Choose the file or paste its text first");
    }
    if (!name.trim()) return t("ตั้งชื่อให้ VPN นี้", "Give this VPN a name");
    if (isFile) return null;
    if (!gateway.trim()) return t("ใส่ที่อยู่ของ gateway", "Enter the gateway address");
    if (port.trim() && parsePort(port) === null) return t("พอร์ตต้องอยู่ระหว่าง 1 ถึง 65535", "Ports must be between 1 and 65535");
    if (isSecure && ike.proof === "shared_key" && !sharedKey && !hasOldKey) return t("ใส่ pre-shared key จากผู้ดูแล VPN", "Enter the pre-shared key from your VPN admin");
    if (isSecure && isSso && parsePort(ssoPort) === null) return t("ใส่พอร์ต SSO ของ gateway", "Enter the gateway’s SSO port");
    if (!isSso && !username.trim()) return t("ใส่ชื่อผู้ใช้", "Enter your user name");
    return null;
  };

  const save = async (turnsOn: boolean) => {
    const issue = problem();
    if (issue) return setError(issue);
    setSaving(true);
    try {
      if (forgets && id) await ipc.forgetVpnPassword(id);
      const key = isFile ? text.trim() && !file ? text : null : isSecure && ike.proof === "shared_key" ? sharedKey || null : null;
      await saveVpn(
        {
          id,
          content: {
            name: name.trim(),
            kind,
            gateway: isFile ? (usable?.gateway ?? gateway) : gateway.trim(),
            port: isFile ? (usable?.port ?? vpn?.port ?? 1) : (parsePort(port) ?? USUAL_PORTS[kind]!),
            auth: isFile ? fileAuth : auth,
            username: isSso || !username.trim() ? null : username.trim(),
            joinsCode,
            startsWithApp,
            ike: isSecure ? { ...ike, peerId: ike.peerId?.trim() || null, ssoPort: isSso ? parsePort(ssoPort) : null } : null,
          },
          key,
          hasFile: isFile && file !== null,
          servers: [...uses],
        },
        turnsOn,
      );
    } catch (reason) {
      setError(saveError(asAppError(reason)));
      setSaving(false);
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void save(true);
  };

  const title = vpn ? t("แก้ไข VPN", "Edit VPN") : t("เพิ่ม VPN", "Add VPN");
  const families: [VpnKind, string, string][] = [
    ["wireguard", "WireGuard", t("นำเข้าไฟล์ .conf", "Import a .conf file")],
    ["openvpn", "OpenVPN", t("นำเข้าไฟล์ .ovpn", "Import an .ovpn file")],
    ["forti_ssl", "FortiGate", t("SSL VPN หรือ IPsec", "SSL VPN or IPsec")],
  ];
  const isFamily = (one: VpnKind) => one === kind || (one === "forti_ssl" && isSecure);
  const summary = usable?.summary ?? (isFile && !reading && hasOldKey ? vpn.summary : null);
  const needsUser = !isFile || (summary !== null && signIn !== "key");
  return (
    <Modal label={title} width={640}>
      <form className="col" style={{ overflow: "auto", padding: "22px 24px", gap: 16 }} onSubmit={submit}>
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        {!vpn && (
          <div className="vks" role="group" aria-label={t("ชนิดของ VPN", "VPN type")}>
            {families.map(([value, label, detail]) => (
              <button
                key={value}
                type="button"
                className={`rtp ${isFamily(value) ? "on" : ""}`}
                aria-pressed={isFamily(value)}
                onClick={() => !isFamily(value) && startOver(value)}
              >
                <b>{label}</b>
                <span className="mut">{detail}</span>
              </button>
            ))}
          </div>
        )}
        {isFile && (
          <div className="fld">
            <div className="row" style={{ flexWrap: "wrap" }}>
              <span className="grow">
                {hasOldKey ? t("ไฟล์ใหม่ (เว้นว่างเพื่อใช้ไฟล์เดิม)", "A new file (leave empty to keep the one there is)") : t("ไฟล์ที่ได้จากผู้ดูแล VPN", "The file from your VPN admin")}
              </span>
              {file && <span className="mono mut" style={{ fontWeight: 400, overflowWrap: "anywhere" }}>{file}</span>}
              <button type="button" className="btn" onClick={pick}>
                <FileText size={15} />
                {t("เลือกไฟล์", "Choose file")} {kind === "wireguard" ? ".conf" : ".ovpn"}
              </button>
            </div>
            {!file && (
              <textarea
                className="inp mono vtxt"
                value={text}
                spellCheck={false}
                placeholder={SAMPLES[kind]}
                aria-label={t("ข้อความในไฟล์", "File text")}
                onChange={(event) =>
                  change(() => {
                    setText(event.target.value);
                    setReading(null);
                  })
                }
              />
            )}
          </div>
        )}
        {isFile && reading?.result === "problem" && !error && <p className="err" role="alert">{problemText(reading, t)}</p>}
        <label className="fld">
          <span>{t("ชื่อ", "Name")}</span>
          <input
            className="inp"
            data-autofocus={vpn ? true : undefined}
            placeholder={t("เช่น ออฟฟิศ", "For example, Office")}
            value={name}
            onChange={(event) => change(() => setName(event.target.value))}
          />
        </label>
        {summary && (
          <FileSummary
            gateway={`${usable?.gateway ?? vpn?.gateway}:${usable?.port ?? vpn?.port}`}
            summary={summary}
            auth={mayAddCode ? null : fileAuth}
          />
        )}
        {summary && mayAddCode && (
          <Choice label={t("เข้าระบบด้วย", "Sign in with")}>
            <Segments
              className="wrap"
              label={t("เข้าระบบด้วย", "Sign in with")}
              value={fileAuth}
              options={(["password", "code"] as const).map((one) => [one, authText(one, t)])}
              onChange={(auth) => change(() => setAuth(auth))}
            />
            <span className="mut" style={{ fontWeight: 400 }}>
              {t(
                "ถ้าปกติคุณพิมพ์ OTP ต่อท้ายรหัสผ่าน ให้เลือกรหัสผ่านและ OTP โปรแกรมจะถามแยกช่องแล้วต่อให้เอง",
                "If you usually type the code right behind your password, choose password and code. The app asks for them separately and joins them.",
              )}
            </span>
          </Choice>
        )}
        {!isFile && (
          <>
            <Choice label={t("แบบของ VPN", "VPN mode")}>
              <Segments
                label={t("แบบของ VPN", "VPN mode")}
                value={kind}
                options={[
                  ["forti_ssl", "SSL VPN"],
                  ["forti_ipsec", "IPsec"],
                ]}
                onChange={startOver}
              />
              {!isSecure && (
                <span className="mut" style={{ fontWeight: 400 }}>
                  {t(
                    "FortiOS 7.6.3 ขึ้นไปไม่มี SSL VPN แล้ว ถ้าเข้าไม่ได้ให้ใช้ IPsec",
                    "FortiOS 7.6.3 and later have no SSL VPN. Use IPsec if this one does not work.",
                  )}
                </span>
              )}
            </Choice>
            <div className="two" style={{ gridTemplateColumns: "minmax(0, 1fr) 110px" }}>
              <label className="fld">
                <span>Gateway</span>
                <input
                  className="inp mono"
                  placeholder="vpn.example.com"
                  spellCheck={false}
                  value={gateway}
                  onChange={(event) => change(() => setGateway(event.target.value))}
                />
              </label>
              <label className="fld">
                <span>{t("พอร์ต", "Port")}</span>
                <input
                  className="inp"
                  inputMode="numeric"
                  placeholder={String(USUAL_PORTS[kind])}
                  value={port}
                  onChange={(event) => change(() => setPort(event.target.value))}
                />
              </label>
            </div>
            {isSecure && port.trim() === "443" && (
              <p className="y">
                {t(
                  "พอร์ต 443 มักเป็นของ SSL VPN หรือหน้าเว็บ ส่วน IPsec ใช้ 500 ถ้าผู้ดูแลไม่ได้บอกให้ใช้ 443 กับ IPsec ให้เว้นช่องพอร์ตว่างไว้",
                  "Port 443 usually belongs to SSL VPN or a web page, and IPsec uses 500. Leave the port empty unless your admin said 443 is for IPsec.",
                )}
              </p>
            )}
            {isSecure && (
              <IkeForm
                ike={ike}
                sharedKey={sharedKey}
                hasOldKey={hasOldKey}
                onKey={(value) => change(() => setSharedKey(value))}
                onChange={(part) => {
                  changeIke(part);
                  if (part.version === "v1" && isSso) setAuth("password");
                }}
              />
            )}
            <Choice label={t("เข้าระบบด้วย", "Sign in with")}>
              <Segments
                className="wrap"
                label={t("เข้าระบบด้วย", "Sign in with")}
                value={auth}
                options={(["password", "code", "sso"] as const).map((one) => [one, authText(one, t)])}
                onChange={(auth) => {
                  change(() => setAuth(auth));
                  // Gateways take a browser sign-in over IPsec only this way.
                  if (auth === "sso" && isSecure) changeIke({ version: "v2" });
                }}
              />
              <span className="mut" style={{ fontWeight: 400 }}>
                {auth === "password" && t("เก็บไว้ในที่เก็บรหัสของระบบได้ จะได้ไม่ต้องใส่ทุกครั้ง", "It can be kept in the system keychain, so you do not type it each time.")}
                {auth === "code" &&
                  t("รหัสผ่านเก็บไว้ในที่เก็บรหัสของระบบได้ ส่วน OTP ถามทุกครั้งที่เปิด", "The password can be kept in the system keychain. The code is asked for each time.")}
                {isSso &&
                  t(
                    "เปิดหน้าเข้าระบบขององค์กรในเบราว์เซอร์ของเครื่อง รหัสผ่านและ OTP อยู่ที่หน้านั้น โปรแกรมไม่เห็น",
                    "Opens your organisation’s sign-in page in your own browser. The password and code stay there, and the app never sees them.",
                  )}
                {isSso && isSecure && t(" ใช้ IKEv2", " Uses IKEv2.")}
              </span>
            </Choice>
            {auth === "code" && (
              <Choice label={t("ใส่ OTP ใน FortiClient อย่างไร", "How you enter the code in FortiClient")}>
                <Segments
                  className="wrap"
                  label={t("ใส่ OTP ใน FortiClient อย่างไร", "How you enter the code in FortiClient")}
                  value={joinsCode ? "joined" : "apart"}
                  options={[
                    ["apart", t("มีช่องถามแยก", "It asks separately")],
                    ["joined", t("พิมพ์ต่อท้ายรหัสผ่าน", "Right behind the password")],
                  ]}
                  onChange={(way) => change(() => setJoinsCode(way === "joined"))}
                />
                {joinsCode && (
                  <span className="mut" style={{ fontWeight: 400 }}>
                    {t("โปรแกรมจะถามแค่ OTP แล้วต่อท้ายรหัสผ่านให้เอง", "The app only asks for the code and puts it behind your password.")}
                  </span>
                )}
              </Choice>
            )}
            {isSso && isSecure && (
              <label className="fld" style={{ maxWidth: 300 }}>
                <span>{t("พอร์ต SSO ของ gateway", "The gateway’s SSO port")}</span>
                <input
                  className="inp"
                  inputMode="numeric"
                  placeholder={t("เช่น 10443", "For example, 10443")}
                  value={ssoPort}
                  onChange={(event) => change(() => setSsoPort(event.target.value))}
                />
                <span className="mut" style={{ fontWeight: 400 }}>{t("คนละพอร์ตกับด้านบน ถามผู้ดูแล VPN", "Not the port above. Ask your VPN admin.")}</span>
              </label>
            )}
          </>
        )}
        {needsUser && !(isSso && !isFile) && (
          <label className="fld">
            <span>{isFile ? t("ชื่อผู้ใช้ (ไม่บังคับ)", "User name (optional)") : t("ชื่อผู้ใช้", "User name")}</span>
            <input
              className="inp"
              spellCheck={false}
              autoCapitalize="off"
              autoComplete="off"
              value={username}
              onChange={(event) => change(() => setUsername(event.target.value))}
            />
          </label>
        )}
        <ServerChips vpnId={id} uses={uses} onChange={setUses} />
        <label className="row">
          <input type="checkbox" checked={startsWithApp} onChange={(event) => setStartsWithApp(event.target.checked)} />
          <span>
            {t("เปิด VPN นี้เองเมื่อเปิดโปรแกรม", "Turn this VPN on when the app starts")}
            {needsUser && t(" (ถ้าต้องเข้าระบบ จะถามตอนเปิดโปรแกรม)", " (asks you to sign in when needed)")}
          </span>
        </label>
        {vpn?.hasPassword && (
          <label className="row">
            <input type="checkbox" checked={forgets} onChange={(event) => setForgets(event.target.checked)} />
            <span>{t("ลบรหัสผ่านที่บันทึกไว้ของ VPN นี้", "Delete the saved password for this VPN")}</span>
          </label>
        )}
        <div className="row vft">
          {error && <p className="err" role="alert" style={{ flexBasis: "100%" }}>{error}</p>}
          {vpn && (
            <button type="button" className="btn bad" onClick={() => deleteVpn(vpn)}>{t("ลบ", "Delete")}</button>
          )}
          <span className="mut grow" style={{ fontSize: 12.5, minWidth: 180 }}>
            {t("คีย์และรหัสเก็บในที่เก็บรหัสของระบบเท่านั้น", "Keys and passwords are kept only in the system keychain")}
          </span>
          <button type="button" className="btn" disabled={saving} onClick={() => void save(false)}>{t("บันทึก", "Save")}</button>
          <button className="btn pri" disabled={saving}>{t("บันทึกและเปิด", "Save and turn on")}</button>
        </div>
      </form>
    </Modal>
  );
}

/** A heading over a group of buttons, which a label can't be. */
function Choice({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="fld" style={{ alignItems: "flex-start" }}>
      <span>{label}</span>
      {children}
    </div>
  );
}

function FileSummary({ gateway, summary, auth }: { gateway: string; summary: VpnView["summary"]; auth: VpnAuth | null }) {
  const t = useText();
  const { address, networks, dns, allTraffic, hasScripts } = summary;
  const later = t("gateway ให้ตอนเปิด", "Given by the gateway");
  return (
    <>
      <dl className="dl">
        <dt>Gateway</dt>
        <dd className="mono">{gateway}</dd>
        <dt>{t("ที่อยู่ของคุณ", "Your address")}</dt>
        <dd className="mono">{address ?? later}</dd>
        <dt>{t("เข้าถึงได้", "Reaches")}</dt>
        <dd className="mono">{allTraffic ? t("ทุกที่อยู่", "Every address") : networks.join(", ") || later}</dd>
        {dns.length > 0 && (
          <>
            <dt>DNS</dt>
            <dd className="mono">{dns.join(", ")}</dd>
          </>
        )}
        {auth && (
          <>
            <dt>{t("เข้าระบบด้วย", "Signs in with")}</dt>
            <dd>{authText(auth, t)}</dd>
          </>
        )}
      </dl>
      {allTraffic && (
        <p>
          {t(
            "ไฟล์นี้ตั้งให้ทุกอย่างในเครื่องผ่าน VPN แต่ที่นี่จะผ่านเฉพาะเซิร์ฟเวอร์ที่คุณเลือก อินเทอร์เน็ตของเครื่องจึงทำงานตามปกติ",
            "This file sends everything through the VPN. Here only the servers you pick go through it, so your computer’s internet stays as it is.",
          )}
        </p>
      )}
      {hasScripts && (
        <p className="y">
          {t(
            "ไฟล์นี้มีคำสั่งให้รันในเครื่องคุณ โปรแกรมไม่รันคำสั่งเหล่านั้น VPN ยังใช้ได้ตามปกติ",
            "This file has commands to run on your computer. The app does not run them. The VPN still works.",
          )}
        </p>
      )}
    </>
  );
}

interface IkeFormProps {
  ike: IkeSettings;
  sharedKey: string;
  hasOldKey: boolean;
  onKey: (key: string) => void;
  onChange: (part: Partial<IkeSettings>) => void;
}

function IkeForm({ ike, sharedKey, hasOldKey, onKey, onChange }: IkeFormProps) {
  const t = useText();
  const isOld = ike.version === "v1";
  const isShared = ike.proof === "shared_key";
  return (
    <>
      <div className="row" style={{ flexWrap: "wrap", gap: "14px 26px", alignItems: "flex-start" }}>
        <Choice label={t("รุ่นของ IKE", "IKE version")}>
          <Segments
            label={t("รุ่นของ IKE", "IKE version")}
            value={ike.version}
            options={[
              ["v2", "IKEv2"],
              ["v1", "IKEv1"],
            ]}
            onChange={(version) => onChange(version === "v1" ? { version, proof: "shared_key" } : { version })}
          />
        </Choice>
        {isOld ? (
          <Choice label="Mode">
            <Segments
              label="Mode"
              value={ike.mode}
              options={[
                ["aggressive", "Aggressive"],
                ["main", "Main"],
              ]}
              onChange={(mode) => onChange({ mode })}
            />
          </Choice>
        ) : (
          <Choice label={t("gateway ยืนยันตัวเองด้วย", "The gateway proves itself with")}>
            <Segments
              label={t("gateway ยืนยันตัวเองด้วย", "The gateway proves itself with")}
              value={ike.proof}
              options={[
                ["shared_key", "Pre-shared key"],
                ["certificate", t("ใบรับรอง", "Certificate")],
              ]}
              onChange={(proof) => onChange({ proof })}
            />
          </Choice>
        )}
      </div>
      <p className="mut">
        {t(
          "ค่าเหล่านี้ต้องตรงกับที่ gateway ตั้งไว้ ดูได้ใน FortiClient ที่ Advanced Settings ของการเชื่อมต่อนี้ หรือถามผู้ดูแล VPN",
          "These must match the gateway. In FortiClient they are under this connection’s Advanced Settings, or ask your VPN admin.",
        )}
      </p>
      <div className="two">
        {isShared && (
          <label className="fld">
            <span>Pre-shared key</span>
            <input
              className="inp mono"
              type="password"
              autoComplete="off"
              placeholder={hasOldKey ? t("เว้นว่างเพื่อใช้คีย์เดิม", "Leave empty to keep the one there is") : undefined}
              value={sharedKey}
              onChange={(event) => onKey(event.target.value)}
            />
          </label>
        )}
        <label className="fld">
          <span>{t("Local ID (ถ้าผู้ดูแลให้มา)", "Local ID (if your admin gave you one)")}</span>
          <input className="inp mono" spellCheck={false} value={ike.peerId ?? ""} onChange={(event) => onChange({ peerId: event.target.value })} />
        </label>
        <label className="fld">
          <span>DH group</span>
          <select
            className="inp"
            value={ike.group ?? ""}
            onChange={(event) => onChange({ group: event.target.value ? Number(event.target.value) : null })}
          >
            <option value="">{t("หาให้เอง", "Find one that works")}</option>
            {DH_GROUPS.map(([group, label]) => (
              <option key={group} value={group}>{label}</option>
            ))}
          </select>
        </label>
      </div>
      {isGuessable(ike) ? (
        <p className="y">
          {t(
            "แบบนี้มีจุดอ่อน คนที่ดักการเชื่อมต่อไว้ได้จะเอาไปเดา pre-shared key แล้วปลอมเป็น gateway เพื่อรับรหัสผ่านของคุณได้ ถ้าผู้ดูแลเปิด IKEv2 ให้ได้ ใช้ IKEv2 จะปลอดภัยกว่า",
            "This way has a weakness. Someone who captures the connection can use it to guess the pre-shared key, then pose as the gateway and receive your password. IKEv2 is safer if your admin can turn it on.",
          )}
        </p>
      ) : (
        isShared && (
          <p className="mut">
            {isOld
              ? t("ทุกคนที่มี key นี้ปลอมเป็น gateway ได้", "Anyone who has this key could pose as the gateway.")
              : t(
                  "ทุกคนที่มี key นี้ปลอมเป็น gateway ได้ ถ้าเลือกได้ ใบรับรองปลอดภัยกว่า",
                  "Anyone who has this key could pose as the gateway. A certificate is safer if you have the choice.",
                )}
          </p>
        )
      )}
    </>
  );
}

/** Only those reached directly: the others follow the machine they go through. */
function ServerChips({ vpnId, uses, onChange }: { vpnId: string | null; uses: Set<string>; onChange: (uses: Set<string>) => void }) {
  const t = useText();
  const servers = useStore((state) => state.servers);
  const vpns = useStore((state) => state.vpns);
  const names = new Map(vpns.map(({ id, name }) => [id, name]));
  const [query, setQuery] = useState("");
  const direct = servers.filter(({ jumpServerId }) => !jumpServerId);
  if (!direct.length) return null;
  const words = query.trim().toLowerCase();
  const label = t("เซิร์ฟเวอร์ที่ผ่าน VPN นี้", "Servers that go through this VPN");
  const shown = direct.filter(({ name, hostname }) => `${name} ${hostname}`.toLowerCase().includes(words));
  return (
    <div className="fld">
      <span>{label}</span>
      {direct.length > 12 && (
        <input
          className="inp"
          spellCheck={false}
          value={query}
          placeholder={t("กรองด้วยชื่อ", "Filter by name")}
          aria-label={t("กรองเซิร์ฟเวอร์", "Filter servers")}
          onChange={(event) => setQuery(event.target.value)}
        />
      )}
      <div className="vuse" role="group" aria-label={label}>
        {shown.map(({ id, name, vpnId: other }) => {
          const isOn = uses.has(id);
          const flip = () => {
            const next = new Set(uses);
            if (!next.delete(id)) next.add(id);
            onChange(next);
          };
          return (
            <button key={id} type="button" className={`chip ${isOn ? "on" : ""}`} aria-pressed={isOn} onClick={flip}>
              {name}
              {!isOn && other && other !== vpnId && <span className="mut">{names.has(other) ? t(`ใช้ ${names.get(other)} อยู่`, `uses ${names.get(other)}`) : t("VPN เดิมถูกลบ", "its VPN is gone")}</span>}
            </button>
          );
        })}
      </div>
    </div>
  );
}
