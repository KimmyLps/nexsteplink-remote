import { Download, FilePen, FolderPlus, FolderSync, RotateCw, Upload } from "lucide-react";
import { useEffect, useState } from "react";
import type { AppError } from "../ipc/bindings/AppError";
import type { LocalFolder } from "../ipc/bindings/LocalFolder";
import type { TransferJob } from "../ipc/bindings/TransferJob";
import { asAppError, ipc } from "../ipc/client";
import { ENVIRONMENTS, formatSize } from "../lib/format";
import { baseName, joinPath, parentPath } from "../lib/paths";
import { openEdit } from "../state/edits";
import { attempt, errorText } from "../state/errors";
import { serverName } from "../state/sessions";
import { environmentOf, isOpenTransfer, patchPane, set, tr, useStore, useText, type Pane } from "../state/store";
import { IconButton } from "./parts";
import { askNewFolder, FileRows, sortRows, useRemoteFolder, type FileRow } from "./remote-files";

interface LocalView {
  folder: LocalFolder;
  path: string[];
}

function toggle(names: string[], name: string): string[] {
  return names.includes(name) ? names.filter((other) => other !== name) : [...names, name];
}

export function FilesView({ pane }: { pane: Pane }) {
  const t = useText();
  const environment = useStore((state) => environmentOf(state, pane.serverId));
  const { tape, name: environmentName } = ENVIRONMENTS[environment];
  const sessionId = pane.sessionId!;
  const path = pane.folder ?? "/";
  const remote = useRemoteFolder(sessionId, path);
  // Belongs to one folder, so nothing stays selected after moving to another.
  const [selection, setSelection] = useState<{ path: string; names: string[] }>({ path, names: [] });
  const remoteNames = selection.path === path ? selection.names : [];
  const [local, setLocal] = useState<LocalView | null>(null);
  const [localNames, setLocalNames] = useState<string[]>([]);
  const localList = useLocalFolder(local);
  const place = local && { folderId: local.folder.id, path: local.path };
  const server = serverName(pane.serverId);

  const goRemote = (folder: string) => patchPane(pane.id, { folder });
  const goLocal = (next: LocalView) => {
    setLocal(next);
    setLocalNames([]);
  };
  const chooseFolder = () =>
    void attempt(async () => {
      const folder = await ipc.pickLocalFolder();
      if (folder) goLocal({ folder, path: [] });
    });
  const upload = () =>
    void attempt(async () => {
      if (place) await ipc.upload(sessionId, path, place, localNames);
      else await ipc.upload(sessionId, path);
      setLocalNames([]);
    });
  const download = () =>
    void attempt(async () => {
      const started = await ipc.download(sessionId, remoteNames.map((name) => joinPath(path, name)), place);
      if (started) setSelection({ path, names: [] });
    });
  const count = (names: string[]) =>
    names.length
      ? t(`เลือก ${names.length} ไฟล์`, `${names.length} selected`)
      : t("เลือกไฟล์ที่จะโอน", "Select files to transfer");

  return (
    <section className="work" style={{ overflow: "auto" }}>
      <div className="two grow" style={{ padding: "14px 16px 8px", minHeight: 300, gap: 14 }}>
        <div className="pane loc">
          <div className="ph">
            <div className="nm">{t("เครื่องนี้", "This computer")}</div>
            <span className="mono grow cut" style={{ fontSize: 12 }} title={local?.folder.path}>
              {local && [local.folder.path, ...local.path].join("/")}
            </span>
            {local && (
              <button className="btn ghost" style={{ height: 24, padding: "0 8px" }} onClick={chooseFolder}>
                {t("เปลี่ยน", "Change")}
              </button>
            )}
          </div>
          {local ? (
            <>
              <div className="list" style={{ paddingTop: 6 }}>
                {localList.error && <p className="err" style={{ padding: 8 }}>{errorText(localList.error)}</p>}
                <FileRows
                  detailed
                  rows={localList.rows}
                  path=""
                  selected={localNames}
                  canGoUp={local.path.length > 0}
                  onUp={() => goLocal({ ...local, path: local.path.slice(0, -1) })}
                  onOpen={(name) => goLocal({ ...local, path: [...local.path, name] })}
                  onSelect={(name) => setLocalNames((names) => toggle(names, name))}
                />
              </div>
              <div className="foot row" style={{ flexDirection: "row", background: "var(--panel)" }}>
                <span className="mut grow">{count(localNames)}</span>
                <button className="btn pri" disabled={!localNames.length} onClick={upload}>
                  {t(`อัปโหลดไป ${server}`, `Upload to ${server}`)}
                </button>
              </div>
            </>
          ) : (
            <div className="conn">
              <div className="connin" style={{ gap: 14 }}>
                <h2>{t("เลือกโฟลเดอร์ที่จะใช้โอนไฟล์", "Choose a folder to transfer with")}</h2>
                <p className="mut">
                  {t(
                    "Nex Remote เห็นเฉพาะโฟลเดอร์ที่คุณเลือก หรือจะเลือกไฟล์มาอัปโหลดเลยก็ได้",
                    "Nex Remote only sees the folder you choose. You can also pick files to upload right away.",
                  )}
                </p>
                <div className="row" style={{ flexWrap: "wrap" }}>
                  <button className="btn pri" onClick={chooseFolder}>
                    {t("เลือกโฟลเดอร์", "Choose folder")}
                  </button>
                  <button className="btn" onClick={upload}>
                    <Upload size={15} />
                    {t("เลือกไฟล์มาอัปโหลด", "Pick files to upload")}
                  </button>
                </div>
              </div>
            </div>
          )}
        </div>
        <div className={`pane foc ${tape}`}>
          <div className="ph">
            <div className="nm">
              {server}
              <span style={{ fontWeight: 500 }}>{environmentName}</span>
            </div>
            <span className="mono grow cut" style={{ fontSize: 12 }} title={path}>{path}</span>
            <IconButton
              label={t("สร้างโฟลเดอร์ใหม่", "New folder")}
              onClick={() => askNewFolder(sessionId, path, remote.refresh)}
            >
              <FolderPlus size={16} />
            </IconButton>
            <IconButton label={t("โหลดใหม่", "Refresh")} onClick={remote.refresh}>
              <RotateCw size={15} />
            </IconButton>
          </div>
          <div className="list" style={{ paddingTop: 6 }}>
            {remote.error && <p className="err" style={{ padding: 8 }}>{errorText(remote.error)}</p>}
            <FileRows
              detailed
              rows={remote.rows}
              path={path}
              sessionId={sessionId}
              onChanged={remote.refresh}
              selected={remoteNames}
              canGoUp={path !== "/"}
              onUp={() => goRemote(parentPath(path))}
              onOpen={(name) => goRemote(joinPath(path, name))}
              onSelect={(name) => setSelection({ path, names: toggle(remoteNames, name) })}
            />
          </div>
          <div className="foot row" style={{ flexDirection: "row", background: "var(--panel)" }}>
            <span className="mut grow">{count(remoteNames)}</span>
            {remoteNames.length === 1 && pane.serverId && (
              <button
                className="btn"
                onClick={() => {
                  const size = remote.rows.find(({ name }) => name === remoteNames[0])?.size ?? null;
                  openEdit(pane.serverId!, sessionId, joinPath(path, remoteNames[0]!), size);
                }}
              >
                <FilePen size={15} />
                {t("แก้ไข", "Edit")}
              </button>
            )}
            <button className="btn pri" disabled={!remoteNames.length} onClick={download}>
              {t("ดาวน์โหลดมาเครื่องนี้", "Download here")}
            </button>
          </div>
        </div>
      </div>
      <Transfers />
    </section>
  );
}

