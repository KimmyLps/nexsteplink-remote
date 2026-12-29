import { Check, Pencil, Plus, RotateCw } from "lucide-react";
import { useMemo, useState } from "react";
import type { FileState } from "../ipc/bindings/FileState";
import type { SyncPair } from "../ipc/bindings/SyncPair";
import type { SyncRun } from "../ipc/bindings/SyncRun";
import type { TransferDirection } from "../ipc/bindings/TransferDirection";
import { ipc } from "../ipc/client";
import { formatDate, formatSize } from "../lib/format";
import { choiceOf, syncFiles, type Difference, type SyncFile } from "../lib/sync";
import { compareFolders, openPair, pickFile, runSync, savePair, setDeletes, signInForPair } from "../state/automation";
import { attempt, errorText } from "../state/errors";
import { serverName } from "../state/sessions";
import { ask, environmentOf, set, tr, useStore, useText, type SyncWork } from "../state/store";
import { CheckMark, Empty, IconButton, Segments, Tape } from "./parts";
import { ServerEnd } from "./Route";

const SHOWN_AT_FIRST = 500;

export function SyncPage() {
  const t = useText();
  const pairs = useStore((state) => state.syncPairs);
  const hasServers = useStore((state) => state.servers.length > 0);
  const chosen = useStore((state) => state.syncPair);
  const pair = pairs.find((pair) => pair.id === chosen) ?? pairs[0];
  const add = () => set({ dialog: { kind: "syncPair", pair: null } });
  const title = t("ซิงก์โฟลเดอร์", "Folder sync");
  if (!pair) {
    return (
      <section className="page">
        <h1>{title}</h1>
        <Empty
          title={t("ยังไม่มีคู่โฟลเดอร์", "No folder pairs yet")}
          detail={
            hasServers
              ? t(
                  "จับคู่โฟลเดอร์ในเครื่องนี้กับโฟลเดอร์บนเซิร์ฟเวอร์ แล้วส่งเฉพาะไฟล์ที่เปลี่ยน คุณเห็นรายการก่อนเสมอ",
                  "Pair a folder here with one on a server and send only the files that changed. You always see the list first.",
                )
              : t("เพิ่มเซิร์ฟเวอร์ก่อน แล้วค่อยจับคู่โฟลเดอร์", "Add a server first, then pair a folder with it.")
          }
        >
          {hasServers && (
            <button className="btn pri" onClick={add}>
              <Plus size={15} />
              {t("คู่โฟลเดอร์ใหม่", "New folder pair")}
            </button>
          )}
        </Empty>
      </section>
    );
  }
  return (
    <>
      <section className="page" style={{ flex: "0 0 288px", padding: "24px 12px 24px 16px", gap: 12 }}>
        <div className="row" style={{ paddingLeft: 8 }}>
          <h1 className="grow">{title}</h1>
          <IconButton label={t("คู่โฟลเดอร์ใหม่", "New folder pair")} onClick={add}>
            <Plus size={18} />
          </IconButton>
        </div>
        <div className="col" style={{ gap: 2 }}>
          {pairs.map((one) => (
            <PairButton key={one.id} pair={one} on={one.id === pair.id} />
          ))}
        </div>
      </section>
      <PairView key={pair.id} pair={pair} />
    </>
  );
}

function PairButton({ pair, on }: { pair: SyncPair; on: boolean }) {
  const t = useText();
  const language = useStore((state) => state.settings.appearance.language);
  const environment = useStore((state) => environmentOf(state, pair.serverId));
  const isRunning = useStore((state) => state.syncRuns[pair.id]?.state === "running");
  let last = t("ยังไม่เคยซิงก์", "Never synced");
  if (pair.lastSyncedAt) last = formatDate(pair.lastSyncedAt, language);
  if (isRunning) last = t("กำลังส่ง", "Sending");
  return (
    <button className={`it ${on ? "on" : ""}`} style={{ padding: "9px 10px" }} aria-pressed={on} onClick={() => openPair(pair.id)}>
      <span className="grow col" style={{ minWidth: 0, gap: 2 }}>
        <b className="cut" style={{ fontWeight: 600 }}>{pair.name}</b>
        <span className="mut cut" style={{ fontSize: 12.5 }}>
          {serverName(pair.serverId)}, {last}
        </span>
      </span>
      <Tape environment={environment} short />
    </button>
  );
}

