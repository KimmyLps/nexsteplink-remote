// Compares what two environments give the same program. Reads only.
import { ArrowLeftRight, Copy, Lock, RotateCw } from "lucide-react";
import { useState } from "react";
import type { ConfigRow } from "../ipc/bindings/ConfigRow";
import type { ConfigShown } from "../ipc/bindings/ConfigShown";
import type { DeployTarget } from "../ipc/bindings/DeployTarget";
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import type { Track } from "../ipc/bindings/Track";
import { configPlaces, groupOfRow, missingRows, placeBefore, placeId, sortRows, type ConfigFilter, type ConfigPlace } from "../lib/config-compare";
import { imageVersion } from "../lib/images";
import { copyMissing, keepRow, leaveConfig, openConfig, placeName, rowName, useComparison } from "../state/config";
import { markOf, useClusters, usePlaces } from "../state/rancher";
import { readyPlaces, targetImage } from "../state/release";
import { set, tr, useStore, useText } from "../state/store";
import { MarkTape } from "./Rollout";

export function ConfigPage() {
  const state = useStore();
  const view = state.configView;
  const app = state.releaseApps.find(({ id }) => id === view?.appId);
  useClusters();
  usePlaces(readyPlaces(state));
  if (!view || !app) return null;
  const places = configPlaces(app);
  const left = places.find(({ id }) => id === view.left);
  const right = places.find(({ id }) => id === view.right);
  if (!left || !right) return null;
  return <Comparison app={app} places={places} left={left} right={right} isRun={view.isRun} />;
}

