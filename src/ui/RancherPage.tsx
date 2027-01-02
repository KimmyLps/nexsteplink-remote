import { ExternalLink, Plus, RotateCw, Unplug, X } from "lucide-react";
import { Fragment, useEffect, useRef, useState } from "react";
import type { Environment } from "../ipc/bindings/Environment";
import type { Pod } from "../ipc/bindings/Pod";
import type { RancherView } from "../ipc/bindings/RancherView";
import type { Rollout } from "../ipc/bindings/Rollout";
import type { Workload } from "../ipc/bindings/Workload";
import type { WorkloadDetail } from "../ipc/bindings/WorkloadDetail";
import type { WorkloadKind } from "../ipc/bindings/WorkloadKind";
import { asAppError, ipc } from "../ipc/client";
import { ENVIRONMENTS, formatDate } from "../lib/format";
import { earlierVersions, imageVersion, keyText, shortVersion, splitImage } from "../lib/images";
import { logLines } from "../lib/machine";
import { errorText } from "../state/errors";
import {
  clusterName,
  disconnectRancher,
  dismissRollout,
  loadPlace,
  markOf,
  needsToken,
  rancherHost,
  useClusters,
  usePlaces,
} from "../state/rancher";
import { ask, set, tr, useStore, useText, type State, type WorkloadDialog } from "../state/store";
import { Empty, IconButton } from "./parts";
import { openPage } from "../state/destinations";
import { goThroughForRancher, goToVpnQuestion, startVpn, vpnLook, vpnOf } from "../state/vpns";
import { showPane } from "../state/sessions";
import { VpnSelect } from "./VpnSelect";
import { openPodShell } from "../state/pods";
import { MarkTape, RolloutPods, rolloutProblem } from "./Rollout";

const KINDS: Record<WorkloadKind, string> = { deployment: "Deployment", statefulSet: "StatefulSet", daemonSet: "DaemonSet" };
const DAY = 86_400_000;

type Filter = Environment | "all" | "none";

function openChange(change: WorkloadDialog): void {
  set({ dialog: { kind: "workload", change }, selectedWorkload: keyText(change.workload) });
}

function addRancher(rancher: RancherView | null): void {
  set({ dialog: { kind: "rancher", rancher } });
}

export function RancherPage() {
  const t = useText();
  const ranchers = useStore((state) => state.ranchers);
  const place = useStore((state) => state.rancherPlace);
  useClusters();
  usePlaces(place ? [place] : []);
  const rancher = ranchers.find(({ id }) => place?.startsWith(id)) ?? ranchers[0];
  const isLocked = useStore((state) => rancher !== undefined && needsToken(state, rancher));
  const hasVpns = useStore((state) => state.vpns.length > 0);
  const hasOwnVpn = useStore((state) => !!rancher?.vpnId && vpnOf(state, rancher.vpnId) !== undefined);
  const isCut = useStore((state) => !!rancher?.vpnId && !["on", "retrying"].includes(vpnLook(state, rancher.vpnId)));
  const selected = useStore((state) => (state.selectedWorkload?.startsWith(`${place}/`) ? selectedOf(state) : undefined));
  if (!rancher) {
    return (
      <section className="page">
        <h1>Rancher</h1>
        <Empty
          title={t("ดูและเปลี่ยนเวอร์ชันที่รันอยู่ใน Rancher จากที่นี่", "See and change what runs in Rancher from here")}
          detail={t(
            "ใช้ token ที่คุณสร้างใน Rancher โปรแกรมทำได้เท่าที่บัญชีของคุณมีสิทธิ์ และไม่ลบหรือแก้ค่าอื่นให้",
            "Uses a token you create in Rancher. The app can do only what your account allows, and it never deletes or edits anything else.",
          )}
        >
          <button className="btn pri" onClick={() => addRancher(null)}>
            {t("เพิ่ม Rancher", "Add Rancher")}
          </button>
        </Empty>
      </section>
    );
  }
  return (
    <>
      <section className="page">
        <div className="row" style={{ flexWrap: "wrap", gap: 12 }}>
          <div className="grow col" style={{ gap: 3, minWidth: 220 }}>
            <h1>Rancher</h1>
            <p className="mut">
              {rancherHost(rancher.address)}
              {!isLocked && <TokenLife rancher={rancher} />}
            </p>
          </div>
          {(hasVpns || rancher.vpnId) && (
            <div style={{ width: 210 }}>
              <VpnSelect
                isLong
                label={t("ทางไป Rancher นี้", "The way to this Rancher")}
                value={rancher.vpnId}
                none={t("ต่อตรง", "Directly")}
                onChange={(vpnId) => void goThroughForRancher(rancher.id, vpnId)}
              />
            </div>
          )}
          {(!rancher.vpnId || hasOwnVpn) && (
            <button className="btn" onClick={() => void openPage({ kind: "rancher", id: rancher.id, name: "Rancher", vpnId: rancher.vpnId })}>
              <ExternalLink size={15} />
              {t("เปิดในเบราว์เซอร์", "Open in browser")}
            </button>
          )}
          {!isLocked && !isCut && (
            <button className="btn" onClick={() => set({ dialog: { kind: "namespaces", rancherId: rancher.id } })}>
              {t("ระบุ Production", "Mark Production")}
            </button>
          )}
          <button className="btn" onClick={() => addRancher(null)}>
            <Plus size={15} />
            {t("เพิ่ม Rancher", "Add Rancher")}
          </button>
          <IconButton label={t("เลิกเชื่อมต่อ Rancher นี้", "Disconnect this Rancher")} onClick={() => askToDisconnect(rancher)}>
            <Unplug size={16} />
          </IconButton>
        </div>
        {ranchers.length > 1 && (isLocked || isCut) && <PlaceSelect />}
        {isCut ? <BehindVpn vpnId={rancher.vpnId!} /> : isLocked ? <Locked rancher={rancher} /> : <Contents rancher={rancher} place={place} />}
      </section>
      {!isLocked && !isCut && selected && <WorkloadPanel key={keyText(selected.key)} workload={selected} />}
    </>
  );
}