function PairView({ pair }: { pair: SyncPair }) {
  const t = useText();
  const work = useStore((state) => state.syncWork[pair.id]);
  const run = useStore((state) => state.syncRuns[pair.id]);
  const isRunning = run?.state === "running";
  const isBusy = isRunning || work?.status === "comparing";
  const uploads = pair.direction === "upload";
  const { id, localPath, lastSyncedAt, ...input } = pair;
  const turn = (direction: TransferDirection) => {
    if (direction !== pair.direction) void attempt(() => savePair(id, { ...input, direction }, null));
  };
  const here = (
    <span className="rtm loc">
      <b>{t("เครื่องนี้", "This computer")}</b>
      <span className="mono" title={localPath}>{localPath}</span>
    </span>
  );
  const there = (
    <ServerEnd serverId={pair.serverId}>
      <span className="mono" title={pair.remotePath}>{pair.remotePath}</span>
    </ServerEnd>
  );
  return (
    <section className="page" style={{ borderLeft: "1px solid var(--line)" }}>
      <div className="row" style={{ flexWrap: "wrap", gap: "10px 14px" }}>
        <h1 className="grow cut">{pair.name}</h1>
        <fieldset disabled={isBusy} style={{ display: "contents" }}>
          <Segments
            label={t("ทิศทาง", "Direction")}
            value={pair.direction}
            options={[
              ["upload", t("ส่งขึ้น", "Upload")],
              ["download", t("ดึงลง", "Download")],
            ]}
            onChange={turn}
          />
          <button className={`btn ${work || run ? "" : "pri"}`} onClick={() => void compareFolders(id)}>
            <RotateCw size={15} />
            {work || run ? t("ตรวจอีกครั้ง", "Compare again") : t("เทียบไฟล์", "Compare")}
          </button>
          <IconButton label={t("แก้ไขคู่นี้", "Edit this pair")} onClick={() => set({ dialog: { kind: "syncPair", pair } })}>
            <Pencil size={15} />
          </IconButton>
        </fieldset>
      </div>
      <div className="rt on big2">
        {uploads ? here : there}
        <i className="cbl" />
        {uploads ? there : here}
      </div>
      {pair.excludes.length > 0 && (
        <p className="mut" style={{ marginTop: -8 }}>
          {t("ไม่ซิงก์:", "Left out:")} <span className="mono">{pair.excludes.join(", ")}</span>
        </p>
      )}
      {work?.status === "comparing" && (
        <p className="row" role="status">
          <i className="led busy" />
          <span className="grow">{t("กำลังเทียบไฟล์ทั้งสองฝั่ง", "Comparing both sides")}</span>
          <button className="btn" onClick={() => void ipc.cancelSync(id)}>
            {t("หยุด", "Stop")}
          </button>
        </p>
      )}
      {work?.status === "signIn" && (
        <div className="col" style={{ alignItems: "flex-start", gap: 5 }}>
          <span className="y" role="status">
            {t(`ต้องเข้าสู่ระบบ ${serverName(pair.serverId)} ก่อน`, `Sign in to ${serverName(pair.serverId)} first`)}
          </span>
          <button className="btn" style={{ height: 28 }} onClick={() => signInForPair(pair)}>
            {t("เชื่อมต่อ", "Connect")}
          </button>
        </div>
      )}
      {work?.status === "failed" && work.error && (
        <p className={work.error.code === "CANCELLED" ? "mut" : "err"} role="alert">
          {errorText(work.error)}
        </p>
      )}
      {run && !isRunning && <RunResult run={run} pair={pair} work={work} />}
      {(work?.status === "ready" || isRunning) && <Differences pair={pair} work={work} run={isRunning ? run : undefined} />}
    </section>
  );
}

