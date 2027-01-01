// Adds services, files, containers or pods to the log page, from several servers at once.
import { Check } from "lucide-react";
import { useState, type FormEvent, type ReactNode } from "react";
import type { LogPlace } from "../ipc/bindings/LogPlace";
import { groupOf, groupWorkloads } from "../lib/workloads";
import { keyText } from "../lib/images";
import { placeKey } from "../lib/logs";
import { showPlaces } from "../state/logs";
import { clusterName, markOf, useClusters, usePlaces } from "../state/rancher";
import { readyPlaces } from "../state/release";
import { useStore, useText } from "../state/store";
import { CloseButton, closeOverlays, Modal, Segments, Tape } from "./parts";
import { MarkTape } from "./Rollout";

type Kind = LogPlace["kind"];

const IDEAS: Partial<Record<Kind, string[]>> = {
  service: ["nginx", "postgresql", "ssh", "docker", "cron"],
  file: ["/var/log/nginx/error.log", "/var/log/nginx/access.log", "/var/log/syslog"],
};

interface Choice {
  id: string;
  name: string;
  tape?: ReactNode;
  /** What the filter looks in. */
  words: string;
}

const isName = (name: string) => /^[A-Za-z0-9_][\w.\-@:\\]*$/.test(name);
const isPath = (path: string) => /^(~\/|\/)./.test(path) && !path.endsWith("/");