function useLocalFolder(view: LocalView | null): { rows: FileRow[]; error: AppError | null } {
  const [listing, setListing] = useState<{ view: LocalView; rows: FileRow[]; error: AppError | null } | null>(null);
  const downloads = useStore(
    (state) =>
      Object.values(state.transfers).filter((job) => job.direction === "download" && job.status === "completed").length,
  );
  useEffect(() => {
    if (!view) return;
    let current = true;
    ipc.listLocalFolder({ folderId: view.folder.id, path: view.path }).then(
      (entries) => current && setListing({ view, rows: sortRows(entries), error: null }),
      (error: unknown) => current && setListing({ view, rows: [], error: asAppError(error) }),
    );
    return () => {
      current = false;
    };
  }, [view, downloads]);
  return listing && listing.view === view ? listing : { rows: [], error: null };
}

function transferText(job: TransferJob): string {
  const done = formatSize(job.transferredBytes);
  const progress = `${done} / ${formatSize(job.fileSize)}`;
  if (job.needsDecision) return tr("ปลายทางมีไฟล์ชื่อนี้แล้ว", "A file with this name already exists");
  switch (job.status) {
    case "queued":
      return tr("รอคิว", "Waiting");
    case "running":
      return progress;
    case "paused":
      return tr(`พักไว้ที่ ${progress}`, `Paused at ${progress}`);
    case "completed":
      return tr(`เสร็จแล้ว ${done}`, `Done, ${done}`);
    case "cancelled":
      return tr("ยกเลิกแล้ว", "Cancelled");
    case "failed":
      return errorText({
        code: (job.errorCode ?? "TRANSFER_INTERRUPTED") as AppError["code"],
        message: job.errorMessage ?? "The transfer failed. Try it again.",
      });
  }
}

