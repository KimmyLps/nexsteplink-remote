import { Download, FilePen, RotateCw, Upload, X } from "lucide-react";
import { useEffect, useState } from "react";
import { asAppError, ipc } from "../ipc/client";
import { joinPath, parentPath } from "../lib/paths";
import { openEdit } from "../state/edits";
import { attempt, errorText } from "../state/errors";
import { openPanelSession, openServer, serverName } from "../state/sessions";
import { focusedPane, set, useStore, useText } from "../state/store";
import { IconButton } from "./parts";
import { FileRows, useRemoteFolder } from "./remote-files";

/** Files beside the terminal, on the same connection. */
export function FilesPanel() {
  const t = useText();
  const pane = useStore(focusedPane);
  const follow = useStore((state) => state.followFolder);
  const serverId = pane?.status === "ready" ? pane.serverId : null;
  const session = useStore((state) => (serverId ? state.panelSessions[serverId] : undefined));
  const [failure, setFailure] = useState<{ serverId: string; text: string } | null>(null);
  const [chosen, setChosen] = useState<{ serverId: string; path: string } | null>(null);
  const [selection, setSelection] = useState<{ path: string; name: string } | null>(null);

  useEffect(() => {
    if (!serverId || session) return;
    openPanelSession(serverId).catch((error: unknown) =>
      setFailure({ serverId, text: errorText(asAppError(error)) }),
    );
  }, [serverId, session]);

  const reported = pane?.folder ?? null;
  const own = chosen && chosen.serverId === serverId ? chosen.path : null;
  const path = session ? ((follow ? reported : null) ?? own ?? session.home) : null;
  const { rows, error, loading, refresh } = useRemoteFolder(session?.sessionId ?? null, path);
  const selected = selection && selection.path === path ? selection.name : null;
  const go = (next: string) => {
    if (!serverId) return;
    setChosen({ serverId, path: next });
    // Browsing elsewhere means the terminal's folder no longer decides.
    if (reported) set({ followFolder: false });
  };
  const failed = failure && failure.serverId === serverId && !session ? failure.text : error && errorText(error);

  return (
    <aside className="dock" aria-label={t("ไฟล์", "Files")}>
      <div className="dh">
        <h2 className="grow cut">
          {t("ไฟล์บน", "Files on")} {serverName(pane?.serverId ?? null)}
        </h2>
        {session && path && (
          <>
            <IconButton label={t("โหลดใหม่", "Refresh")} onClick={refresh}>
              <RotateCw size={16} />
            </IconButton>
            <IconButton
              label={t("อัปโหลด", "Upload")}
              onClick={() => void attempt(() => ipc.upload(session.sessionId, path))}
            >
              <Upload size={17} />
            </IconButton>
          </>
        )}
        <IconButton label={t("ปิดแผงนี้", "Close panel")} onClick={() => set({ dock: null })}>
          <X size={15} />
        </IconButton>
      </div>
      <div className="row" style={{ padding: "0 14px 8px" }}>
        <span className="mono grow cut" style={{ fontSize: 12.5 }} title={path ?? undefined}>
          {path}
        </span>
      </div>
      <div className="list">
        {!serverId && (
          <p className="mut" style={{ padding: 8 }}>
            {pane?.pod
              ? t("ดูไฟล์ใน pod จากแผงนี้ไม่ได้ ใช้คำสั่งในเทอร์มินัลแทน", "This panel can't show files in a pod. Use commands in the terminal instead")
              : pane?.serverId === null
              ? t("แผงนี้แสดงไฟล์ของเซิร์ฟเวอร์ที่เชื่อมต่ออยู่", "This panel shows files on a connected server")
              : t("เชื่อมต่อเซิร์ฟเวอร์ก่อน แล้วไฟล์จะแสดงที่นี่", "Connect to the server to see its files here")}
          </p>
        )}
        {failed && <p className="err" style={{ padding: 8 }}>{failed}</p>}
        {session && path && (
          <FileRows
            rows={rows}
            path={path}
            sessionId={session.sessionId}
            onChanged={refresh}
            selected={selected ? [selected] : []}
            canGoUp={path !== "/"}
            onUp={() => go(parentPath(path))}
            onOpen={(name) => go(joinPath(path, name))}
            onSelect={(name) => setSelection(name === selected ? null : { path, name })}
          />
        )}
        {session && !loading && !error && !rows.length && (
          <p className="mut" style={{ padding: 8 }}>{t("โฟลเดอร์นี้ว่าง", "This folder is empty")}</p>
        )}
      </div>
      {session && path && (
        <div className="foot">
          {selected && (
            <div className="row">
              <span className="grow cut">{selected}</span>
              <button
                className="btn"
                onClick={() => {
                  const size = rows.find(({ name }) => name === selected)?.size ?? null;
                  openEdit(serverId!, session.sessionId, joinPath(path, selected), size);
                }}
              >
                <FilePen size={15} />
                {t("แก้ไข", "Edit")}
              </button>
              <button
                className="btn"
                onClick={() => void attempt(() => ipc.download(session.sessionId, [joinPath(path, selected)]))}
              >
                <Download size={15} />
                {t("ดาวน์โหลด", "Download")}
              </button>
            </div>
          )}
          <label className="row">
            <input
              type="checkbox"
              checked={follow && reported !== null}
              disabled={reported === null}
              onChange={(event) => set({ followFolder: event.target.checked })}
            />
            <span>{t("ตามโฟลเดอร์ของเทอร์มินัล", "Follow the terminal folder")}</span>
          </label>
          {reported === null && (
            <p className="mut" style={{ fontSize: 12.5 }}>
              {t(
                "shell บนเซิร์ฟเวอร์นี้ไม่ได้แจ้งว่าอยู่โฟลเดอร์ไหน จึงตามให้ไม่ได้",
                "The shell on this server doesn't report its folder, so it can't be followed.",
              )}
            </p>
          )}
          <button className="btn" onClick={() => serverId && openServer(serverId, "files", path)}>
            {t("เปิดแบบสองฝั่ง", "Open two-pane view")}
          </button>
        </div>
      )}
    </aside>
  );
}