function BehindVpn({ vpnId }: { vpnId: string }) {
  const t = useText();
  const vpn = useStore((state) => vpnOf(state, vpnId));
  const look = useStore((state) => vpnLook(state, vpnId));
  const isStarting = look === "starting";
  return (
    <Empty
      title={vpn ? t(`เปิด VPN ${vpn.name} ก่อนเพื่อดู Rancher`, `Turn on VPN ${vpn.name} to see Rancher`) : t("VPN ที่ Rancher ใช้ถูกลบไปแล้ว", "The VPN Rancher used is gone")}
      detail={t("Rancher ตัวนี้ตั้งให้เข้าผ่าน VPN โปรแกรมที่รันอยู่ไม่ได้รับผลกระทบ", "This Rancher is set to go through a VPN. Running programs are not affected.")}
    >
      {vpn && (
        <button className="btn pri" disabled={isStarting} onClick={() => (look === "asking" ? goToVpnQuestion(vpnId, showPane) : startVpn(vpnId))}>
          {isStarting ? t("กำลังเปิด", "Turning on") : t("เปิด VPN", "Turn on VPN")}
        </button>
      )}
    </Empty>
  );
}

function selectedOf(state: State): Workload | undefined {
  const { selectedWorkload, rancherPlace, clusterContents } = state;
  return clusterContents[rancherPlace ?? ""]?.workloads.find(({ key }) => keyText(key) === selectedWorkload);
}

function askToDisconnect(rancher: RancherView): void {
  const host = rancherHost(rancher.address);
  ask({
    dangerous: true,
    title: tr(`เลิกเชื่อมต่อ ${host}`, `Disconnect ${host}`),
    detail: tr(
      "ลบ token และการระบุ Production ออกจากเครื่องนี้ ชุดออกเวอร์ชันที่ใช้ Rancher นี้ยังอยู่แต่จะ deploy ไม่ได้ ส่วนโปรแกรมที่รันอยู่ไม่ถูกแตะ",
      "Removes the token and the Production marks from this computer. Release setups that use this Rancher are kept but cannot deploy. What runs there is not touched.",
    ),
    confirm: tr("เลิกเชื่อมต่อ", "Disconnect"),
    onConfirm: () => void disconnectRancher(rancher),
  });
}