function Transfers() {
  const t = useText();
  const transfers = useStore((state) => state.transfers);
  const jobs = Object.values(transfers).sort(
    (a, b) => Number(isOpenTransfer(b)) - Number(isOpenTransfer(a)) || b.createdAt - a.createdAt,
  );
  const clear = () =>
    void attempt(async () => {
      await ipc.clearTransfers();
      set(({ transfers }) => ({
        transfers: Object.fromEntries(Object.entries(transfers).filter(([, job]) => isOpenTransfer(job))),
      }));
    });
  return (
    <div className="col" style={{ padding: "8px 16px 18px", flex: "none" }}>
      <div className="row" style={{ height: 38 }}>
        <h2 className="grow">{t("คิวโอนไฟล์", "Transfers")}</h2>
        <span className="mut">{t("พร้อมกันได้สูงสุด 4 ไฟล์", "Up to 4 at once")}</span>
        {jobs.some((job) => !isOpenTransfer(job)) && (
          <button className="btn ghost" onClick={clear}>
            {t("ล้างรายการที่จบแล้ว", "Clear finished")}
          </button>
        )}
        <button className="btn" onClick={() => set({ screen: "sync" })}>
          <FolderSync size={15} />
          {t("ซิงก์โฟลเดอร์", "Folder sync")}
        </button>
      </div>
      {jobs.length === 0 ? (
        <p className="mut" style={{ padding: "4px 0 8px" }}>
          {t("ไฟล์ที่กำลังโอนจะแสดงที่นี่", "Files you transfer appear here")}
        </p>
      ) : (
        <div style={{ maxHeight: 230, overflow: "auto" }}>
          <table className="tb">
            <tbody>
              {jobs.slice(0, 200).map((job) => (
                <TransferRow key={job.id} job={job} />
              ))}
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}

function TransferRow({ job }: { job: TransferJob }) {
  const t = useText();
  const name = baseName(job.direction === "upload" ? job.remotePath : job.localPath);
  const Icon = job.direction === "upload" ? Upload : Download;
  const moving = (job.status === "running" || job.status === "paused") && !job.needsDecision;
  const percent = job.fileSize ? (job.transferredBytes / job.fileSize) * 100 : 0;
  const tone = job.needsDecision || job.status === "failed" ? "err" : job.status === "completed" ? "ok" : "mut";
  const actions: [string, () => Promise<void>][] = [];
  if (job.needsDecision) {
    actions.push(
      [t("เขียนทับ", "Overwrite"), () => ipc.resolveTransfer(job.id, "overwrite")],
      [t("เก็บทั้งสอง", "Keep both"), () => ipc.resolveTransfer(job.id, "keepBoth")],
      [t("ข้าม", "Skip"), () => ipc.resolveTransfer(job.id, "skip")],
    );
  } else {
    if (job.status === "running") actions.push([t("พัก", "Pause"), () => ipc.pauseTransfer(job.id, true)]);
    if (job.status === "paused") actions.push([t("โอนต่อ", "Resume"), () => ipc.pauseTransfer(job.id, false)]);
    if (isOpenTransfer(job)) actions.push([t("ยกเลิก", "Cancel"), () => ipc.cancelTransfer(job.id)]);
  }
  return (
    <tr>
      <th scope="row" style={{ width: "32%" }}>
        <div className="row">
          <Icon size={15} />
          <span className="cut" title={name}>{name}</span>
        </div>
      </th>
      <td>
        <div className="col" style={{ gap: 4 }}>
          <span className={`${tone} cut`}>{transferText(job)}</span>
          {moving && (
            <div className="bar" role="progressbar" aria-valuenow={Math.round(percent)} aria-label={name}>
              <i style={{ width: `${percent}%` }} />
            </div>
          )}
        </div>
      </td>
      <td style={{ width: "32%" }}>
        <div className="row" style={{ justifyContent: "flex-end", gap: 6 }}>
          {actions.map(([label, action]) => (
            <button
              key={label}
              className="btn"
              style={{ height: 28, padding: "0 10px" }}
              onClick={() => void attempt(action)}
            >
              {label}
            </button>
          ))}
        </div>
      </td>
    </tr>
  );
}