function filesOf(pair: SyncPair, work: SyncWork | undefined): SyncFile[] {
  return work?.comparison ? syncFiles(work.comparison.rows, pair.direction, work.picks, work.deletes) : [];
}

/** What came of the last run. */
function RunResult({ run, pair, work }: { run: SyncRun; pair: SyncPair; work: SyncWork | undefined }) {
  const t = useText();
  const { state, failures, error } = run;
  const done = run.doneFiles - failures.length;
  const left = filesOf(pair, work).filter((file) => !file.ticked).length;
  const isClean = state === "finished" && failures.length === 0;
  let title = t(`เสร็จแล้ว ${done} รายการ`, `Done, ${done} ${done === 1 ? "item" : "items"}`);
  if (failures.length > 0) {
    title = t(
      `ไม่สำเร็จ ${failures.length} จาก ${run.totalFiles} รายการ`,
      `${failures.length} of ${run.totalFiles} did not work`,
    );
  }
  if (state === "cancelled") title = t(`หยุดแล้ว เสร็จไป ${done} รายการ`, `Stopped after ${done} ${done === 1 ? "item" : "items"}`);
  if (state === "failed") title = t(`ซิงก์ไม่จบ เสร็จไป ${done} รายการ`, `Did not finish. ${done} done.`);
  let detail = "";
  if (error) detail = errorText(error);
  else if (state === "cancelled") detail = t("ไฟล์ที่ส่งไปแล้วใช้งานได้ปกติ", "Files already sent are complete.");
  else if (left > 0) detail = t(`ยังต่างกันอีก ${left} ไฟล์ที่ไม่ได้เลือก`, `${left} files you did not select still differ`);
  else if (isClean && work) detail = t("ไฟล์ทั้งสองฝั่งตรงกันแล้ว", "Both sides now match");
  return (
    <>
      <div className="box row" role="status" style={{ gap: 12, background: isClean ? "var(--accSoft)" : "var(--errSoft)", borderColor: "transparent" }}>
        {isClean && (
          <span className="ok">
            <Check size={20} />
          </span>
        )}
        <div className="grow">
          <h2>{title}</h2>
          {detail && <p className="mut">{detail}</p>}
        </div>
      </div>
      {failures.length > 0 && (
        <div className="col" style={{ gap: 5 }}>
          <h2>{t("รายการที่ไม่สำเร็จ", "What did not work")}</h2>
          {failures.slice(0, SHOWN_AT_FIRST).map((failure) => (
            <p key={failure.path} style={{ overflowWrap: "anywhere" }}>
              <span className="mono">{failure.path}</span> <span className="mut">{errorText(failure)}</span>
            </p>
          ))}
        </div>
      )}
    </>
  );
}

function fileCount(count: number): string {
  return tr(`${count} ไฟล์`, count === 1 ? "1 file" : `${count} files`);
}