function TokenLife({ rancher: { tokenExpiresAt, isSaved } }: { rancher: RancherView }) {
  const t = useText();
  const [now] = useState(() => Date.now());
  const days = tokenExpiresAt ? Math.ceil((Date.parse(tokenExpiresAt) - now) / DAY) : null;
  const isShort = days !== null && days <= 7;
  return (
    <>
      {days !== null && !Number.isNaN(days) && (
        <span className={isShort ? "y" : ""}>
          , {days <= 1 ? t("token หมดอายุภายในวันนี้", "token expires within a day") : t(`token หมดอายุในอีก ${days} วัน`, `token expires in ${days} days`)}
        </span>
      )}
      {!isSaved && <span className="y">, {t("token ใช้ได้จนกว่าจะปิดโปรแกรม", "the token is kept until you close the app")}</span>}
    </>
  );
}

function Locked({ rancher }: { rancher: RancherView }) {
  const t = useText();
  return (
    <Empty
      title={
        rancher.needsToken
          ? t("ใส่ token ของ Rancher นี้อีกครั้ง", "Enter this Rancher’s token again")
          : t("Rancher ไม่รับ token นี้แล้ว", "Rancher no longer accepts this token")
      }
      detail={
        rancher.needsToken
          ? t(
              "ที่เก็บรหัสของระบบไม่ได้เก็บ token ไว้ วาง token ที่นี่เพื่อใช้ต่อ namespace ที่ระบุไว้ยังอยู่ครบ",
              "The system keychain does not hold the token. Paste it here to continue. Your marked namespaces are kept.",
            )
          : t(
              "token อาจหมดอายุหรือถูกลบ สร้างใหม่ใน Rancher แล้ววางที่นี่ namespace ที่ระบุไว้ยังอยู่ครบ ส่วนโปรแกรมที่รันอยู่ไม่ได้รับผลกระทบ",
              "It may have expired or been deleted. Create a new one in Rancher and paste it here. Your marked namespaces are kept, and running programs are not affected.",
            )
      }
    >
      <button className="btn pri" onClick={() => addRancher(rancher)}>
        {t("ใส่ token ใหม่", "Enter a new token")}
      </button>
    </Empty>
  );
}

function PlaceSelect() {
  const state = useStore();
  const { ranchers, clusters, rancherPlace } = state;
  const names = ranchers.flatMap(({ id, address }) => {
    const host = ranchers.length > 1 ? `${rancherHost(address)}: ` : "";
    const known = (clusters[id] ?? []).map((cluster) => ({ value: `${id}/${cluster.id}`, name: host + cluster.name }));
    // One that doesn't answer can still be chosen, to see why.
    return known.length ? known : [{ value: `${id}/`, name: host + "…" }];
  });
  return (
    <select
      className="inp"
      style={{ width: ranchers.length > 1 ? 280 : 170 }}
      aria-label="Cluster"
      value={rancherPlace ?? ""}
      onChange={(event) => set({ rancherPlace: event.target.value, selectedWorkload: null })}
    >
      {names.map(({ value, name }) => (
        <option key={value} value={value}>
          {name}
        </option>
      ))}
    </select>
  );
}

