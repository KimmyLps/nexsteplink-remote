import { useEffect, useState, type FormEvent } from "react";
import type { Environment } from "../ipc/bindings/Environment";
import type { ErrorDetails } from "../ipc/bindings/ErrorDetails";
import type { RancherView } from "../ipc/bindings/RancherView";
import type { WorkloadDetail } from "../ipc/bindings/WorkloadDetail";
import { asAppError, ipc } from "../ipc/client";
import { ENVIRONMENTS, formatDate } from "../lib/format";
import { containerOf, earlierVersions, imageVersion, isTag, keyText, shortVersion, splitImage } from "../lib/images";
import { errorText } from "../state/errors";
import {
  changeWorkload,
  clusterName,
  connectRancher,
  findWorkload,
  isProduction,
  loadPlace,
  markNamespaces,
  markOf,
  rancherHost,
} from "../state/rancher";
import { ask, get, say, set, useStore, useText, type WorkloadDialog } from "../state/store";
import { CloseButton, closeOverlays, Modal } from "./parts";
import { MarkTape } from "./Rollout";
import { stopVpn, vpnLook } from "../state/vpns";
import { VpnAsk } from "./VpnAsk";
import { VpnSelect } from "./VpnSelect";

const BOX = { overflow: "auto", padding: "22px 24px", gap: 16 } as const;

/* Adding a Rancher */

type Certificate = Extract<ErrorDetails, { kind: "certificate" }>;