function start(pair: SyncPair, files: SyncFile[], isProduction: boolean): void {
  const choice = choiceOf(files);
  const [send, remove] = [choice.copy.length, choice.delete.length];
  const go = () => void runSync(pair.id, choice);
  const uploads = pair.direction === "upload";
  if (!remove && !(isProduction && uploads)) return go();
  const name = serverName(pair.serverId);
  const place = uploads ? name : tr("เครื่องนี้", "this computer");
  const detail = [
    isProduction && uploads && tr("เซิร์ฟเวอร์นี้เป็น Production", "This is a Production server."),
    send && tr(`จะส่ง ${send} ไฟล์ และเขียนทับไฟล์เดิมที่ชื่อซ้ำกัน`, `${fileCount(send)} will be sent, replacing those with the same name.`),
    remove && tr(`จะลบ ${remove} ไฟล์บน ${place} อย่างถาวร`, `${fileCount(remove)} on ${place} will be deleted for good.`),
  ];
  const listed = choice.delete.slice(0, 100);
  const more = remove - listed.length;
  ask({
    title: uploads ? tr(`ซิงก์ขึ้น ${name}`, `Sync to ${name}`) : tr("ซิงก์ลงเครื่องนี้", "Sync to this computer"),
    detail: detail.filter(Boolean).join(" "),
    command: remove ? [...listed, ...(more ? [tr(`และอีก ${more} ไฟล์`, `and ${more} more`)] : [])].join("\n") : undefined,
    confirm: remove ? tr(`ส่งและลบ ${remove} ไฟล์`, `Send and delete ${remove}`) : tr(`ส่ง ${send} ไฟล์`, `Send ${fileCount(send)}`),
    dangerous: remove > 0,
    onConfirm: go,
  });
}