function Contents({ rancher, place }: { rancher: RancherView; place: string | null }) {
  const t = useText();
  const state = useStore();
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<Filter>("all");
  const contents = place ? state.clusterContents[place] : undefined;
  const error = state.rancherErrors[rancher.id] ?? (place ? state.rancherErrors[place] : undefined);
  const rollouts = Object.values(state.rollouts).filter(({ workload }) => workload.rancherId === rancher.id);
  if (!contents) {
    return (
      <>
        <div className="row">
          <PlaceSelect />
        </div>
        {error ? (
          <div className="row" role="alert" style={{ flexWrap: "wrap" }}>
            <p className="err">{errorText(error)}</p>
            <button className="btn" onClick={() => place && void loadPlace(place)}>
              {t("ลองอีกครั้ง", "Try again")}
            </button>
          </div>
        ) : (
          <p className="mut" role="status">
            {t("กำลังอ่านจาก Rancher", "Reading from Rancher")}
          </p>
        )}
      </>
    );
  }
  const kindOf = (namespace: string): Filter => contents.namespaces.find(({ name }) => name === namespace)?.environment ?? "none";
  const words = query.trim().toLowerCase();
  const count = (kind: Filter) =>
    contents.workloads.filter(({ key }) => kind === "all" || kindOf(key.namespace) === kind).length;
  const isShown = ({ key, containers }: Workload) =>
    (filter === "all" || kindOf(key.namespace) === filter) &&
    [key.name, key.namespace, ...containers.map(({ image }) => image)].join(" ").toLowerCase().includes(words);
  const shown = contents.workloads.filter(isShown);
  const namespaces = contents.namespaces.filter(({ name }) => shown.some(({ key }) => key.namespace === name));
  const filters: [Filter, string][] = [
    ["all", t("ทั้งหมด", "All")],
    ["production", ENVIRONMENTS.production.name],
    ["staging", ENVIRONMENTS.staging.name],
    ["development", ENVIRONMENTS.development.name],
    ["none", t("ยังไม่ระบุ", "Not marked")],
  ];
  return (
    <>
      {rollouts.map((rollout) => (
        <RolloutCard key={keyText(rollout.workload)} rollout={rollout} />
      ))}
      <div className="row" style={{ flexWrap: "wrap" }}>
        <PlaceSelect />
        <label className="grow" style={{ minWidth: 180, maxWidth: 280 }}>
          <input
            className="inp"
            value={query}
            spellCheck={false}
            placeholder={t("กรองด้วยชื่อหรือเวอร์ชัน", "Filter by name or version")}
            aria-label={t("กรอง workload", "Filter workloads")}
            onChange={(event) => setQuery(event.target.value)}
          />
        </label>
        {filters
          .filter(([kind]) => kind === "all" || kind === filter || count(kind) > 0)
          .map(([kind, name]) => (
            <button key={kind} className={`chip ${kind === filter ? "on" : ""}`} aria-pressed={kind === filter} onClick={() => setFilter(kind)}>
              {name}
              <span className="mut">{count(kind)}</span>
            </button>
          ))}
      </div>
      {error && (
        <p className="y" role="status">
          {t("ข้อมูลอาจไม่ล่าสุด: ", "This may be out of date: ")}
          {errorText(error)}
        </p>
      )}
      <div className="scrollx">
        <table className="tb srv dkt">
          <thead>
            <tr>
              <th scope="col" style={{ width: "29%" }}>Workload</th>
              <th scope="col" style={{ width: "27%" }}>{t("เวอร์ชันที่รันอยู่", "Running version")}</th>
              <th scope="col" style={{ width: "8%" }}>Pod</th>
              <th scope="col" style={{ width: "22%" }}>{t("สถานะ", "Status")}</th>
              <th scope="col" style={{ width: "14%" }}>{t("เปลี่ยนล่าสุด", "Last change")}</th>
            </tr>
          </thead>
          <tbody>
            {namespaces.map(({ name, environment }) => (
              <Fragment key={name}>
                <tr className="gr">
                  <th scope="row">
                    <div className="row">
                      <b className="full">{name}</b>
                      <MarkTape mark={environment} />
                    </div>
                  </th>
                  <td className="mut gcount" colSpan={4}>
                    {environment === null && t("ถือเป็น Production", "Treated as Production")}
                  </td>
                </tr>
                {shown
                  .filter(({ key }) => key.namespace === name)
                  .map((workload) => (
                    <WorkloadRow key={keyText(workload.key)} workload={workload} />
                  ))}
              </Fragment>
            ))}
          </tbody>
        </table>
      </div>
      {!shown.length && (
        <p className="mut">
          {contents.workloads.length
            ? t("ไม่มี workload ที่ตรงกับตัวกรองนี้", "No workload matches this filter")
            : t("บัญชีของคุณไม่เห็น workload ใน cluster นี้", "Your account sees no workloads in this cluster")}
        </p>
      )}
    </>
  );
}

