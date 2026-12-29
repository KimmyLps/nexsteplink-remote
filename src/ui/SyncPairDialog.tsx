import { useState, type FormEvent } from "react";
import type { LocalFolder } from "../ipc/bindings/LocalFolder";
import type { SyncPair } from "../ipc/bindings/SyncPair";
import { asAppError, ipc } from "../ipc/client";
import { baseName } from "../lib/paths";
import { deletePair, savePair } from "../state/automation";
import { attempt, errorText } from "../state/errors";
import { ask, get, tr, useText } from "../state/store";
import { CloseButton, closeOverlays, Modal, ServerOptions } from "./parts";

function askDelete(pair: SyncPair): void {
  ask({
    title: tr(`ลบคู่ ${pair.name}`, `Delete the pair ${pair.name}`),
    detail: tr("ลบเฉพาะการจับคู่นี้ ไฟล์ทั้งสองฝั่งยังอยู่ครบ", "Only the pair goes. The files on both sides stay."),
    confirm: tr("ลบคู่นี้", "Delete pair"),
    dangerous: true,
    onConfirm: () => void attempt(() => deletePair(pair)),
  });
}

export function SyncPairDialog({ pair }: { pair: SyncPair | null }) {
  const t = useText();
  const [picked, setPicked] = useState<LocalFolder | null>(null);
  const [serverId, setServerId] = useState(() => pair?.serverId ?? get().selectedServer ?? get().servers[0]?.id ?? "");
  const [remotePath, setRemotePath] = useState(pair?.remotePath ?? "/var/www/");
  const [excludes, setExcludes] = useState((pair?.excludes ?? [".git", "node_modules", ".env"]).join(", "));
  const [name, setName] = useState(pair?.name ?? "");
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const localPath = picked?.path ?? pair?.localPath ?? "";
  const change = (action: () => void) => {
    action();
    setError(null);
  };
  const browse = async () => {
    try {
      const folder = await ipc.pickLocalFolder();
      if (folder) change(() => setPicked(folder));
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    }
  };
  const save = async () => {
    const there = remotePath.trim();
    if (/^~?\/*$/.test(there) && there) {
      return setError(t("ซิงก์ทั้งเครื่องไม่ได้ เลือกโฟลเดอร์ข้างใน", "The whole server cannot be synced. Choose a folder."));
    }
    if (!localPath || !/^~?\//.test(there)) {
      return setError(
        t("ใส่โฟลเดอร์ทั้งสองฝั่ง ฝั่งเซิร์ฟเวอร์ต้องขึ้นต้นด้วย / หรือ ~/", "Enter both folders. The server one starts with / or ~/."),
      );
    }
    setSaving(true);
    try {
      const input = {
        serverId,
        name: name.trim() || baseName(localPath) || localPath,
        remotePath: there,
        direction: pair?.direction ?? ("upload" as const),
        excludes: excludes.split(",").map((one) => one.trim()).filter(Boolean),
      };
      await savePair(pair?.id ?? null, input, picked?.id ?? null);
      closeOverlays();
    } catch (reason) {
      setError(errorText(asAppError(reason)));
      setSaving(false);
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void save();
  };
  const title = pair ? t("แก้ไขคู่โฟลเดอร์", "Edit folder pair") : t("คู่โฟลเดอร์ใหม่", "New folder pair");
  return (
    <Modal label={title}>
      <form className="col" style={{ overflow: "auto", padding: "22px 24px", gap: 15 }} onSubmit={submit}>
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        <div className="fld">
          <span id="sync-here">{t("โฟลเดอร์ในเครื่องนี้", "Folder on this computer")}</span>
          <div className="row">
            <input
              className="inp mono"
              readOnly
              aria-labelledby="sync-here"
              placeholder={t("ยังไม่ได้เลือก", "Not chosen yet")}
              title={localPath}
              value={localPath}
            />
            <button type="button" className="btn" data-autofocus onClick={() => void browse()}>
              {t("เลือก", "Browse")}
            </button>
          </div>
        </div>
        <div className="two">
          <label className="fld">
            <span>{t("เซิร์ฟเวอร์", "Server")}</span>
            <select className="inp" value={serverId} onChange={(event) => change(() => setServerId(event.target.value))}>
              <ServerOptions />
            </select>
          </label>
          <label className="fld">
            <span>{t("โฟลเดอร์บนเซิร์ฟเวอร์", "Folder on the server")}</span>
            <input
              className="inp mono"
              spellCheck={false}
              value={remotePath}
              onChange={(event) => change(() => setRemotePath(event.target.value))}
            />
          </label>
        </div>
        <label className="fld">
          <span>{t("ชื่อไฟล์หรือโฟลเดอร์ที่ไม่ซิงก์ คั่นด้วยจุลภาค", "Files or folders to leave out, separated by commas")}</span>
          <input
            className="inp mono"
            spellCheck={false}
            value={excludes}
            onChange={(event) => change(() => setExcludes(event.target.value))}
          />
        </label>
        <label className="fld">
          <span>{t("ชื่อ (ไม่บังคับ)", "Name (optional)")}</span>
          <input className="inp" value={name} onChange={(event) => change(() => setName(event.target.value))} />
        </label>
        {error && (
          <p className="err" role="alert">
            {error}
          </p>
        )}
        <div className="row">
          {pair && (
            <button type="button" className="btn bad" onClick={() => askDelete(pair)}>
              {t("ลบคู่นี้", "Delete pair")}
            </button>
          )}
          <span className="grow" />
          <button type="button" className="btn" onClick={closeOverlays}>
            {t("ยกเลิก", "Cancel")}
          </button>
          <button className="btn pri" disabled={saving}>
            {t("บันทึกและเทียบไฟล์", "Save and compare")}
          </button>
        </div>
      </form>
    </Modal>
  );
}