function Differences({ pair, work, run }: { pair: SyncPair; work: SyncWork | undefined; run: SyncRun | undefined }) {
  const t = useText();
  const isProduction = useStore((state) => environmentOf(state, pair.serverId) === "production");
  const [showsAll, setShowsAll] = useState(false);
  const files = useMemo(() => filesOf(pair, work), [pair, work]);
  const extra = files.filter((file) => file.difference === "extra").length;
  const listed = files.filter((file) => file.difference !== "extra" || work?.deletes);
  const { copy, delete: remove } = choiceOf(files);
  const bytes = files.reduce((sum, file) => sum + (file.ticked && file.difference !== "extra" ? (file.source?.size ?? 0) : 0), 0);
  const { identical = 0, skipped = [] } = work?.comparison ?? {};
  const same = identical.toLocaleString("en");
  const summary = [
    copy.length > 0 && t(`ส่ง ${copy.length} ไฟล์ รวม ${formatSize(bytes)}`, `Send ${fileCount(copy.length)}, ${formatSize(bytes)}`),
    remove.length > 0 && t(`ลบ ${remove.length} ไฟล์`, `delete ${remove.length}`),
  ].filter(Boolean);
  const kinds: Record<Difference, [string, string]> = {
    new: [t("ใหม่", "New"), "g"],
    changed: [t("เปลี่ยน", "Changed"), "b"],
    older: [t("ปลายทางใหม่กว่า", "Newer there"), "y"],
    extra: [t("ลบออก", "Delete"), "r"],
  };
  const percent = run ? (run.totalBytes ? run.doneBytes / run.totalBytes : run.doneFiles / Math.max(run.totalFiles, 1)) * 100 : 0;
  return (
    <>
      {!run && !files.length && <p>{t("ทั้งสองฝั่งตรงกัน ไม่มีอะไรต้องส่ง", "Both sides match. Nothing to send.")}</p>}
      {listed.length > 0 && (
        <div className="scrollx">
          <table className="tb">
            <thead>
              <tr>
                <th scope="col" style={{ width: "40%" }}>{t("ไฟล์ที่ต่างกัน", "Files that differ")}</th>
                <th scope="col" style={{ width: "18%" }}>{t("สถานะ", "Status")}</th>
                <th scope="col" style={{ width: "21%" }}>{t("ต้นทาง", "Source")}</th>
                <th scope="col" style={{ width: "21%" }}>{t("ปลายทาง", "Destination")}</th>
              </tr>
            </thead>
            <tbody>
              {(showsAll ? listed : listed.slice(0, SHOWN_AT_FIRST)).map((file) => (
                <tr key={file.path}>
                  <th scope="row">
                    <div className="row" style={{ gap: 11 }}>
                      <button
                        className="cbb"
                        role="checkbox"
                        aria-checked={file.ticked}
                        aria-label={t(`เลือก ${file.path}`, `Select ${file.path}`)}
                        disabled={!!run}
                        onClick={() => pickFile(pair.id, file.path, !file.ticked)}
                      >
                        <CheckMark state={file.ticked ? "all" : "none"} />
                      </button>
                      <span className="mono cut" title={file.path}>{file.path}</span>
                    </div>
                  </th>
                  <td className={kinds[file.difference][1]}>{kinds[file.difference][0]}</td>
                  <Side file={file.source} />
                  <Side file={file.destination} />
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {!showsAll && listed.length > SHOWN_AT_FIRST && (
        <button className="btn" style={{ alignSelf: "flex-start" }} onClick={() => setShowsAll(true)}>
          {t(
            `แสดงอีก ${listed.length - SHOWN_AT_FIRST} ไฟล์ ซึ่งรวมอยู่ในจำนวนด้านล่างแล้ว`,
            `Show ${listed.length - SHOWN_AT_FIRST} more, already counted below`,
          )}
        </button>
      )}
      {work?.comparison && (
        <div className="mut" style={{ marginTop: -8 }}>
          {identical > 0 && t(`อีก ${same} ไฟล์เหมือนกันอยู่แล้ว ไม่ต้องส่ง`, `${same} other files already match`)}
          {skipped.length > 0 && (
            <details>
              <summary>{t(`ข้าม ${skipped.length} รายการ เช่น ลิงก์`, `${skipped.length} skipped, such as links`)}</summary>
              <div className="fp mono" style={{ marginTop: 6, maxHeight: 200, overflow: "auto", whiteSpace: "pre-wrap" }}>
                {skipped.slice(0, SHOWN_AT_FIRST).join("\n")}
              </div>
            </details>
          )}
        </div>
      )}
      {(run || files.length > 0) && (
        <div className="bulk" style={{ padding: "14px 16px 14px 18px" }}>
          <div className="grow col" style={{ gap: 5, minWidth: 260 }}>
            {run ? (
              <>
                <span className="cut" role="status">
                  {t(
                    `กำลังส่ง ${Math.min(run.doneFiles + 1, run.totalFiles)} จาก ${run.totalFiles}`,
                    `Sending ${Math.min(run.doneFiles + 1, run.totalFiles)} of ${run.totalFiles}`,
                  )}{" "}
                  <span className="mono mut">{run.current}</span>
                </span>
                <div className="bar" role="progressbar" aria-valuenow={Math.round(percent)} aria-label={pair.name}>
                  <i style={{ width: `${percent}%` }} />
                </div>
              </>
            ) : (
              <>
                <b style={{ fontWeight: 600 }}>{summary.join(t(" และ", ", ")) || t("ยังไม่ได้เลือกไฟล์", "Nothing selected")}</b>
                {extra > 0 && (
                  <label className="row">
                    <input type="checkbox" checked={work?.deletes ?? false} onChange={(event) => setDeletes(pair.id, event.target.checked)} />
                    <span>
                      {t(
                        `ลบไฟล์ที่มีเฉพาะที่ปลายทางด้วย (${extra} ไฟล์)`,
                        `Also delete files that are only at the destination (${extra})`,
                      )}
                    </span>
                  </label>
                )}
              </>
            )}
          </div>
          {run ? (
            <button className="btn" onClick={() => void ipc.cancelSync(pair.id)}>
              {t("หยุด", "Stop")}
            </button>
          ) : (
            <button
              className="btn pri"
              disabled={!copy.length && !remove.length}
              onClick={() => start(pair, files, isProduction)}
            >
              {remove.length ? t("ซิงก์", "Sync") : t(`ส่ง ${copy.length} ไฟล์`, `Send ${fileCount(copy.length)}`)}
            </button>
          )}
        </div>
      )}
    </>
  );
}

function Side({ file }: { file: FileState | null }) {
  const language = useStore((state) => state.settings.appearance.language);
  return (
    <td>
      {file && (
        <>
          {formatSize(file.size)} <span className="mut">{formatDate(file.modifiedAt, language)}</span>
        </>
      )}
    </td>
  );
}