function healthOf(workload: Workload, rollout: Rollout | undefined): { led: string; short: string; full: string; color: string } {
  const { health, message, ready } = workload;
  if (rollout?.state === "running" || health === "updating") {
    const text = tr("กำลังเปลี่ยน pod", "Replacing pods");
    return { led: "busy", short: text, full: text, color: "mut" };
  }
  if (rollout?.state === "failed" && health === "failing") {
    return { led: "fail", short: tr("เวอร์ชันใหม่เปิดไม่ขึ้น", "New version does not start"), full: rolloutProblem(rollout), color: "err" };
  }
  if (health === "failing") {
    const short = ready ? tr("บาง pod ไม่พร้อม", "Some pods are not ready") : tr("ไม่มี pod ที่พร้อม", "No pods are ready");
    return { led: "fail", short, full: message ? `${short} (${message})` : short, color: "err" };
  }
  const text = health === "stopped" ? tr("ตั้งไว้ 0 pod", "Scaled to 0 pods") : tr("ปกติ", "Healthy");
  return { led: health === "stopped" ? "" : "ready", short: text, full: text, color: "mut" };
}

function changedText(workload: Workload, language: State["settings"]["appearance"]["language"]): string {
  return workload.changedAt ? formatDate(Date.parse(workload.changedAt), language) : "";
}

function WorkloadRow({ workload }: { workload: Workload }) {
  const t = useText();
  const id = keyText(workload.key);
  const rollout = useStore((state) => state.rollouts[id]);
  const isSelected = useStore((state) => state.selectedWorkload === id);
  const language = useStore((state) => state.settings.appearance.language);
  const { led, short, full, color } = healthOf(workload, rollout);
  const { name, version } = splitImage(workload.containers[0]?.image ?? "");
  const more = workload.containers.length - 1;
  return (
    <tr className={isSelected ? "on" : ""}>
      <th scope="row">
        <div style={{ paddingLeft: 20, height: "100%" }}>
          <button className="cellb" aria-pressed={isSelected} onClick={() => set({ selectedWorkload: isSelected ? null : id })}>
            <i className={`led ${led}`} />
            <span className="nmh">
              <span className="full">{workload.key.name}</span>
              <span className="mut cut hst">
                {KINDS[workload.key.kind]}
                {workload.owner && t(`, ดูแลโดย ${workload.owner}`, `, managed by ${workload.owner}`)}
              </span>
            </span>
          </button>
        </div>
      </th>
      <td>
        <div className="nmh">
          <b className="mono cut" title={version}>
            {rollout?.state === "running" && rollout.kind !== "restart" && !rollout.container
              ? `${shortVersion(imageVersion(rollout.from))} → ${shortVersion(imageVersion(rollout.to))}`
              : shortVersion(version)}
          </b>
          <span className="mono mut cut hst" title={name}>
            {name}
            {more > 0 && t(` และอีก ${more} container`, ` and ${more} more`)}
          </span>
        </div>
      </td>
      <td>
        {workload.ready}/{workload.desired}
      </td>
      <td className={color} title={full}>
        {short}
      </td>
      <td className="mut">{changedText(workload, language)}</td>
    </tr>
  );
}