function Comparison({ app, places, left, right, isRun }: { app: ReleaseApp; places: ConfigPlace[]; left: ConfigPlace; right: ConfigPlace; isRun: boolean }) {
  const t = useText();
  const state = useStore();
  const [reads, setReads] = useState(0);
  const [filter, setFilter] = useState<ConfigFilter>("need");
  const [text, setText] = useState("");
  const { found, error, change } = useComparison(app.id, left, right, reads);
  const [from, to] = [placeName(state, left), placeName(state, right)];
  const rows = found?.rows ?? [];
  const need = rows.filter(({ needsLook }) => needsLook);
  const missing = missingRows(rows);
  const pick = (next: { left?: string; right?: string }) =>
    set(({ configView }) => {
      if (!configView) return {};
      const swaps = next.left === configView.right || next.right === configView.left;
      const pair = swaps ? { left: configView.right, right: configView.left } : next;
      return { configView: { ...configView, ...pair } };
    });
  const words = text.trim().toLowerCase();
  const shown = sortRows(rows).filter(
    (row) => (filter === "all" || groupOfRow(row) === filter) && `${rowName(row)} ${sourceText(row)}`.toLowerCase().includes(words),
  );
  const wire = `cbl ${!found ? "" : missing.length ? "bd" : need.length ? "st" : "dn"}`;
  let [summary, look] = [t(`${to} มีครบ และดูทุกจุดที่ต่างแล้ว`, `Nothing is missing in ${to}, and every difference has been looked at`), "ok"];
  if (need.length) [summary, look] = [t(`${to} มีครบ เหลือค่าที่ควรดู ${need.length} จุด`, `Nothing is missing in ${to}. ${need.length} worth a look.`), "y"];
  if (missing.length) [summary, look] = [t(`${to} ขาด ${missing.length} ตัวที่ ${from} มี`, `${to} is missing ${missing.length} that ${from} has`), "err"];
  const filters: [ConfigFilter, string][] = [
    ["need", t("ควรดู", "To look at")],
    ["kept", t("ต่างแต่ไม่ต้องดู", "Different, fine")],
    ["same", t("เหมือนกัน", "Same")],
    ["all", t("ทั้งหมด", "All")],
  ];
  return (
    <section className="page">
      <div className="row" style={{ flexWrap: "wrap", gap: "10px 12px" }}>
        <h1 className="grow">{t(`เทียบ config ของ ${app.name}`, `Compare config of ${app.name}`)}</h1>
        <button className="btn" onClick={() => setReads(reads + 1)}>
          <RotateCw size={15} />
          {t("อ่านใหม่", "Read again")}
        </button>
        <button className={`btn ${isRun ? "pri" : ""}`} onClick={leaveConfig}>
          {isRun ? t("กลับไปที่รอบนี้", "Back to the run") : t("กลับไปหน้าออกเวอร์ชัน", "Back to Releases")}
        </button>
      </div>
      <div className="cfh">
        <PlacePicker label={t("เทียบจาก", "Compare from")} places={places} value={left} onChange={(id) => pick({ left: id })} />
        <span className="cfx">
          <i className={wire} />
          <button className="ico" aria-label={t("สลับข้าง", "Swap sides")} title={t("สลับข้าง", "Swap sides")} onClick={() => pick({ left: right.id })}>
            <ArrowLeftRight size={16} />
          </button>
          <i className={wire} />
        </span>
        <PlacePicker label={t("เทียบกับ", "Compare with")} places={places} value={right} onChange={(id) => pick({ right: id })} />
      </div>
      {error && <p className="err" role="alert">{error}</p>}
      {!found && !error && <p className="mut">{t("กำลังอ่าน config ของทั้งสองฝั่ง", "Reading the config of both sides")}</p>}
      {found && (
        <>
          <div className="col" style={{ gap: 6 }} role="status">
            <h2 className={look} style={{ fontSize: 17 }}>{summary}</h2>
            {missing.length > 0 && (
              <div className="row" style={{ flexWrap: "wrap", gap: "8px 14px", alignItems: "flex-start" }}>
                <p className="grow" style={{ minWidth: 260, maxWidth: "72ch" }}>
                  {t(
                    "ค่าที่เพิ่มใน ConfigMap หรือ Secret จะมีผลกับ pod ที่เปิดใหม่ ถ้าเพิ่มก่อน deploy รอบนี้ pod ใหม่จะได้ค่าไปเลย",
                    "Values added to a ConfigMap or Secret reach pods that start afterwards. Add them before this deploy and the new pods will have them.",
                  )}
                </p>
                <button className="btn" onClick={() => copyMissing(rows)}>
                  <Copy size={15} />
                  {t("คัดลอกรายการที่ขาด", "Copy what is missing")}
                </button>
              </div>
            )}
            {found.unreadable.map((namespace) => (
              <p key={namespace} className="row y" style={{ alignItems: "flex-start", maxWidth: "80ch" }}>
                <Lock size={15} style={{ flex: "none", marginTop: 2 }} />
                <span>
                  {t(
                    `บัญชี Rancher ของคุณอ่าน ConfigMap หรือ Secret บางตัวใน ${namespace} ไม่ได้ จึงเห็นแค่ชื่อที่ workload เรียกใช้ และบอกไม่ได้ว่าค่าเหมือนกันหรือไม่`,
                    `Your Rancher account cannot read some ConfigMaps or Secrets in ${namespace}, so only the names the workload uses are shown, and equal values cannot be spotted.`,
                  )}
                </span>
              </p>
            ))}
          </div>
          <div className="row" style={{ flexWrap: "wrap" }}>
            {filters.map(([id, name]) => (
              <button key={id} className={`chip ${filter === id ? "on" : ""}`} aria-pressed={filter === id} onClick={() => setFilter(id)}>
                {name}
                <span className="mut">{id === "all" ? rows.length : rows.filter((row) => groupOfRow(row) === id).length}</span>
              </button>
            ))}
            <span className="grow" />
            <input
              className="inp"
              style={{ width: 230 }}
              value={text}
              spellCheck={false}
              placeholder={t("กรองด้วยชื่อ", "Filter by name")}
              aria-label={t("กรองค่าด้วยชื่อ", "Filter values by name")}
              onChange={(event) => setText(event.target.value)}
            />
          </div>
          {shown.length > 0 ? (
            <div className="scrollx">
              <table className="tb cft">
                <thead>
                  <tr>
                    <th scope="col" style={{ width: "25%" }}>{t("ชื่อ", "Name")}</th>
                    <th scope="col" style={{ width: "23%" }}>{from}</th>
                    <th scope="col" style={{ width: "23%" }}>{to}</th>
                    <th scope="col" style={{ width: "29%" }}>{t("ผล", "Result")}</th>
                  </tr>
                </thead>
                <tbody>
                  {shown.map((row) => (
                    <Row key={row.id} row={row} from={from} to={to} onKeep={() => void keepRow(app.id, left, right, row, change)} />
                  ))}
                </tbody>
              </table>
            </div>
          ) : (
            <p className="mut">{words ? t("ไม่มีชื่อที่ตรงกับคำค้น", "No name matches") : t("ไม่มีอะไรในหมวดนี้", "Nothing in this group")}</p>
          )}
          <p className="mut row" style={{ alignItems: "flex-start", fontSize: 12.5, maxWidth: "84ch" }}>
            <Lock size={13} style={{ flex: "none", marginTop: 3 }} />
            <span>
              {t(
                "ค่าลับถูกเทียบในเครื่องของคุณแล้วทิ้งทันที ไม่แสดง ไม่บันทึก และไม่ส่งไปที่อื่น",
                "Secrets are compared on this computer and dropped at once. They are never shown, saved or sent anywhere.",
              )}
            </span>
          </p>
        </>
      )}
    </section>
  );
}