export function RancherDialog({ rancher }: { rancher: RancherView | null }) {
  const t = useText();
  const vaultAvailable = useStore((state) => state.vaultAvailable);
  const [address, setAddress] = useState(rancher ? rancherHost(rancher.address) : "");
  const [vpnId, setVpnId] = useState(rancher?.vpnId ?? null);
  const hasVpns = useStore((state) => state.vpns.length > 0);
  const vpnState = useStore((state) => (vpnId ? vpnLook(state, vpnId) : "off"));
  const [token, setToken] = useState("");
  const [certificate, setCertificate] = useState<Certificate | null>(null);
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const connect = async (trust: string | null) => {
    if (/^http:/i.test(address.trim())) {
      return setError(t("ต้องเป็น https เพราะ token จะถูกส่งไปที่ที่อยู่นี้", "Use https, because your token is sent to this address"));
    }
    if (!address.trim() || !token.trim()) {
      return setError(t("ใส่ที่อยู่ของ Rancher และ token", "Enter the Rancher address and a token"));
    }
    setBusy(true);
    setError(null);
    try {
      const saved = await connectRancher({ id: rancher?.id ?? null, address: address.trim(), token, trust, vpnId });
      if (rancher) {
        closeOverlays();
        say(t("เปลี่ยน token แล้ว การตั้งค่าเดิมยังอยู่ครบ", "Token replaced. Your settings are unchanged."));
      } else {
        say(t("เพิ่ม Rancher แล้ว", "Rancher added"));
        const first = get().clusters[saved.id]?.[0];
        set({
          rancherPlace: first ? `${saved.id}/${first.id}` : `${saved.id}/`,
          selectedWorkload: null,
          dialog: { kind: "namespaces", rancherId: saved.id },
        });
      }
    } catch (reason) {
      const failure = asAppError(reason);
      const { details } = failure;
      if (details?.kind === "certificate") setCertificate(details);
      else {
        setCertificate(null);
        setError(failure.code === "VALIDATION_FAILED" ? failure.message : errorText(failure));
      }
      setBusy(false);
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void connect(null);
  };

  const title = rancher ? t("เปลี่ยน token", "Replace the token") : t("เพิ่ม Rancher", "Add Rancher");
  if (isBusy && vpnId && (vpnState === "starting" || vpnState === "asking")) {
    const stop = () => stopVpn(vpnId);
    return (
      <Modal key="vpn" label={title} width={540} onClose={stop}>
        <div className="vdl">
          <VpnAsk vpnId={vpnId} onCancel={stop} onRetry={() => void connect(null)} />
        </div>
      </Modal>
    );
  }
  if (certificate) return <CertificateStep certificate={certificate} isBusy={isBusy} onTrust={() => void connect(certificate.fingerprint)} />;
  return (
    <Modal label={title} width={560}>
      <form className="col" style={BOX} onSubmit={submit}>
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        <label className="fld">
          <span>{t("ที่อยู่ของ Rancher", "Rancher address")}</span>
          <input
            className="inp mono"
            data-autofocus={rancher ? undefined : true}
            disabled={rancher !== null}
            placeholder="rancher.example.com"
            spellCheck={false}
            value={address}
            onChange={(event) => setAddress(event.target.value)}
          />
        </label>
        {!rancher && hasVpns && (
          <label className="fld">
            <span>VPN</span>
            <VpnSelect value={vpnId} none={t("ไม่ใช้", "None")} onChange={setVpnId} />
          </label>
        )}
        <label className="fld">
          <span>Token</span>
          <input
            className="inp mono"
            type="password"
            data-autofocus={rancher ? true : undefined}
            placeholder="token-xxxxx:…"
            autoComplete="off"
            value={token}
            onChange={(event) => setToken(event.target.value)}
          />
        </label>
        <p className="mut">
          {t(
            "ใน Rancher กดรูปบัญชีมุมขวาบน เลือก Account and API Keys แล้วสร้าง API key วาง Bearer token ที่ได้ที่นี่",
            "In Rancher, open your account menu at the top right, choose Account and API Keys, and create an API key. Paste its Bearer token here.",
          )}
        </p>
        {!vaultAvailable && (
          <p className="y">
            {t(
              "ที่เก็บรหัสของระบบใช้ไม่ได้ จึงจะถาม token ทุกครั้งที่เปิดโปรแกรม",
              "The system keychain is unavailable, so the app asks for the token each time it opens.",
            )}
          </p>
        )}
        {error && <p className="err" role="alert">{error}</p>}
        <div className="row">
          <span className="mut grow" style={{ fontSize: 12.5 }}>
            {t("token เก็บในที่เก็บรหัสของระบบเท่านั้น", "The token is kept only in the system keychain")}
          </span>
          <button className="btn pri" disabled={isBusy}>
            {isBusy ? t("กำลังตรวจ", "Checking") : rancher ? t("ใช้ token นี้", "Use this token") : t("เชื่อมต่อ", "Connect")}
          </button>
        </div>
      </form>
    </Modal>
  );
}

function CertificateStep(props: { certificate: Certificate; isBusy: boolean; onTrust: () => void }) {
  const t = useText();
  const language = useStore((state) => state.settings.appearance.language);
  const { host, fingerprint, issuer, validUntil, changed } = props.certificate;
  const title = changed
    ? t("ใบรับรองของ Rancher นี้เปลี่ยนไป", "This Rancher’s certificate has changed")
    : t("ยังไม่รู้จักใบรับรองของ Rancher นี้", "You have not met this Rancher’s certificate");
  const until = validUntil ? Date.parse(validUntil) : NaN;
  return (
    <Modal label={title} width={560}>
      <div className="col" style={BOX}>
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        <p>
          {changed
            ? t(
                "ใบรับรองไม่ตรงกับใบที่คุณเคยเชื่อถือ ผู้ดูแลอาจเปลี่ยนใบใหม่ หรืออาจมีคนดักอยู่ตรงกลาง ถามผู้ดูแลก่อน ยังไม่มีการส่ง token ออกไป",
                "It is not the certificate you trusted before. Its admin may have replaced it, or someone may be in between. Ask the admin first. Your token has not been sent.",
              )
            : t(
                "ใบรับรองนี้ไม่ได้ออกโดยผู้ออกที่เครื่องคุณรู้จัก ซึ่งพบได้บ่อยกับ Rancher ที่ติดตั้งใช้ภายใน เทียบลายนิ้วมือกับผู้ดูแลก่อน ยังไม่มีการส่ง token ออกไป",
                "This certificate was not issued by anyone your computer knows, which is common for a Rancher installed for internal use. Compare the fingerprint with its admin first. Your token has not been sent.",
              )}
        </p>
        <div className="fp mono" style={{ overflowWrap: "anywhere" }}>
          <span className="mut">SHA256</span>
          <br />
          {fingerprint.replace(/^SHA256[: ]*/i, "")}
        </div>
        <dl className="dl">
          <dt>{t("ออกให้", "Issued to")}</dt>
          <dd className="mono">{host}</dd>
          <dt>{t("ออกโดย", "Issued by")}</dt>
          <dd className="mono">{issuer}</dd>
          {!Number.isNaN(until) && (
            <>
              <dt>{t("ใช้ได้ถึง", "Valid until")}</dt>
              <dd>{formatDate(until, language)}</dd>
            </>
          )}
        </dl>
        <div className="row">
          <button className={`btn ${changed ? "bad" : "pri"}`} disabled={props.isBusy} onClick={props.onTrust}>
            {t("เชื่อถือและเชื่อมต่อ", "Trust and connect")}
          </button>
          <button className="btn" onClick={closeOverlays}>
            {t("ยกเลิก", "Cancel")}
          </button>
        </div>
      </div>
    </Modal>
  );
}

/* Which namespaces are Production */

export function NamespacesDialog({ rancherId }: { rancherId: string }) {
  const t = useText();
  const clusters = useStore((state) => state.clusters[rancherId]);
  const contents = useStore((state) => state.clusterContents);
  const errors = useStore((state) => state.rancherErrors);
  const [query, setQuery] = useState("");
  const places = (clusters ?? []).filter(({ isReady }) => isReady).map(({ id }) => `${rancherId}/${id}`);
  const wanted = places.join(" ");
  useEffect(() => {
    for (const place of wanted.split(" ").filter(Boolean)) if (!get().clusterContents[place]) void loadPlace(place);
  }, [wanted]);
  const title = t("namespace ไหนเป็น Production", "Which namespaces are Production?");
  const words = query.trim().toLowerCase();
  const groups = places.flatMap((place) => {
    const { projects = [], namespaces = [], workloads = [] } = contents[place] ?? {};
    const cluster = clusters?.find(({ id }) => place.endsWith(`/${id}`))?.name ?? "";
    const own = projects.filter(({ isSystem }) => !isSystem);
    // What the cluster itself needs is nobody's release. One without a project still shows when something runs in it.
    const system = new Set(projects.filter(({ isSystem }) => isSystem).map(({ id }) => id));
    const rest = namespaces.filter(({ name, projectId }) => !projectId && workloads.some(({ key }) => key.namespace === name));
    return [
      ...own.map(({ id, name }) => ({ key: `${place} ${id}`, name, members: namespaces.filter(({ projectId }) => projectId === id) })),
      { key: `${place} -`, name: t("ไม่อยู่ใน project", "Not in a project"), members: rest.filter(({ projectId }) => !system.has(projectId ?? "")) },
    ].flatMap((group) => (group.members.length ? { ...group, place, cluster } : []));
  });
  const left = groups.flatMap(({ members }) => members).filter(({ environment }) => environment === null).length;
  const isReading = places.some((place) => !contents[place] && !errors[place]);
  const all = groups.flatMap(({ members }) => members).length;
  return (
    <Modal label={title} width={560}>
      <div className="col" style={BOX}>
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        <p className="mut">
          {t("โปรแกรมจะถามยืนยันอีกครั้งก่อนเปลี่ยนอะไรบน Production", "The app asks once more before changing anything on Production.")}
        </p>
        {all > 12 && (
          <input
            className="inp"
            spellCheck={false}
            value={query}
            placeholder={t("กรองด้วยชื่อ", "Filter by name")}
            aria-label={t("กรอง namespace", "Filter namespaces")}
            onChange={(event) => setQuery(event.target.value)}
          />
        )}
        {groups.map(({ key, name, cluster, place, members }) => {
          const shown = members.filter((one) => `${one.name} ${name} ${cluster}`.toLowerCase().includes(words));
          if (!shown.length) return null;
          const marks = new Set(shown.map(({ environment }) => environment));
          const names = shown.map((one) => one.name);
          return (
            <div key={key} className="col" style={{ gap: 0 }}>
              <div className="kv" style={{ padding: "7px 0" }}>
                <span className="mut grow cut">
                  {cluster} / {name}
                </span>
                {shown.length > 1 && (
                  <MarkSelect
                    value={marks.size === 1 ? shown[0]!.environment : null}
                    none={t("ตั้งทั้ง project", "Mark the whole project")}
                    label={t(`สภาพแวดล้อมของทุก namespace ใน ${name}`, `Environment of every namespace in ${name}`)}
                    onChange={(environment) => void markNamespaces(place, names, environment)}
                  />
                )}
              </div>
              {shown.map((one) => (
                <div key={one.name} className="kv" style={{ padding: "7px 0 7px 14px", borderBottom: "1px solid var(--line)" }}>
                  <b className="grow cut">{one.name}</b>
                  <MarkSelect
                    value={one.environment}
                    none={t("ยังไม่ระบุ", "Not marked")}
                    label={t(`สภาพแวดล้อมของ ${one.name}`, `Environment of ${one.name}`)}
                    onChange={(environment) => void markNamespaces(place, [one.name], environment)}
                  />
                </div>
              ))}
            </div>
          );
        })}
        {isReading && <p className="mut" role="status">{t("กำลังอ่านจาก Rancher", "Reading from Rancher")}</p>}
        {places.map((place) => errors[place] && <p key={place} className="err">{errorText(errors[place])}</p>)}
        {left > 0 && (
          <p className="y">
            {t(
              `อีก ${left} namespace ยังไม่ระบุ โปรแกรมจะถือเป็น Production และถามยืนยันก่อนทุกครั้ง`,
              `${left} not marked yet. The app treats them as Production and asks before every change.`,
            )}
          </p>
        )}
        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button className="btn pri" onClick={closeOverlays}>
            {t("เสร็จแล้ว", "Done")}
          </button>
        </div>
      </div>
    </Modal>
  );
}

function MarkSelect(props: { value: Environment | null; none: string; label: string; onChange: (value: Environment) => void }) {
  return (
    <select
      className="inp"
      style={{ width: 190, flex: "none" }}
      aria-label={props.label}
      value={props.value ?? ""}
      onChange={(event) => props.onChange(event.target.value as Environment)}
    >
      <option value="" disabled>
        {props.none}
      </option>
      {(["production", "staging", "development"] as const).map((one) => (
        <option key={one} value={one}>
          {ENVIRONMENTS[one].name}
        </option>
      ))}
    </select>
  );
}

/* Changing a version */

export function WorkloadChangeDialog({ change }: { change: WorkloadDialog }) {
  const t = useText();
  const { workload: key, action } = change;
  const state = useStore();
  const { language } = state.settings.appearance;
  const workload = findWorkload(state, key);
  const mark = markOf(state, key);
  const asksFirst = isProduction(mark);
  const [container, setContainer] = useState(change.container);
  const [to, setTo] = useState(change.to);
  const [error, setError] = useState<string | null>(null);
  const [isBusy, setBusy] = useState(false);
  const [detail, setDetail] = useState<WorkloadDetail | null>(null);
  const id = keyText(key);
  useEffect(() => {
    if (action !== "version") return;
    let isOver = false;
    ipc.readWorkload(change.workload).then(
      (detail) => !isOver && setDetail(detail),
      () => {},
    );
    return () => {
      isOver = true;
    };
  }, [action, change.workload]);

  const several = (workload?.containers.length ?? 0) > 1;
  const chosen = containerOf(workload, container);
  const now = splitImage(chosen?.image ?? "");
  const isSet = action === "version";
  const isRestart = action === "restart";
  const target = isRestart ? now.version : isSet ? to.trim() : shortVersion(imageVersion(to));
  const past = isSet ? earlierVersions(detail, chosen?.name).filter(({ image }) => splitImage(image).name === now.name) : [];
  const { name } = key;
  const title = isSet
    ? t(`เปลี่ยนเวอร์ชันของ ${name}`, `Change the version of ${name}`)
    : isRestart
      ? t(`รีสตาร์ต ${name}`, `Restart ${name}`)
      : t(`ย้อน ${name} กลับไป ${target}`, `Take ${name} back to ${target}`);
  /** After a question has replaced this dialog there is nowhere here to show a failure. */
  const send = async (fail: (text: string) => void) => {
    if (!chosen) return;
    setBusy(true);
    try {
      await changeWorkload({
        workload: key,
        container: several ? chosen.name : null,
        action: isSet ? { kind: "version", tag: target } : isRestart ? { kind: "restart" } : { kind: "back", image: to },
        from: chosen.image,
        confirmed: asksFirst,
      });
      closeOverlays();
    } catch (reason) {
      fail(errorText(asAppError(reason)));
      setBusy(false);
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (isSet && !isTag(target)) {
      return setError(t("ใส่ tag อย่างเดียว เช่น 1.8.2 ไม่ต้องใส่ชื่อ image", "Enter only the tag, such as 1.8.2, without the image name"));
    }
    if (!isRestart && (isSet ? target === now.version : to === chosen?.image)) {
      return setError(
        t(`ตอนนี้ใช้ ${target} อยู่แล้ว ถ้าต้องการเริ่มใหม่ ใช้ปุ่มรีสตาร์ต`, `${target} is already running. To start it again, use Restart.`),
      );
    }
    if (!isSet || !asksFirst) return void send(setError);
    const marked = mark === null ? t(`namespace ${key.namespace} ยังไม่ระบุสภาพแวดล้อม จึงถือเป็น Production `, `Namespace ${key.namespace} is not marked, so it counts as Production. `) : "";
    ask({
      dangerous: true,
      title: t(`เปลี่ยน ${name} บน Production`, `Change ${name} on Production`),
      detail:
        marked +
        t(
          `ผู้ใช้จะได้เวอร์ชันใหม่ทีละ pod จนครบ ${workload?.desired} pod`,
          `Users move to the new version one pod at a time until all ${workload?.desired} are replaced.`,
        ),
      command: `${clusterName(state, key.rancherId, key.cluster)} / ${key.namespace} / ${name}${several ? ` (container ${chosen?.name})` : ""}\n${now.version} → ${target}`,
      confirm: t(`เปลี่ยนเป็น ${target}`, `Change to ${target}`),
      back: { kind: "workload", change: { ...change, container, to } },
      onConfirm: () => {
        closeOverlays();
        void send(say);
      },
    });
  };
  const edit = (value: string) => {
    setTo(value);
    setError(null);
  };
  const owner = !isRestart && workload?.owner;
  let button = t(`เปลี่ยนเป็น ${target || "…"}`, `Change to ${target || "…"}`);
  if (isSet && asksFirst) button = t("ไปขั้นยืนยัน", "Continue to confirm");
  else if (isRestart) button = t("รีสตาร์ต", "Restart");
  else if (!isSet) button = t(`กลับไป ${target}`, `Go back to ${target}`);
  const isLatest = isSet && target === "latest";
  const toImage = isSet || isRestart ? now.name : splitImage(to).name;
  return (
    <Modal label={title} width={540} key={id}>
      <form className="col" style={BOX} onSubmit={submit}>
        <div className="row">
          <h1 className="grow cut" title={title}>{title}</h1>
          <CloseButton />
        </div>
        <div className="row" style={{ flexWrap: "wrap" }}>
          <MarkTape mark={mark} />
          <span className="mono mut">
            {clusterName(state, key.rancherId, key.cluster)} / {key.namespace}
          </span>
        </div>
        {several && isSet && (
          <label className="fld">
            Container
            <select
              className="inp"
              value={chosen?.name}
              onChange={(event) => {
                setContainer(event.target.value);
                edit("");
              }}
            >
              {workload?.containers.map((one) => (
                <option key={one.name}>{one.name}</option>
              ))}
            </select>
          </label>
        )}
        {several && action === "back" && <p className="mono mut">container {chosen?.name}</p>}
        {isSet && (
          <label className="fld">
            <span>{t("tag ของเวอร์ชันใหม่", "Tag of the new version")}</span>
            <input className="inp mono" data-autofocus placeholder="1.8.2" spellCheck={false} value={to} onChange={(event) => edit(event.target.value)} />
          </label>
        )}
        {past.length > 0 && (
          <div className="fld">
            <span>{t("เคยใช้ก่อนหน้านี้", "Used before")}</span>
            <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
              {past.slice(0, 6).map(({ image, at }) => {
                const version = imageVersion(image);
                return (
                  <button key={image} type="button" className={`chip tagc ${version === target ? "on" : ""}`} aria-pressed={version === target} onClick={() => edit(version)}>
                    <b className="mono">{shortVersion(version)}</b>
                    <span className="mut">{at && formatDate(Date.parse(at), language)}</span>
                  </button>
                );
              })}
            </div>
          </div>
        )}
        <div className="col" style={{ gap: 6 }}>
          <span className="mono mut cut" style={{ fontSize: 12.5 }} title={toImage}>{toImage}</span>
          <div className="rt vs">
            <span className="rtn">
              <span className="mut">{isRestart ? t("pod เดิม", "Current pods") : t("ตอนนี้", "Now")}</span>
              <b className="mono cut" title={now.version}>{shortVersion(now.version)}</b>
            </span>
            <i className="cbl" />
            <span className="rtn new">
              <span className="mut">{isRestart ? t("pod ใหม่", "New pods") : t("จะเปลี่ยนเป็น", "Will become")}</span>
              <b className="mono cut">{shortVersion(target) || "…"}</b>
            </span>
          </div>
        </div>
        {isRestart && (
          <p className="mut">
            {(workload?.desired ?? 0) > 1
              ? t(`เปลี่ยน pod ทีละตัวจนครบ ${workload?.desired} ตัว`, `Pods are replaced one at a time, ${workload?.desired} in all`)
              : t("มี pod เดียว อาจใช้งานไม่ได้ชั่วครู่", "There is only one pod, so it may be briefly unavailable")}
          </p>
        )}
        {action === "back" && (
          <p>
            {t(
              "เปลี่ยนเฉพาะโปรแกรม ถ้าเวอร์ชันใหม่แก้ฐานข้อมูลไปแล้ว ส่วนนั้นจะไม่ย้อนตาม",
              "Only the program changes. If the newer version altered the database, that part does not go back.",
            )}
          </p>
        )}
        {isLatest && (
          <p className="y">
            {t(
              "latest ไม่บอกว่าเป็นเวอร์ชันไหน และย้อนกลับไม่ได้แน่นอน ใช้เลขเวอร์ชันจะดีกว่า",
              "latest does not say which version it is and cannot be reliably undone. A version number is safer.",
            )}
          </p>
        )}
        {owner && (
          <p className="y">
            {t(
              `${owner} ดูแลตัวนี้อยู่ ถ้าไม่แก้เวอร์ชันที่ต้นทางด้วย การ deploy ครั้งถัดไปอาจเปลี่ยนกลับ`,
              `${owner} manages this one. Unless you also change the version at its source, the next deploy may undo this.`,
            )}
          </p>
        )}
        {error && <p className="err" role="alert">{error}</p>}
        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button type="button" className="btn" onClick={closeOverlays}>
            {t("ยกเลิก", "Cancel")}
          </button>
          <button className={`btn ${asksFirst && !isSet ? "bad" : "pri"}`} disabled={isBusy || !chosen || (isSet && !target)}>
            {button}
          </button>
        </div>
      </form>
    </Modal>
  );
}