function RolloutCard({ rollout }: { rollout: Rollout }) {
  const t = useText();
  const { workload, container, kind, state, from, to, problem } = rollout;
  const mark = useStore((all) => markOf(all, workload));
  const version = shortVersion(imageVersion(to));
  const isRestart = kind === "restart";
  const isDone = state === "done";
  const isFailed = state === "failed";
  let title = isRestart ? t("กำลังรีสตาร์ต", "Restarting") : t(`กำลังเปลี่ยนเป็น ${version}`, `Changing to ${version}`);
  if (isDone && isRestart) title = t("รีสตาร์ตครบแล้ว", "Restarted");
  else if (isDone && kind === "back") title = t(`ย้อนกลับมาที่ ${version} แล้ว`, `Back on ${version}`);
  else if (isDone) title = t(`เปลี่ยนเป็น ${version} ครบแล้ว`, `Now on ${version}`);
  else if (isFailed && isUnknown(problem)) title = t("ไม่รู้ผลของการเปลี่ยนนี้", "The outcome is not known");
  else if (isFailed) title = t(`${version} เปิดไม่ขึ้น`, `${version} does not start`);
  const canGoBack = kind === "change" && !isUnknown(problem) && from !== to;
  return (
    <div className={`roll ${isDone ? "ok" : isFailed ? "fail" : "busy"}`} role="status">
      <div className="row" style={{ flexWrap: "wrap", gap: "6px 12px" }}>
        <MarkTape mark={mark} />
        <button className="lnk" onClick={() => set({ rancherPlace: `${workload.rancherId}/${workload.cluster}`, selectedWorkload: keyText(workload) })}>
          <b>
            {workload.name}
            {container && ` (${container})`}
          </b>
        </button>
        <span className="mut">{workload.namespace}</span>
        <b className={isDone ? "ok" : isFailed ? "err" : ""}>{title}</b>
      </div>
      <RolloutPods rollout={rollout} />
      {isFailed && <p style={{ overflowWrap: "anywhere" }}>{rolloutProblem(rollout)}</p>}
      <div className="row" style={{ flexWrap: "wrap" }}>
        {canGoBack && (
          <button className={`btn ${isFailed ? "pri" : ""}`} onClick={() => openChange({ workload, action: "back", container, to: from })}>
            {t(`กลับไป ${shortVersion(imageVersion(from))}`, `Go back to ${shortVersion(imageVersion(from))}`)}
          </button>
        )}
        {isFailed && !isRestart && !isUnknown(problem) && (
          <button className="btn" onClick={() => openChange({ workload, action: "version", container, to: "" })}>
            {t("ใส่เวอร์ชันอื่น", "Enter another version")}
          </button>
        )}
        {state !== "running" && (
          <button className="btn" onClick={() => dismissRollout(rollout)}>
            {t("ปิดแถบนี้", "Dismiss")}
          </button>
        )}
      </div>
    </div>
  );
}

function isUnknown(problem: Rollout["problem"]): boolean {
  return problem === "lost" || problem === "replaced" || problem === "paused";
}

/* The side panel */

const DETAIL_MS = 8000;

function useDetail(workload: Workload, isMoving: boolean): { detail: WorkloadDetail | null; error: string | null } {
  const [result, setResult] = useState<{ detail: WorkloadDetail | null; error: string | null }>({ detail: null, error: null });
  const key = useRef(workload.key);
  useEffect(() => {
    let isOver = false;
    const read = async () => {
      if (document.hidden) return;
      try {
        const detail = await ipc.readWorkload(key.current);
        if (!isOver) setResult({ detail, error: null });
      } catch (reason) {
        if (!isOver) setResult(({ detail }) => ({ detail, error: errorText(asAppError(reason)) }));
      }
    };
    void read();
    const timer = setInterval(() => void read(), isMoving ? 2500 : DETAIL_MS);
    return () => {
      isOver = true;
      clearInterval(timer);
    };
  }, [isMoving]);
  return result;
}