export function LogSourcesDialog() {
  const t = useText();
  const state = useStore();
  const { servers, clusterContents, ranchers, logs } = state;
  const [kind, setKind] = useState<Kind>("service");
  const [name, setName] = useState("");
  const [chosen, setChosen] = useState<string[]>([]);
  const [filter, setFilter] = useState("");
  const [error, setError] = useState("");
  const isPods = kind === "pods";
  useClusters();
  usePlaces(isPods ? readyPlaces(state) : []);
  const workloads = Object.values(clusterContents).flatMap(({ workloads }) => workloads);
  const all: Choice[] = isPods
    ? workloads.map(({ key }) => ({ id: keyText(key), name: key.name, words: `${key.namespace} / ${key.name}` }))
    : servers.map(({ id, name, environment }) => ({ id, name, words: name, tape: <Tape environment={environment} short /> }));
  const shown = all.filter(({ id, words }) => chosen.includes(id) || words.toLowerCase().includes(filter.trim().toLowerCase()));
  const shownIds = new Set(shown.map(({ id }) => id));
  const groups = groupWorkloads(workloads.filter(({ key }) => shownIds.has(keyText(key))));
  const hasClusters = new Set(workloads.map(({ key }) => `${key.rancherId}/${key.cluster}`)).size > 1;
  const picked = all.filter(({ id }) => chosen.includes(id));
  const change = (next: Kind) => {
    if ((next === "pods") !== isPods) setChosen([]);
    setKind(next);
    setName("");
    setFilter("");
    setError("");
  };
  const add = (event: FormEvent) => {
    event.preventDefault();
    const text = name.trim();
    if (kind === "file" && !isPath(text)) return setError(t("ใส่ที่อยู่ไฟล์เต็ม เช่น /var/log/syslog", "Enter the whole path, such as /var/log/syslog"));
    if ((kind === "service" || kind === "container") && !isName(text)) {
      return setError(t("ใส่ชื่ออย่างเดียว เช่น nginx", "Enter only the name, such as nginx"));
    }
    const places = picked.flatMap(({ id }): LogPlace[] => {
      if (kind === "pods") return workloads.filter(({ key }) => keyText(key) === id).map(({ key }) => ({ kind, workload: key }));
      return [kind === "file" ? { kind, serverId: id, path: text } : { kind, serverId: id, name: text }];
    });
    const have = logs.places.map(placeKey);
    const fresh = places.filter((place) => !have.includes(placeKey(place)));
    if (!fresh.length) return setError(t("แหล่งนี้อยู่ในหน้าแล้ว", "These are on the page already"));
    if (have.length + fresh.length > 20) return setError(t("ดูพร้อมกันได้ไม่เกิน 20 แหล่ง", "At most 20 sources at once"));
    closeOverlays();
    showPlaces([...logs.places, ...fresh]);
  };
  const choice = ({ id, name, tape }: Pick<Choice, "id" | "name" | "tape">) => {
    const isOn = chosen.includes(id);
    return (
      <button
        type="button"
        key={id}
        className="it"
        role="checkbox"
        aria-checked={isOn}
        onClick={() => {
          setError("");
          setChosen(isOn ? chosen.filter((one) => one !== id) : [...chosen, id]);
        }}
      >
        <span className={`cb ${isOn ? "on" : ""}`}>{isOn && <Check size={13} strokeWidth={3} />}</span>
        <span className="grow full">{name}</span>
        {tape}
      </button>
    );
  };
  const title = t("เพิ่มแหล่ง log", "Add log sources");
  const count = picked.length;
  return (
    <Modal label={title} width={620}>
      <form className="col" style={{ padding: "22px 24px", gap: 16, overflow: "auto" }} onSubmit={add}>
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        <div className="row">
          <Segments<Kind>
            label={t("ชนิด", "Kind")}
            value={kind}
            options={[
              ["service", "service"],
              ["file", t("ไฟล์", "File")],
              ["container", "container"],
              ["pods", "pod"],
            ]}
            onChange={change}
          />
        </div>
        {!isPods && (
          <div className="col" style={{ gap: 8 }}>
            <label className="fld">
              {kind === "service" ? t("ชื่อ service", "Service name") : kind === "file" ? t("ที่อยู่ไฟล์", "File path") : t("ชื่อ container", "Container name")}
              <input
                key={kind}
                className="inp mono"
                autoFocus
                spellCheck={false}
                value={name}
                onChange={(event) => {
                  setName(event.target.value);
                  setError("");
                }}
              />
            </label>
            {IDEAS[kind] && (
              <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
                {IDEAS[kind].map((idea) => (
                  <button type="button" key={idea} className={`chip tagc mono ${name === idea ? "on" : ""}`} onClick={() => setName(idea)}>
                    {idea}
                  </button>
                ))}
              </div>
            )}
          </div>
        )}
        <div className="col" style={{ gap: 8 }}>
          <h2>{isPods ? "Workload" : t("อ่านจากเครื่องไหน", "Which servers")}</h2>
          {all.length > 10 && (
            <input
              className="inp"
              placeholder={t("กรองด้วยชื่อ", "Filter by name")}
              aria-label={t("กรองด้วยชื่อ", "Filter by name")}
              value={filter}
              onChange={(event) => setFilter(event.target.value)}
            />
          )}
          {all.length === 0 && (
            <p className="mut">
              {isPods
                ? ranchers.length
                  ? t("กำลังอ่านรายการจาก Rancher", "Reading the list from Rancher")
                  : t("เชื่อม Rancher ก่อน แล้ว workload จะขึ้นที่นี่", "Connect Rancher first. Its workloads then show up here.")
                : t("เพิ่มเซิร์ฟเวอร์ก่อน", "Add a server first")}
            </p>
          )}
          {isPods ? (
            <div className="ldg">
              {groups.map((keys) => {
                const [first] = keys;
                const cluster = hasClusters ? `${clusterName(state, first.rancherId, first.cluster)} / ` : "";
                return (
                  <div key={groupOf(first)} role="group" aria-label={cluster + first.namespace}>
                    <div className="row ldh">
                      <span className="full">
                        {cluster && <span className="mut">{cluster}</span>}
                        <b>{first.namespace}</b>
                      </span>
                      <MarkTape mark={markOf(state, first)} />
                    </div>
                    <div className="ldl">{keys.map((key) => choice({ id: keyText(key), name: key.name }))}</div>
                  </div>
                );
              })}
            </div>
          ) : (
            <div className="ldl ldg">{shown.map(choice)}</div>
          )}
        </div>
        {error && (
          <p className="err" role="alert">
            {error}
          </p>
        )}
        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button type="button" className="btn" onClick={closeOverlays}>
            {t("ยกเลิก", "Cancel")}
          </button>
          <button className="btn pri" disabled={!count || (!isPods && !name.trim())}>
            {count ? t(`เพิ่ม ${count} แหล่ง`, `Add ${count} ${count === 1 ? "source" : "sources"}`) : t("เพิ่ม", "Add")}
          </button>
        </div>
      </form>
    </Modal>
  );
}