function PlacePicker({ label, places, value, onChange }: { label: string; places: ConfigPlace[]; value: ConfigPlace; onChange: (id: string) => void }) {
  const t = useText();
  const state = useStore();
  const image = targetImage(state, value.target);
  return (
    <label className="cfe">
      <MarkTape mark={markOf(state, value.target.workload)} name={value.name || undefined} />
      <select className="inp" aria-label={label} value={value.id} onChange={(event) => onChange(event.target.value)}>
        {places.map((place) => (
          <option key={place.id} value={place.id}>
            {place.target.workload.namespace} / {[place.target.workload.name, placeName(state, place)].filter((text) => text !== place.target.workload.namespace).join(", ")}
          </option>
        ))}
      </select>
      <small className="mut full">
        {image && (
          <>
            {t("รันอยู่", "Running")} <span className="mono">{imageVersion(image)}</span>
          </>
        )}
      </small>
    </label>
  );
}

function sourceText({ what, source }: ConfigRow): string {
  if (what === "memory" || what === "cpu" || what === "readiness") return tr("ตั้งค่าของ workload", "Workload setting");
  const file = what === "file" ? tr("ไฟล์จาก ", "File from ") : "";
  if (source.kind === "secret") return `${file}Secret ${source.name}`;
  if (source.kind === "configMap") return `${file}ConfigMap ${source.name}`;
  return tr("env ใน workload", "env in the workload");
}

function resultText(row: ConfigRow, from: string, to: string): [string, string] {
  if (row.isKept) return [row.finding === "missing" ? tr("ไม่ต้องใช้", "Not needed") : tr("ตั้งใจให้เป็นแบบนี้", "Meant to be so"), "mut"];
  switch (row.warning) {
    case "sameSecret":
      return [tr(`ใช้รหัสเดียวกับ ${from}`, `Same secret as ${from}`), "y"];
    case "testSystem":
      return [tr("ชี้ไปที่ระบบทดสอบ", "Points at a test system"), "y"];
    case "debugLog":
      return [tr("เปิด log ละเอียดอยู่", "Debug logging is on"), "y"];
    case "less":
      return [tr(`${to} ได้น้อยกว่า`, `${to} gets less`), "y"];
    case null:
  }
  switch (row.finding) {
    case "missing":
      return [tr(`ไม่มีใน ${to}`, `Not in ${to}`), "err"];
    case "extra":
      return [tr(`มีแค่ใน ${to}`, `Only in ${to}`), "y"];
    case "unknown":
      return [tr("เทียบค่าไม่ได้", "Cannot compare"), "mut"];
    case "same":
      return [tr("เหมือนกัน", "Same"), "mut"];
    case "different":
      return row.needsLook ? [tr("ค่าต่างกัน", "Different"), "y"] : [tr("ต่างกันตามปกติ", "Different, as it should be"), "mut"];
  }
}

function Row({ row, from, to, onKeep }: { row: ConfigRow; from: string; to: string; onKeep: () => void }) {
  const t = useText();
  const [result, look] = resultText(row, from, to);
  let action = row.finding === "missing" ? t("ไม่ต้องใช้", "Not needed") : t("ตั้งใจแล้ว", "It is meant");
  if (row.isKept) action = t("เอากลับมาดู", "Look again");
  return (
    <tr>
      <th scope="row">
        <div className="nmh">
          <b className={`full ${row.what === "variable" || row.what === "file" ? "mono" : ""}`}>{rowName(row)}</b>
          <span className="mut full hst">{sourceText(row)}</span>
        </div>
      </th>
      <td>
        <Value shown={row.left} />
      </td>
      <td>
        <Value shown={row.right} isGap={row.needsLook && row.finding === "missing"} />
      </td>
      <td>
        <div className="row">
          <span className={`${look} grow cfs`}>{result}</span>
          {(row.needsLook || row.isKept) && (
            <button className="btn ghost" style={{ height: 28, padding: "0 9px" }} onClick={onKeep}>
              {action}
            </button>
          )}
        </div>
      </td>
    </tr>
  );
}