function WorkloadPanel({ workload }: { workload: Workload }) {
  const t = useText();
  const { key, containers, canChange, owner, desired, ready } = workload;
  const id = keyText(key);
  const rollout = useStore((state) => state.rollouts[id]);
  const mark = useStore((state) => markOf(state, key));
  const cluster = useStore((state) => clusterName(state, key.rancherId, key.cluster));
  const language = useStore((state) => state.settings.appearance.language);
  const isMoving = rollout?.state === "running" || workload.health === "updating";
  const { detail, error } = useDetail(workload, isMoving);
  const { led, full, color } = healthOf(workload, rollout);
  const main = splitImage(containers[0]?.image ?? "");
  const pick = (action: WorkloadDialog["action"], container: string | null = null, to = "") =>
    openChange({ workload: key, action, container, to });
  const earlier = earlierVersions(detail, containers[0]?.name);
  return (
    <aside className="insp dkin" aria-label={key.name}>
      <div className="col" style={{ gap: 8, alignItems: "flex-start" }}>
        <div className="row" style={{ width: "100%" }}>
          <MarkTape mark={mark} />
          <span className="mut grow full" title={`${cluster} / ${key.namespace}`}>{key.namespace}</span>
          <IconButton label={t("ปิด", "Close")} onClick={() => set({ selectedWorkload: null })}>
            <X size={16} />
          </IconButton>
        </div>
        <div className="row" style={{ maxWidth: "100%" }}>
          <i className={`led ${led}`} />
          <h2 className="full" style={{ fontSize: 18 }}>{key.name}</h2>
        </div>
        <p className={color} style={{ overflowWrap: "anywhere" }}>{full}</p>
      </div>
      <div className="fp mono">
        <span className="mut">{main.name}</span>
        <br />
        <span style={{ fontSize: 17, fontWeight: 600, overflowWrap: "anywhere" }}>{main.version}</span>
        {containers.slice(1).map(({ name, image }) => (
          <div key={name}>
            <span className="mut">{name}</span> {shortVersion(imageVersion(image))}
          </div>
        ))}
      </div>
      {canChange ? (
        <div className="row">
          <button className="btn pri grow" disabled={isMoving} onClick={() => pick("version")}>
            {t("เปลี่ยนเวอร์ชัน", "Change version")}
          </button>
          <button className="btn" disabled={isMoving} onClick={() => pick("restart")}>
            <RotateCw size={15} />
            {t("รีสตาร์ต", "Restart")}
          </button>
        </div>
      ) : (
        <p className="mut">
          {t(
            "บัญชี Rancher ของคุณดู project นี้ได้อย่างเดียว ขอสิทธิ์ Member จากผู้ดูแลถ้าต้องการเปลี่ยนเวอร์ชัน",
            "Your Rancher account can only view this project. Ask its admin for the Member role to change versions.",
          )}
        </p>
      )}
      {owner && (
        <p className="y">
          {t(
            `${owner} ดูแลตัวนี้อยู่ การเปลี่ยนที่นี่อาจถูกเขียนทับเมื่อ deploy ครั้งถัดไป`,
            `${owner} manages this one. A change here may be overwritten by the next deploy.`,
          )}
        </p>
      )}
      <dl className="dl">
        <dt>{t("ชนิด", "Kind")}</dt>
        <dd>{KINDS[key.kind]}</dd>
        <dt>{t("Pod ที่พร้อม", "Pods ready")}</dt>
        <dd>
          {ready}/{desired}
        </dd>
        <dt>{t("เปลี่ยนล่าสุด", "Last change")}</dt>
        <dd>{changedText(workload, language)}</dd>
      </dl>
      {error && <p className="err" role="alert">{error}</p>}
      {detail && (
        <>
          <div className="col" style={{ gap: 6 }}>
            <h2>Pod</h2>
            {detail.pods.map((pod) => (
              <div key={pod.name} className="kv" style={{ fontSize: 12.5 }} title={pod.message ?? undefined}>
                <i className={`led ${pod.isReady ? "ready" : pod.status === "Running" || pod.status === "Pending" || pod.status === "ContainerCreating" ? "busy" : "fail"}`} />
                <span className="grow">
                  <span className="mono full">{pod.name}</span>
                  <br />
                  <span className="mut">{podText(pod, containers[0]?.name)}</span>
                </span>
                <button
                  className="btn"
                  style={{ height: 28, padding: "0 10px" }}
                  aria-label={t(`เปิด shell ใน ${pod.name}`, `Open a shell in ${pod.name}`)}
                  onClick={() => openPodShell(key, pod)}
                >
                  Shell
                </button>
              </div>
            ))}
            {!detail.pods.length && <p className="mut">{t("ไม่มี pod", "No pods")}</p>}
          </div>
          {earlier.length > 0 && (
            <div className="col" style={{ gap: 6 }}>
              <h2>{t("เวอร์ชันก่อนหน้า", "Earlier versions")}</h2>
              {earlier.map(({ image, at }) => (
                <div key={image} className="kv">
                  <b className="mono cut" title={image}>{shortVersion(imageVersion(image))}</b>
                  <span className="mut grow">{at && formatDate(Date.parse(at), language)}</span>
                  {canChange && (
                    <button
                      className="btn"
                      style={{ height: 28, padding: "0 10px" }}
                      disabled={isMoving}
                      aria-label={t(`ย้อนกลับไป ${imageVersion(image)}`, `Go back to ${imageVersion(image)}`)}
                      onClick={() => pick("back", containers.length > 1 ? containers[0]!.name : null, image)}
                    >
                      {t("ย้อนกลับ", "Go back")}
                    </button>
                  )}
                </div>
              ))}
            </div>
          )}
          <PodLog workload={workload} pods={detail.pods} />
          <Events detail={detail} />
        </>
      )}
    </aside>
  );
}

