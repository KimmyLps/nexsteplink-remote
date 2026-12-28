import { File, FolderClosed, Pencil, Trash2 } from "lucide-react";
import { useCallback, useEffect, useState } from "react";
import type { AppError } from "../ipc/bindings/AppError";
import type { RemoteEntry } from "../ipc/bindings/RemoteEntry";
import { asAppError, ipc } from "../ipc/client";
import { formatDate, formatSize } from "../lib/format";
import { joinPath, parentPath } from "../lib/paths";
import { errorText } from "../state/errors";
import { ask, set, tr, useStore, useText } from "../state/store";
import { IconButton } from "./parts";

export interface FileRow {
  name: string;
  isDirectory: boolean;
  size: number | null;
  modifiedAt: number | null;
  /** Its name isn't valid text, so nothing can be done with it. */
  unusable?: boolean;
}

export function sortRows<T extends FileRow>(rows: T[]): T[] {
  return rows.sort(
    (a, b) => Number(b.isDirectory) - Number(a.isDirectory) || a.name.localeCompare(b.name, undefined, { numeric: true }),
  );
}

interface Listing {
  key: string;
  rows: FileRow[];
  error: AppError | null;
}

function toRow(entry: RemoteEntry): FileRow {
  return {
    name: entry.name,
    isDirectory: entry.kind === "directory" || entry.opensAsDirectory,
    size: entry.kind === "directory" ? null : entry.size,
    modifiedAt: entry.modifiedAt,
    unusable: entry.unsupportedName,
  };
}

/** Lists a remote folder, and again whenever an upload into it finishes. */
export function useRemoteFolder(sessionId: string | null, path: string | null) {
  const [listing, setListing] = useState<Listing | null>(null);
  const [version, setVersion] = useState(0);
  const finished = useStore(
    (state) =>
      Object.values(state.transfers).filter(
        (job) => job.direction === "upload" && job.status === "completed" && parentPath(job.remotePath) === path,
      ).length,
  );
  const key = `${sessionId}:${path}`;
  useEffect(() => {
    if (!sessionId || !path) return;
    let current = true;
    ipc.listFiles(sessionId, path).then(
      (entries) => current && setListing({ key, rows: sortRows(entries.map(toRow)), error: null }),
      (error: unknown) => current && setListing({ key, rows: [], error: asAppError(error) }),
    );
    return () => {
      current = false;
    };
  }, [sessionId, path, key, version, finished]);
  const refresh = useCallback(() => setVersion((value) => value + 1), []);
  const fresh = listing?.key === key ? listing : null;
  return { rows: fresh?.rows ?? [], error: fresh?.error ?? null, loading: !fresh, refresh };
}

export function askNewFolder(sessionId: string, path: string, done: () => void): void {
  set({
    dialog: {
      kind: "name",
      title: tr("สร้างโฟลเดอร์ใหม่", "New folder"),
      label: tr("ชื่อโฟลเดอร์", "Folder name"),
      value: "",
      confirm: tr("สร้าง", "Create"),
      onSubmit: async (name) => {
        await ipc.createFolder(sessionId, path, name);
        done();
      },
    },
  });
}

function askRename(sessionId: string, path: string, name: string, done: () => void): void {
  set({
    dialog: {
      kind: "name",
      title: tr("เปลี่ยนชื่อ", "Rename"),
      label: tr("ชื่อใหม่", "New name"),
      value: name,
      confirm: tr("เปลี่ยนชื่อ", "Rename"),
      onSubmit: async (next) => {
        await ipc.renameFile(sessionId, joinPath(path, name), next);
        done();
      },
    },
  });
}

/** Rows of a folder. Folders open on click; files are selected. */
export function FileRows(props: {
  rows: FileRow[];
  path: string;
  selected: string[];
  detailed?: boolean;
  canGoUp: boolean;
  onUp: () => void;
  onOpen: (name: string) => void;
  onSelect: (name: string) => void;
  /** Set for remote folders, which can be changed. */
  sessionId?: string;
  onChanged?: () => void;
}) {
  const t = useText();
  const language = useStore((state) => state.settings.appearance.language);
  const { sessionId, path, onChanged = () => {} } = props;
  const askDelete = (row: FileRow) =>
    ask({
      title: t(`ลบ ${row.name}`, `Delete ${row.name}`),
      detail: t("ลบออกจากเซิร์ฟเวอร์ทันที และกู้คืนไม่ได้", "It is deleted from the server now and can't be recovered."),
      confirm: t("ลบ", "Delete"),
      dangerous: true,
      onConfirm: () =>
        void ipc.deleteFile(sessionId!, joinPath(path, row.name), row.isDirectory).then(onChanged, (error: unknown) =>
          set({ toast: errorText(asAppError(error)) }),
        ),
    });
  return (
    <>
      {props.canGoUp && (
        <button className="it" onClick={props.onUp} aria-label={t("โฟลเดอร์ก่อนหน้า", "Parent folder")}>
          <FolderClosed size={16} className="mut" />
          <span className="grow">..</span>
        </button>
      )}
      {props.rows.map((row) => {
        const chosen = props.selected.includes(row.name);
        return (
          <div key={row.name} className="frow">
            <button
              className={`it ${chosen ? "on" : ""}`}
              aria-pressed={row.isDirectory ? undefined : chosen}
              disabled={row.unusable}
              title={row.unusable ? t("ชื่อไฟล์นี้ใช้งานไม่ได้", "This file name can't be used") : row.name}
              onClick={() => (row.isDirectory ? props.onOpen(row.name) : props.onSelect(row.name))}
            >
              {row.isDirectory ? <FolderClosed size={16} className="b" /> : <File size={16} className="mut" />}
              <span className="grow cut">{row.name}</span>
              <span className="mut" style={{ fontSize: 12.5, whiteSpace: "nowrap" }}>{formatSize(row.size)}</span>
              {props.detailed && (
                <span className="mut" style={{ fontSize: 12.5, width: 92, textAlign: "right", whiteSpace: "nowrap" }}>
                  {formatDate(row.modifiedAt, language)}
                </span>
              )}
            </button>
            {sessionId && !row.unusable && (
              <div className="acts">
                <IconButton
                  label={t(`เปลี่ยนชื่อ ${row.name}`, `Rename ${row.name}`)}
                  onClick={() => askRename(sessionId, path, row.name, onChanged)}
                >
                  <Pencil size={14} />
                </IconButton>
                <IconButton label={t(`ลบ ${row.name}`, `Delete ${row.name}`)} onClick={() => askDelete(row)}>
                  <Trash2 size={14} />
                </IconButton>
              </div>
            )}
          </div>
        );
      })}
    </>
  );
}