function Value({ shown, isGap }: { shown: ConfigShown; isGap?: boolean }) {
  const t = useText();
  switch (shown.kind) {
    case "none":
      return <span className={isGap ? "cfv gap" : "mut"}>{t("ไม่มี", "None")}</span>;
    case "value":
      return shown.text ? (
        <span className="mono cfv" title={shown.text}>{shown.text}</span>
      ) : (
        <span className="mut">{t("ค่าว่าง", "Empty")}</span>
      );
    case "file":
      return <span className="mut">{t(`${shown.lines} บรรทัด`, shown.lines === 1 ? "1 line" : `${shown.lines} lines`)}</span>;
    case "hidden":
    case "unreadable":
      return (
        <span className="row mut" style={{ gap: 6 }}>
          <Lock size={13} />
          {shown.kind === "hidden" ? t("ตั้งไว้แล้ว", "Is set") : t("อ่านไม่ได้", "Not readable")}
        </span>
      );
  }
}

/** What the config says before a release changes an environment. It informs, and holds nothing up. */
export function ConfigNotes({ app, track, targets }: { app: ReleaseApp; track: Track; targets: DeployTarget[] }) {
  const places = configPlaces(app);
  const wanted = places.filter(({ id }) => targets.some((target) => placeId(target) === id));
  return wanted.map((right) => {
    const left = placeBefore(places, right.id);
    return left && <ConfigNote key={right.id} app={app} track={track} left={left} right={right} isOnly={wanted.length === 1} />;
  });
}

function ConfigNote({ app, track, left, right, isOnly }: { app: ReleaseApp; track: Track; left: ConfigPlace; right: ConfigPlace; isOnly: boolean }) {
  const t = useText();
  const state = useStore();
  const { found, error } = useComparison(app.id, left, right);
  const own = isOnly ? "" : ` (${right.target.workload.name})`;
  const [from, to] = [placeName(state, left), placeName(state, right) + own];
  if (error) return <p className="mut">{t(`เทียบ config กับ ${from} ไม่ได้: ${error}`, `Couldn't compare config with ${from}: ${error}`)}</p>;
  if (!found) return <p className="mut">{t(`กำลังเทียบ config กับ ${from}`, `Comparing config with ${from}`)}</p>;
  const missing = missingRows(found.rows);
  const count = found.rows.filter(({ needsLook }) => needsLook).length;
  const rest = count - missing.length;
  let title = t(`config ครบเหมือน ${from}`, `Config matches ${from}`);
  if (count) title = t(`config ต่างจาก ${from} ${count} จุดที่ยังไม่ได้ดู`, `${count} config differences from ${from} not looked at yet`);
  if (missing.length) {
    title = t(`${to} ยังขาดค่าที่ ${from} มี ${missing.length} ตัว`, `${to} is missing ${missing.length} ${missing.length > 1 ? "values" : "value"} that ${from} has`);
  } else if (own) title += own;
  return (
    <div className={`rcm ${missing.length ? "err" : count ? "y" : ""}`}>
      <div className="row" style={{ flexWrap: "wrap" }}>
        <b className={`grow ${missing.length ? "err" : ""}`}>{title}</b>
        {count > 0 && (
          <button className="btn" style={{ height: 28, padding: "0 10px" }} onClick={() => openConfig(app, track.id, right.id, true)}>
            {t("ดูที่ต่างกัน", "See the differences")}
          </button>
        )}
      </div>
      {missing.length > 0 && (
        <div className="cfn mono">
          {missing.slice(0, 8).map((row) => (
            <span key={row.id} className="full">{rowName(row)}</span>
          ))}
          {missing.length > 8 && <span className="mut">{t(`และอีก ${missing.length - 8} ตัว`, `and ${missing.length - 8} more`)}</span>}
        </div>
      )}
      {missing.length > 0 && rest > 0 && <span>{t(`และมีค่าที่ควรดูอีก ${rest} จุด`, `and ${rest} more worth a look`)}</span>}
    </div>
  );
}