function podText(pod: Pod, container: string | undefined): string {
  if (pod.isReady || pod.status === "Running") {
    const image = pod.containers.find(({ name }) => name === container)?.image;
    const version = image ? shortVersion(imageVersion(image)) : pod.status;
    return pod.restarts ? tr(`${version}, เริ่มใหม่ ${pod.restarts} ครั้ง`, `${version}, ${pod.restarts} restarts`) : version;
  }
  return pod.status;
}

function PodLog({ workload, pods }: { workload: Workload; pods: Pod[] }) {
  const t = useText();
  // The one in trouble is the one to read, and otherwise the newest.
  const first = pods.find(({ isReady }) => !isReady) ?? pods.find(({ isNew }) => isNew) ?? pods[0];
  const [chosenPod, setPod] = useState<string | null>(null);
  const [container, setContainer] = useState(workload.containers[0]?.name ?? "");
  const [reads, setReads] = useState(0);
  const [log, setLog] = useState<{ text: string; error: string | null } | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const pod = pods.find(({ name }) => name === chosenPod) ?? first;
  const podName = pod?.name;
  // After a crash the lines that say why are in the container that ended.
  const previous = !pod?.isReady && (pod?.restarts ?? 0) > 0;
  const key = useRef(workload.key);
  useEffect(() => {
    if (!podName) return;
    let isOver = false;
    const read = (before: boolean): Promise<string> => ipc.readPodLog(key.current, podName, container, 200, before);
    // There may be no earlier container after all.
    const work = previous ? read(true).then((text) => text || read(false), () => read(false)) : read(false);
    work.then(
      (text) => !isOver && setLog({ text, error: null }),
      (reason: unknown) => !isOver && setLog({ text: "", error: errorText(asAppError(reason)) }),
    );
    return () => {
      isOver = true;
    };
  }, [podName, container, previous, reads]);
  useEffect(() => {
    if (box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [log]);
  if (!pod) return null;
  const lines = logLines(log?.text ?? "");
  return (
    <div className="col" style={{ gap: 6 }}>
      <div className="row">
        <h2 className="grow">{t("log ล่าสุด", "Recent log")}</h2>
        <IconButton label={t("อ่าน log ใหม่", "Read the log again")} onClick={() => setReads(reads + 1)}>
          <RotateCw size={15} />
        </IconButton>
      </div>
      {(pods.length > 1 || workload.containers.length > 1) && (
        <div className="row">
          {pods.length > 1 && (
            <select className="inp" aria-label="Pod" value={podName} onChange={(event) => setPod(event.target.value)}>
              {pods.map(({ name }) => (
                <option key={name}>{name}</option>
              ))}
            </select>
          )}
          {workload.containers.length > 1 && (
            <select className="inp" aria-label="Container" value={container} onChange={(event) => setContainer(event.target.value)}>
              {workload.containers.map(({ name }) => (
                <option key={name}>{name}</option>
              ))}
            </select>
          )}
        </div>
      )}
      {log?.error && <p className="err" style={{ overflowWrap: "anywhere" }}>{log.error}</p>}
      {!log && <p className="mut">{t("กำลังอ่าน log", "Reading the log")}</p>}
      {log && !log.error && !lines.length && <p className="mut">{t("ยังไม่มี log", "The log is empty")}</p>}
      {lines.length > 0 && (
        <div ref={box} className="fp mono" tabIndex={0} style={{ fontSize: 12, maxHeight: 180, overflow: "auto" }}>
          {lines.map((line, index) => (
            <div key={index}>
              <span className="mut">{line.time}</span> {line.text}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}

function Events({ detail: { events } }: { detail: WorkloadDetail }) {
  const t = useText();
  const warnings = events.filter(({ isWarning }) => isWarning).slice(0, 5);
  if (!warnings.length) return null;
  return (
    <div className="col" style={{ gap: 6 }}>
      <h2>{t("Kubernetes เตือนว่า", "Kubernetes warns")}</h2>
      {warnings.map(({ reason, message, about, at }) => (
        <p key={`${about} ${reason} ${at}`} style={{ fontSize: 12.5, overflowWrap: "anywhere" }}>
          <b>{reason}</b> <span className="mut">{message}</span>
        </p>
      ))}
    </div>
  );
}
