// Adding a place that other programs reach through a VPN, and what to change in the program after that.
import { Copy } from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import type { Destination } from "../ipc/bindings/Destination";
import type { DestinationInput } from "../ipc/bindings/DestinationInput";
import type { DestinationKind } from "../ipc/bindings/DestinationKind";
import { ipc } from "../ipc/client";
import { DESTINATION_KINDS, destinationName, isDatabase, isWithin, LOCAL_HOST, readAddress, vpnsFor } from "../lib/destinations";
import { parsePort, sharesPort } from "../lib/tunnels";
import { copyForProgram, deleteDestination, destinationError, farAddress, localAddress, openSite, saveDestination, testDestination, withVpn } from "../state/destinations";
import { get, say, set, useStore, useText } from "../state/store";
import { vpnLook, vpnNetworks, vpnOf } from "../state/vpns";
import { CloseButton, closeOverlays, Modal } from "./parts";

const BODY = { overflow: "auto", padding: "22px 24px", gap: 16 } as const;
const FIRST_PORT = 1024;

export function DestinationDialog({ destination }: { destination: Destination | null }) {
  const t = useText();
  const state = useStore();
  const { vpns, destinations, tunnels } = state;
  const id = destination?.id ?? null;
  const [text, setText] = useState(() => (destination ? (destination.url ?? `${destination.host}:${destination.port}`) : ""));
  const [chosenKind, setKind] = useState<DestinationKind | null>(destination?.kind ?? null);
  const [chosenVpn, setVpn] = useState<string | null>(() => (destination && vpnOf(get(), destination.vpnId) ? destination.vpnId : null));
  const [name, setName] = useState(destination?.name ?? "");
  const [typedPort, setPort] = useState(destination?.localPort?.toString() ?? "");
  const [shows, setShows] = useState(destination !== null);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const change = (action: () => void) => {
    action();
    setError(null);
  };

  const read = readAddress(text);
  const address = read && !("error" in read) ? read : null;
  const kind = address && (chosenKind && (address.kind !== "web" || chosenKind === "web") ? chosenKind : address.kind);
  const isWeb = kind === "web";
  const port = address && kind && (address.port ?? DESTINATION_KINDS[kind].port);
  const fitting = address ? vpnsFor(address.host, vpns.map((vpn) => ({ id: vpn.id, networks: vpnNetworks(state, vpn) }))) : [];
  const vpn = vpnOf(state, chosenVpn ?? (fitting.length === 1 ? fitting[0]! : null));
  const suggested = useSuggestedPort(isWeb ? null : port, id);
  const localPort = typedPort ? parsePort(typedPort) : suggested;
  const proposedName = address && kind && port ? destinationName(kind, address.host, port, vpn?.name ?? "", destinations.filter((one) => one.id !== id).map((one) => one.name)) : "";

  const asksKind = address !== null && !isWeb && (address.kind === null || destination !== null || (shows && address.kind === "other"));
  const asksVpn = address !== null && (shows || fitting.length !== 1);
  const offered = vpns.filter((one) => shows || fitting.length < 2 || fitting.includes(one.id));
  const networks = vpn ? vpnNetworks(state, vpn) : [];
  const isFar = address !== null && isWithin(address.host, networks) === false;

  const save = async () => {
    if (!read) return setError(t("ใส่ที่อยู่ก่อน", "Enter the address first"));
    if (!address) return;
    if (!kind) return setError(t("เลือกชนิดก่อน เพื่อให้รู้ว่าใช้พอร์ตไหน", "Pick the type first, so the port is known"));
    if (!port) return setError(t("ใส่พอร์ตต่อท้ายที่อยู่ เช่น 10.20.4.15:9000", "Add the port to the address, for example 10.20.4.15:9000"));
    if (!vpn) return setError(t("เลือก VPN ที่ไปถึงที่อยู่นี้", "Pick the VPN that reaches this address"));
    if (!isWeb) {
      if (!localPort || localPort < FIRST_PORT) {
        setShows(true);
        return setError(t("พอร์ตบนเครื่องนี้ต้องอยู่ระหว่าง 1024 ถึง 65535", "The port on this computer must be between 1024 and 65535"));
      }
      const other = destinations.find((one) => one.id !== id && one.localPort === localPort) ?? sharesPort(tunnels, localPort, null);
      if (other) {
        const free = await ipc.suggestPort(port, id).catch(() => null);
        return setError(
          t(`พอร์ต ${localPort} ใช้กับ ${other.name} อยู่แล้ว`, `Port ${localPort} is already used by ${other.name}.`) + (free ? t(` ลอง ${free}`, ` Try ${free}.`) : ""),
        );
      }
    }
    const url = isWeb ? address.url : null;
    const twin = destinations.find((one) => one.id !== id && one.host === address.host && one.port === port && one.vpnId === vpn.id && one.url === url);
    if (twin) {
      const at = twin.localPort === null ? "" : t(` ใช้ ${localAddress(twin)}`, `, at ${localAddress(twin)}`);
      return setError(t(`เพิ่มที่อยู่นี้ไว้แล้ว ชื่อ ${twin.name}${at}`, `You already added this address as ${twin.name}${at}`));
    }
    const given = name.trim() || proposedName;
    if (destinations.some((one) => one.id !== id && one.name.toLowerCase() === given.toLowerCase())) {
      setShows(true);
      return setError(t(`มีชื่อ ${given} แล้ว ใช้ชื่ออื่น`, `${given} is taken. Use another name.`));
    }
    const input: DestinationInput = { name: given, kind, host: address.host, port, url, vpnId: vpn.id, localPort: isWeb ? null : localPort };
    setSaving(true);
    try {
      const saved = await saveDestination(id, input);
      if (isWeb) {
        closeOverlays();
        if (destination) say(t(`บันทึก ${saved.name} แล้ว`, `Saved ${saved.name}`));
        else openSite(saved);
        return;
      }
      if (destination && destination.localPort === saved.localPort) {
        closeOverlays();
        return say(t(`บันทึก ${saved.name} แล้ว`, `Saved ${saved.name}`));
      }
      set({ dialog: { kind: "destinationUse", id: saved.id, isNew: !destination, oldPort: destination?.localPort ?? undefined } });
      if (vpnLook(get(), saved.vpnId) === "on") void testDestination(saved.id);
    } catch (reason) {
      setError(destinationError(reason));
      setSaving(false);
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void save();
  };
  const title = destination ? t("แก้ไขปลายทาง", "Edit destination") : t("เพิ่มปลายทาง", "Add a destination");
  const kinds = (Object.keys(DESTINATION_KINDS) as DestinationKind[]).filter((one) => !(one === "web" && (destination || address?.kind)) && !(one === "other" && address?.port === null));
  return (
    <Modal label={title} width={600}>
      <form className="col" style={BODY} onSubmit={submit}>
        <div className="row" style={{ alignItems: "flex-start" }}>
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        <label className="fld">
          <span>{t("ที่อยู่ของ DB หรือเว็บ", "Database or website address")}</span>
          <input
            className="inp mono"
            style={{ height: 42, fontSize: 15 }}
            data-autofocus
            spellCheck={false}
            autoCapitalize="off"
            autoComplete="off"
            placeholder="10.20.4.15:3306"
            value={text}
            onChange={(event) =>
              change(() => {
                setText(event.target.value);
                if (destination) return;
                setKind(null);
                setVpn(null);
              })
            }
          />
          {!read && (
            <span className="mut" style={{ fontWeight: 400 }}>
              {t(
                "คัดลอกจากโปรแกรม DB ที่ใช้อยู่มาวางได้เลย เป็นลิงก์ mysql:// หรือ https:// ก็ได้",
                "Paste it from the database program you use now. A mysql:// or https:// link works too.",
              )}
            </span>
          )}
        </label>
        {read && "error" in read && <p className="err" role="alert">{t(...read.error)}</p>}
        {asksKind && (
          <Chips label={t("ชนิด", "Type")}>
            {kinds.map((one) => (
              <button
                key={one}
                type="button"
                className={`chip ${kind === one ? "on" : ""}`}
                aria-pressed={kind === one}
                onClick={() =>
                  change(() => {
                    setKind(one);
                    // Only the address says which page a website is.
                    if (one === "web") setText(`https://${address.host}/`);
                  })
                }
              >
                {one === "web" ? t("เว็บ", "Website") : one === "other" ? t("อื่นๆ", "Other") : DESTINATION_KINDS[one].name}
              </button>
            ))}
          </Chips>
        )}
        {asksVpn && (
          <Chips
            label={t("ผ่าน VPN", "Through VPN")}
            detail={
              vpn
                ? null
                : fitting.length > 1
                  ? t(
                      "ที่อยู่นี้มีอยู่ใน VPN มากกว่าหนึ่งตัว และอาจเป็นคนละเครื่อง เลือกตัวที่ถูก",
                      "More than one VPN has this address, and they may be different machines. Pick the right one.",
                    )
                  : t("ดูจากที่อยู่อย่างเดียวไม่รู้ว่าอยู่หลัง VPN ไหน", "The address alone does not show which VPN it is behind.")
            }
          >
            {offered.map((one) => (
              <button
                key={one.id}
                type="button"
                className={`chip ${vpn?.id === one.id ? "on" : ""}`}
                aria-pressed={vpn?.id === one.id}
                onClick={() => change(() => setVpn(one.id))}
              >
                {one.name}
                {vpns.length > 1 && shows && fitting.includes(one.id) && <span className="mut">{t("มีที่อยู่นี้", "has this address")}</span>}
              </button>
            ))}
          </Chips>
        )}
        {isFar && vpn && (
          <p className="y">
            {t(
              `VPN ${vpn.name} เข้าถึงได้เฉพาะ ${networks.join(", ")} จึงน่าจะไปไม่ถึงที่อยู่นี้`,
              `VPN ${vpn.name} only reaches ${networks.join(", ")}, so it probably cannot reach this address.`,
            )}
          </p>
        )}
        {address?.hasPassword && (
          <p className="mut">
            {t("รหัสผ่านที่ติดมากับลิงก์จะไม่ถูกเก็บ ใช้รหัสในโปรแกรม DB เหมือนเดิม", "The password in the link is not kept. Your database program still uses its own.")}
          </p>
        )}
        {address && kind && port && vpn && (isWeb || localPort) && (
          <div className="dsm">
            <div className="rt vrt on">
              <span className={`rtn ${isWeb ? "" : "mono"}`}>
                <b>{isWeb ? t("เบราว์เซอร์", "Browser") : `${LOCAL_HOST}:${localPort}`}</b>
              </span>
              <i className="cbl" />
              <span className="rtn">VPN {vpn.name}</span>
              <i className="cbl" />
              <span className="rtn mono">{isWeb ? address.host : `${address.host}:${port}`}</span>
            </div>
            <p>
              {isWeb
                ? t("เปิดในหน้าต่างเบราว์เซอร์แยกที่ผ่าน VPN นี้", "Opens in a separate browser window that goes through this VPN")
                : typedPort
                  ? t(`โปรแกรมของคุณจะต่อที่ ${LOCAL_HOST}:${localPort}`, `Your program will connect to ${LOCAL_HOST}:${localPort}`)
                  : isDatabase(kind)
                    ? t(
                        `โปรแกรม DB จะต่อที่ ${LOCAL_HOST}:${localPort} เลือกพอร์ตที่ว่างให้แล้ว และจะไม่เปลี่ยน`,
                        `Your database program will connect to ${LOCAL_HOST}:${localPort}. This port is free and will not change.`,
                      )
                    : t(
                        `โปรแกรมอื่นจะต่อที่ ${LOCAL_HOST}:${localPort} เลือกพอร์ตที่ว่างให้แล้ว และจะไม่เปลี่ยน`,
                        `Your program will connect to ${LOCAL_HOST}:${localPort}. This port is free and will not change.`,
                      )}
            </p>
          </div>
        )}
        {shows && (
          <>
            <div className="two" style={{ gridTemplateColumns: isWeb ? "minmax(0, 1fr)" : "minmax(0, 1fr) 170px" }}>
              <label className="fld">
                <span>{t("ชื่อ", "Name")}</span>
                <input className="inp" maxLength={120} placeholder={proposedName} value={name} onChange={(event) => change(() => setName(event.target.value))} />
              </label>
              {!isWeb && (
                <label className="fld">
                  <span>{t("พอร์ตบนเครื่องนี้", "Port on this computer")}</span>
                  <input
                    className="inp mono"
                    inputMode="numeric"
                    placeholder={suggested?.toString() ?? ""}
                    value={typedPort}
                    onChange={(event) => change(() => setPort(event.target.value.replace(/\D/g, "").slice(0, 5)))}
                  />
                </label>
              )}
            </div>
            {destination && !isWeb && localPort !== destination.localPort && (
              <p className="y">{t("ต้องเปลี่ยนพอร์ตในโปรแกรมของคุณให้ตรงกันด้วย", "Change the port in your own program to match")}</p>
            )}
          </>
        )}
        <div className="row vft">
          {error && <p className="err" role="alert" style={{ flexBasis: "100%" }}>{error}</p>}
          {destination && (
            <button
              type="button"
              className="btn bad"
              onClick={() => {
                closeOverlays();
                void deleteDestination(destination);
              }}
            >
              {t("ลบ", "Delete")}
            </button>
          )}
          <span className="grow">
            {address && kind && !shows && (
              <button type="button" className="lnk" style={{ textDecoration: "underline" }} onClick={() => setShows(true)}>
                {isWeb ? t("เปลี่ยนชื่อหรือ VPN", "Change name or VPN") : t("เปลี่ยนชื่อ พอร์ต หรือ VPN", "Change name, port or VPN")}
              </button>
            )}
          </span>
          <button type="button" className="btn" onClick={closeOverlays}>{t("ยกเลิก", "Cancel")}</button>
          <button className="btn pri" disabled={saving}>
            {destination ? t("บันทึก", "Save") : isWeb ? t("เพิ่มและเปิด", "Add and open") : t("เพิ่ม", "Add")}
          </button>
        </div>
      </form>
    </Modal>
  );
}

function Chips(props: { label: string; detail?: string | null; children: React.ReactNode }) {
  return (
    <div className="fld" role="group" aria-label={props.label}>
      <span>{props.label}</span>
      {props.detail && <span className="mut" style={{ fontWeight: 400 }}>{props.detail}</span>}
      <div className="vuse">{props.children}</div>
    </div>
  );
}

/** A free port on this computer for the real one, which only Rust can find. */
function useSuggestedPort(port: number | null | "" | undefined, except: string | null): number | null {
  const [found, setFound] = useState<{ port: number; free: number } | null>(null);
  useEffect(() => {
    if (!port) return;
    let isOld = false;
    ipc.suggestPort(port, except).then(
      (free) => {
        if (!isOld) setFound({ port, free });
      },
      () => {},
    );
    return () => {
      isOld = true;
    };
  }, [port, except]);
  return found && found.port === port ? found.free : null;
}

/* After that: what to change in the program */

export function DestinationUse({ id, isNew, oldPort }: { id: string; isNew?: boolean; oldPort?: number }) {
  const t = useText();
  const state = useStore();
  const [copied, setCopied] = useState("");
  const [helps, setHelps] = useState(false);
  const destination = state.destinations.find((one) => one.id === id);
  if (!destination) return null;
  const { name, kind, host, port, localPort } = destination;
  const vpnName = vpnOf(state, destination.vpnId)?.name ?? "";
  const isDb = isDatabase(kind);
  const program = isDb ? t("โปรแกรม DB", "your database program") : t("โปรแกรมของคุณ", "your program");
  const rows = [
    ...(oldPort ? [] : [{ label: "Host", now: host, value: LOCAL_HOST }]),
    { label: t("พอร์ต", "Port"), now: String(oldPort ?? port), value: String(localPort) },
    ...(kind === "mongodb" && !oldPort ? [{ label: "directConnection", now: t("ไม่ได้ตั้ง", "not set"), value: "true" }] : []),
  ];
  const copy = (label: string, value: string) => void copyForProgram(value).then((isCopied) => setCopied(isCopied ? label : ""));
  const both = localAddress(destination);
  const turnsOnByItself = vpnOf(state, destination.vpnId)?.auth === "key";
  const title = oldPort ? t(`${name} ใช้พอร์ตใหม่แล้ว`, `${name} has a new port`) : isNew ? t(`เพิ่ม ${name} แล้ว`, `${name} is added`) : t(`วิธีใช้ ${name}`, `How to use ${name}`);
  return (
    <Modal label={title} width={600}>
      <div className="col" style={BODY}>
        <div className="row" style={{ alignItems: "flex-start" }}>
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        <ol className="gds">
          <li>
            <div className="col" style={{ gap: 10 }}>
              <b>
                {oldPort
                  ? t(`เปิดรายการเดิมใน${program} แล้วเปลี่ยนพอร์ต`, `Open your existing connection in ${program} and change the port`)
                  : kind === "mongodb"
                    ? t(`เปิดรายการเดิมใน${program} แล้วเปลี่ยนตามนี้`, `Open your existing connection in ${program} and change these`)
                    : t(`เปิดรายการเดิมใน${program} แล้วเปลี่ยนสองช่องนี้`, `Open your existing connection in ${program} and change these two fields`)}
              </b>
              <table className="gdt">
                <thead>
                  <tr>
                    <th scope="col"><br /></th>
                    <th scope="col">{t("เดิม", "Now")}</th>
                    <th scope="col">{t("เปลี่ยนเป็น", "Change to")}</th>
                    <th scope="col"><br /></th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map(({ label, now, value }) => (
                    <tr key={label}>
                      <th scope="row">{label}</th>
                      <td className="mono mut">{now}</td>
                      <td className="mono"><b>{value}</b></td>
                      <td>
                        <button className={`btn ${copied === label ? "did" : ""}`} aria-label={t(`คัดลอก ${value}`, `Copy ${value}`)} onClick={() => copy(label, value)}>
                          <Copy size={14} />
                          {copied === label ? t("คัดลอกแล้ว", "Copied") : t("คัดลอก", "Copy")}
                        </button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
              <div className="row" style={{ flexWrap: "wrap", gap: "6px 12px" }}>
                {isDb && (
                  <span className="mut grow" style={{ minWidth: 220 }}>
                    {t("ชื่อผู้ใช้ รหัสผ่าน และชื่อฐานข้อมูลใช้ของเดิม", "User name, password and database name stay the same")}
                  </span>
                )}
                <button className="lnk" style={{ textDecoration: "underline" }} onClick={() => copy("both", both)}>
                  {t("คัดลอกรวมกัน", "Copy both as")} {both}
                </button>
              </div>
              {kind === "mongodb" && (
                <p className="y">
                  {t(
                    "ถ้า MongoDB เป็น replica set และไม่ตั้ง directConnection โปรแกรมจะข้ามไปหาที่อยู่จริงซึ่งเครื่องนี้ไปไม่ถึง",
                    "If this MongoDB is a replica set and directConnection is not set, your program jumps to the real addresses, which this computer cannot reach.",
                  )}
                </p>
              )}
              {kind === "redis" && (
                <p className="y">
                  {t(
                    "ใช้ได้กับ Redis เครื่องเดี่ยว ถ้าเป็น Redis Cluster โปรแกรมจะถูกส่งต่อไปที่อยู่จริงซึ่งเครื่องนี้ไปไม่ถึง",
                    "Works with a single Redis server. A Redis Cluster sends your program on to its real addresses, which this computer cannot reach.",
                  )}
                </p>
              )}
            </div>
          </li>
          <li>
            <TestResult destination={destination} />
          </li>
        </ol>
        {vpnName && (
          <p>
            {turnsOnByItself
              ? t(
                  `ครั้งต่อไป เปิด Nex Remote ไว้ แล้วกดต่อใน${program} ได้เลย VPN ${vpnName} จะเปิดเอง`,
                  `From now on, keep Nex Remote open and connect in ${program}. VPN ${vpnName} turns on by itself.`,
                )
              : t(
                  `ครั้งต่อไป เปิด Nex Remote แล้วเปิด VPN ${vpnName} จากนั้นกดต่อใน${program} ได้เลย ไม่ต้องตั้งค่าอีก`,
                  `From now on, open Nex Remote, turn on VPN ${vpnName} and connect in ${program}. Nothing else to set up.`,
                )}
          </p>
        )}
        <div className="col" style={{ gap: 8, alignItems: "flex-start" }}>
          <button className="lnk" style={{ textDecoration: "underline" }} aria-expanded={helps} onClick={() => setHelps(!helps)}>
            {helps ? t("ซ่อนวิธีแก้", "Hide the fixes") : t("ทดสอบผ่านแต่โปรแกรมยังต่อไม่ได้", "The test passes but my program cannot connect")}
          </button>
          {helps && (
            <ul className="ghl">
              <li>
                {t(
                  "ถ้าแจ้งว่าการเชื่อมต่อหลุดหรือเซิร์ฟเวอร์ปิดการเชื่อมต่อ ให้ดูที่ Nex Remote ว่า VPN รอให้เข้าระบบหรือไม่",
                  "If it says the connection was lost or the server closed it, check whether the VPN in Nex Remote is waiting for you to sign in.",
                )}
              </li>
              <li>{t(`ตรวจว่า Host เป็น ${LOCAL_HOST} และพอร์ตตรงกับด้านบน`, `Check that the host is ${LOCAL_HOST} and the port matches the one above.`)}</li>
              <li>{t(`VPN ${vpnName} อาจหลุดหรือปิดอยู่ เปิดในหน้านี้แล้วต่อใหม่`, `VPN ${vpnName} may have dropped. Turn it on here and connect again.`)}</li>
              <li>
                {t(
                  "ถ้าโปรแกรมแจ้งว่าชื่อในใบรับรองไม่ตรง ให้เปลี่ยน SSL จากแบบตรวจชื่อเครื่องเป็นแบบตรวจเฉพาะผู้ออกใบรับรอง",
                  "If it says the certificate name does not match, change SSL from checking the host name to checking the certificate authority only.",
                )}
              </li>
              {isDb && (
                <li>
                  {t(
                    "ถ้าแจ้งว่ารหัสผ่านผิด แสดงว่าไปถึง DB แล้ว ให้ตรวจชื่อผู้ใช้และรหัสผ่าน",
                    "If it says the password is wrong, it did reach the database. Check the user name and password.",
                  )}
                </li>
              )}
            </ul>
          )}
        </div>
        <div className="row vft">
          <span className="grow" />
          <button className="btn pri" data-autofocus onClick={closeOverlays}>{t("เสร็จแล้ว", "Done")}</button>
        </div>
      </div>
    </Modal>
  );
}

function TestResult({ destination }: { destination: Destination }) {
  const t = useText();
  const state = useStore();
  const { id, host, kind, vpnId, localPort } = destination;
  const vpn = vpnOf(state, vpnId);
  const look = vpnLook(state, vpnId);
  const far = farAddress(destination);
  const name = vpn?.name ?? "";
  const test = () => void testDestination(id);
  const edit = { text: t("แก้ไขปลายทาง", "Edit destination"), go: () => set({ dialog: { kind: "destination", destination } }) };
  const again = { text: t("ทดสอบอีกครั้ง", "Test again"), go: test };
  let result: { led: string; title: string; detail?: string; action: { text: string; go: () => void } | null };
  const last = state.destinationTests[id];
  if (!vpn) {
    result = { led: "fail", title: t("VPN ที่ใช้ถูกลบไปแล้ว", "Its VPN is gone"), action: edit };
  } else if (state.destinationStatuses[id]?.isTaken) {
    result = {
      led: "fail",
      title: t(`โปรแกรมอื่นใช้พอร์ต ${localPort} อยู่`, `Another program holds port ${localPort}`),
      detail: t("ปิดโปรแกรมนั้น หรือเปลี่ยนพอร์ตที่นี่", "Close that program, or change the port here."),
      action: edit,
    };
  } else if (look === "starting" || look === "asking" || look === "retrying") {
    result = { led: "busy", title: t(`กำลังเปิด VPN ${name}`, `Turning on VPN ${name}`), action: null };
  } else if (look !== "on" || last === "vpnOff") {
    result = {
      led: "ask",
      title: t(`VPN ${name} ปิดอยู่ จึงยังทดสอบไม่ได้`, `VPN ${name} is off, so there is nothing to test yet`),
      action: { text: t("เปิด VPN แล้วทดสอบ", "Turn on the VPN and test"), go: () => withVpn(vpnId, () => void testDestination(id)) },
    };
  } else {
    switch (last) {
      case undefined:
        result = { led: "", title: t("ยังไม่ได้ทดสอบ", "Not tested yet"), action: { text: t("ทดสอบ", "Test"), go: test } };
        break;
      case "running":
        result = { led: "busy", title: t("กำลังทดสอบ", "Testing"), action: null };
        break;
      case "reached":
        result = {
          led: "ready",
          title: t(`ไปถึง ${far} แล้ว`, `Reached ${far}`),
          detail: isDatabase(kind)
            ? t(
                "ตรวจแค่ว่าไปถึง ส่วนชื่อผู้ใช้และรหัสผ่าน โปรแกรม DB จะตรวจตอนต่อ",
                "This checks the way there only. The user name and password are checked when your program connects.",
              )
            : undefined,
          action: again,
        };
        break;
      case "noRoute": {
        const networks = vpnNetworks(state, vpn).join(", ");
        result = {
          led: "fail",
          title: t(`VPN ${name} ไปไม่ถึง ${host}`, `VPN ${name} does not reach ${host}`),
          detail: networks
            ? t(
                `VPN นี้เข้าถึงได้เฉพาะ ${networks} เลือก VPN อื่น หรือขอให้ผู้ดูแล VPN เพิ่มที่อยู่นี้`,
                `It only reaches ${networks}. Pick another VPN, or ask its admin to add this address.`,
              )
            : t("เลือก VPN อื่น หรือขอให้ผู้ดูแล VPN เพิ่มที่อยู่นี้", "Pick another VPN, or ask its admin to add this address."),
          action: edit,
        };
        break;
      }
      case "refused":
        result = {
          led: "fail",
          title: t(`${far} ปฏิเสธการเชื่อมต่อ`, `${far} refused the connection`),
          detail: isDatabase(kind)
            ? t(
                "เครื่องนั้นหรือไฟร์วอลล์ปฏิเสธ ตรวจว่าพอร์ตถูกต้องและ DB เปิดอยู่ ถ้าใช่ ให้ถามผู้ดูแลเรื่องไฟร์วอลล์",
                "The machine or a firewall turned it down. Check that the port is right and the database is running. If so, ask the admin about the firewall.",
              )
            : t(
                "เครื่องนั้นหรือไฟร์วอลล์ปฏิเสธ ตรวจว่าพอร์ตถูกต้องและบริการนั้นเปิดอยู่ ถ้าใช่ ให้ถามผู้ดูแลเรื่องไฟร์วอลล์",
                "The machine or a firewall turned it down. Check that the port is right and the service is running. If so, ask the admin about the firewall.",
              ),
          action: again,
        };
        break;
      case "unknownName":
        result = {
          led: "fail",
          title: t(`ไม่พบชื่อ ${host}`, `The name ${host} was not found`),
          detail: t("ตรวจตัวสะกด หรือใส่เลข IP ของเครื่องนั้นแทนชื่อ", "Check the spelling, or enter that machine’s IP address instead."),
          action: edit,
        };
        break;
      default:
        result = {
          led: "fail",
          title: t(`${far} ไม่ตอบกลับ`, `No answer from ${far}`),
          detail: t(
            "ตรวจที่อยู่ ถ้าถูกแล้ว เครื่องนั้นอาจปิดอยู่ หรือบัญชี VPN ของคุณยังไม่มีสิทธิ์เข้า ให้ถามผู้ดูแล VPN",
            "Check the address. If it is right, the machine may be off or your VPN account may not be allowed there. Ask the VPN admin.",
          ),
          action: again,
        };
    }
  }
  return (
    <div className="col" style={{ gap: 8 }}>
      <div className="row" style={{ flexWrap: "wrap" }}>
        <i className={`led ${result.led}`} />
        <b className="grow" style={{ minWidth: 200 }} role="status">{result.title}</b>
        <button className="btn" disabled={!result.action} onClick={result.action?.go}>
          {result.action?.text ?? t("ทดสอบ", "Test")}
        </button>
      </div>
      {result.detail && <p className="mut">{result.detail}</p>}
    </div>
  );
}
