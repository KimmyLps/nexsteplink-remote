import { useState, type FormEvent } from "react";
import type { Tunnel } from "../ipc/bindings/Tunnel";
import type { TunnelInput } from "../ipc/bindings/TunnelInput";
import type { TunnelKind } from "../ipc/bindings/TunnelKind";
import { asAppError } from "../ipc/client";
import { freePort, parsePort, SERVICES, sharesPort } from "../lib/tunnels";
import { deleteTunnel, saveTunnel, startTunnel } from "../state/automation";
import { attempt, errorText } from "../state/errors";
import { serverName } from "../state/sessions";
import { get, say, useStore, useText } from "../state/store";
import { CloseButton, closeOverlays, Modal, ServerOptions } from "./parts";
import { Route } from "./Route";

export function TunnelDialog({ tunnel, serverId: preferred }: { tunnel: Tunnel | null; serverId?: string }) {
  const t = useText();
  const tunnels = useStore((state) => state.tunnels);
  const destinations = useStore((state) => state.destinations);
  const others = destinations.map(({ localPort }) => localPort);
  const [kind, setKind] = useState<TunnelKind>(tunnel?.kind ?? "local");
  const [serverId, setServerId] = useState(() => {
    const { selectedServer, servers } = get();
    return tunnel?.serverId ?? preferred ?? selectedServer ?? servers[0]?.id ?? "";
  });
  const [name, setName] = useState(tunnel?.name ?? "");
  const [host, setHost] = useState(tunnel?.target?.host ?? "localhost");
  const isRemote = kind === "remote";
  // By place, because for a remote tunnel it is the server that listens.
  const [here, setHere] = useState(String((tunnel?.kind === "remote" ? tunnel.target?.port : tunnel?.listenPort) ?? ""));
  const [there, setThere] = useState(String((tunnel?.kind === "remote" ? tunnel.listenPort : tunnel?.target?.port) ?? ""));
  const [startWithApp, setStartWithApp] = useState(tunnel?.startWithApp ?? false);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const id = tunnel?.id ?? null;
  const server = serverName(serverId);
  const change = (action: () => void) => {
    action();
    setError(null);
  };
  const herePort = parsePort(here);
  const therePort = parsePort(there);
  const targetHost = host.trim() || "localhost";
  // Imported remote tunnels can lead to another machine near this one.
  const asksHost = kind === "local" || (isRemote && tunnel?.kind === "remote" && tunnel.target?.host !== "localhost");

  const save = async (start: boolean) => {
    if (herePort === null || (kind !== "socks" && therePort === null)) {
      return setError(t("พอร์ตต้องอยู่ระหว่าง 1 ถึง 65535", "Ports must be between 1 and 65535"));
    }
    const twin = isRemote ? undefined : (sharesPort(tunnels, herePort, id) ?? destinations.find(({ localPort }) => localPort === herePort));
    if (twin) {
      const free = freePort(tunnels, herePort, id, others);
      return setError(
        t(`พอร์ต ${herePort} ใช้กับ ${twin.name} อยู่แล้ว ลอง ${free}`, `Port ${herePort} is already used by ${twin.name}. Try ${free}.`),
      );
    }
    const listenPort = isRemote ? therePort! : herePort;
    const target = kind === "socks" ? null : { host: targetHost, port: isRemote ? herePort : therePort! };
    const fallback = kind === "socks" ? `SOCKS ${server}` : `${server} ${therePort}`;
    const input: TunnelInput = { serverId, name: name.trim() || fallback, kind, listenPort, target, startWithApp };
    setSaving(true);
    try {
      const saved = await saveTunnel(id, input);
      closeOverlays();
      if (start) await startTunnel(saved.id);
      else say(t(`บันทึก ${saved.name} แล้ว`, `Saved ${saved.name}`));
    } catch (reason) {
      setError(errorText(asAppError(reason)));
      setSaving(false);
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void save(true);
  };
  const kinds: [TunnelKind, string][] = [
    ["local", t("ใช้บริการของเซิร์ฟเวอร์จากเครื่องนี้", "Reach a server’s service from here")],
    ["remote", t("ให้เซิร์ฟเวอร์ใช้บริการในเครื่องนี้", "Let a server reach this computer")],
    ["socks", t("ท่องเว็บผ่านเซิร์ฟเวอร์ (SOCKS)", "Browse through a server (SOCKS)")],
  ];
  const service = SERVICES.find(([service, port]) => port === therePort && service !== "HTTP")?.[0];
  const near = here.trim() || "…";
  const far = there.trim() || "…";
  const place = targetHost === "localhost" ? server : targetHost;
  const explanation = {
    local: t(
      `ให้โปรแกรมในเครื่องนี้ต่อที่ localhost:${near} แล้วจะไปถึง${service ? ` ${service} ` : "บริการ"}บน ${place}`,
      `Point programs here at localhost:${near} and they reach ${service ?? "the service"} on ${place}`,
    ),
    remote: t(
      `โปรแกรมบน ${server} เรียก localhost:${far} แล้วจะมาถึงพอร์ต ${near} ของเครื่องนี้`,
      `Programs on ${server} call localhost:${far} and reach port ${near} on this computer`,
    ),
    socks: t(
      `ตั้ง proxy แบบ SOCKS ในเบราว์เซอร์เป็น localhost:${near} แล้วเว็บจะเห็นว่าคุณอยู่ที่ ${server}`,
      `Set your browser’s SOCKS proxy to localhost:${near} and sites see you as ${server}`,
    ),
  }[kind];
  const title = tunnel ? t("แก้ไข tunnel", "Edit tunnel") : t("สร้าง tunnel", "New tunnel");
  return (
    <Modal label={title} width={660}>
      <form className="col" style={{ overflow: "auto", padding: "22px 24px", gap: 15 }} onSubmit={submit}>
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        <div className="kds" role="group" aria-label={t("ชนิด", "Type")}>
          {kinds.map(([value, text]) => (
            <button
              key={value}
              type="button"
              className={`kd ${kind === value ? "on" : ""}`}
              aria-pressed={kind === value}
              onClick={() => change(() => setKind(value))}
            >
              {text}
            </button>
          ))}
        </div>
        {kind === "local" && (
          <div className="row" style={{ flexWrap: "wrap", gap: 4 }} role="group" aria-label={t("บริการที่ใช้บ่อย", "Common services")}>
            {SERVICES.map(([label, port, usual]) => (
              <button
                key={label}
                type="button"
                className={`chip ${therePort === port ? "on" : ""}`}
                aria-pressed={therePort === port}
                onClick={() =>
                  change(() => {
                    setThere(String(port));
                    setHere(String(freePort(tunnels, usual, id, others)));
                    if (!name) setName(`${label} ${server}`);
                  })
                }
              >
                {label}
              </button>
            ))}
          </div>
        )}
        <div className="two">
          <label className="fld">
            <span>{t("เซิร์ฟเวอร์", "Server")}</span>
            <select className="inp" data-autofocus value={serverId} onChange={(event) => change(() => setServerId(event.target.value))}>
              <ServerOptions />
            </select>
          </label>
          <label className="fld">
            <span>{t("ชื่อ (ไม่บังคับ)", "Name (optional)")}</span>
            <input className="inp" value={name} onChange={(event) => change(() => setName(event.target.value))} />
          </label>
          <label className="fld">
            <span>{t("พอร์ตบนเครื่องนี้", "Port on this computer")}</span>
            <input className="inp mono" inputMode="numeric" value={here} onChange={(event) => change(() => setHere(event.target.value))} />
          </label>
          {kind !== "socks" && (
            <label className="fld">
              <span>{t("พอร์ตฝั่งเซิร์ฟเวอร์", "Port on the server side")}</span>
              <input
                className="inp mono"
                inputMode="numeric"
                value={there}
                onChange={(event) => change(() => setThere(event.target.value))}
              />
            </label>
          )}
        </div>
        {asksHost && (
          <label className="fld">
            <span>
              {isRemote
                ? t("เครื่องปลายทาง ใช้ localhost ถ้าบริการอยู่บนเครื่องนี้", "Target host. Use localhost if the service runs on this computer.")
                : t(
                    "เครื่องปลายทาง ใช้ localhost ถ้าบริการอยู่บนเซิร์ฟเวอร์นั้นเอง",
                    "Target host. Keep localhost if the service runs on that server.",
                  )}
            </span>
            <input className="inp mono" spellCheck={false} value={host} onChange={(event) => change(() => setHost(event.target.value))} />
          </label>
        )}
        <div className="box col" style={{ gap: 12, background: "var(--bg)" }}>
          <Route
            route={{
              kind,
              listenPort: isRemote ? therePort : herePort,
              target: kind === "socks" ? null : { host: targetHost, port: isRemote ? herePort : therePort },
            }}
            serverId={serverId}
            look="on"
          />
          <p>{explanation}</p>
        </div>
        <label className="row">
          <input type="checkbox" checked={startWithApp} onChange={(event) => setStartWithApp(event.target.checked)} />
          <span>{t("เปิดเองทุกครั้งที่เปิด Nex Remote", "Turn on whenever Nex Remote opens")}</span>
        </label>
        {error && (
          <p className="err" role="alert">
            {error}
          </p>
        )}
        <div className="row">
          {tunnel && (
            <button
              type="button"
              className="btn bad"
              onClick={() => {
                closeOverlays();
                void attempt(() => deleteTunnel(tunnel));
              }}
            >
              {t("ลบ", "Delete")}
            </button>
          )}
          <span className="grow" />
          <button type="button" className="btn" disabled={saving} onClick={() => void save(false)}>
            {t("บันทึก", "Save")}
          </button>
          <button className="btn pri" disabled={saving}>
            {t("บันทึกและเปิด", "Save and turn on")}
          </button>
        </div>
      </form>
    </Modal>
  );
}
