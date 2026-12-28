import { useState, type FormEvent } from "react";
import { asAppError } from "../ipc/client";
import { NO_GROUP } from "../lib/groups";
import { errorText } from "../state/errors";
import { createGroup, deleteGroup, groupProblem, serverCount, updateGroup } from "../state/organise";
import { useText, type Dialog } from "../state/store";
import { CloseButton, closeOverlays, GroupOptions, Modal } from "./parts";

export function GroupDialog({ dialog }: { dialog: Extract<Dialog, { kind: "group" }> }) {
  const t = useText();
  const { group, serverIds = [] } = dialog;
  const [name, setName] = useState(group?.name ?? "");
  const [parentId, setParentId] = useState(dialog.parentId);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const title = group ? t("แก้ไขกลุ่ม", "Edit group") : t("สร้างกลุ่ม", "New group");
  const submit = (event: FormEvent) => {
    event.preventDefault();
    const problem = groupProblem(group?.id ?? null, name, parentId);
    if (problem) return setError(problem);
    setSaving(true);
    const saved = group ? updateGroup({ ...group, name, parentId }) : createGroup(name, parentId, serverIds);
    saved.then(closeOverlays, (reason: unknown) => {
      setError(errorText(asAppError(reason)));
      setSaving(false);
    });
  };
  return (
    <Modal label={title} width={460}>
      <form className="col" style={{ padding: "22px 24px", gap: 16 }} onSubmit={submit}>
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        <label className="fld">
          <span>{t("ชื่อกลุ่ม", "Group name")}</span>
          <input
            className="inp"
            data-autofocus
            maxLength={80}
            value={name}
            onChange={(event) => {
              setName(event.target.value);
              setError(null);
            }}
          />
        </label>
        <label className="fld">
          <span>{t("อยู่ภายใต้", "Inside")}</span>
          <select
            className="inp"
            value={parentId ?? NO_GROUP}
            onChange={(event) => {
              setParentId(event.target.value || null);
              setError(null);
            }}
          >
            <GroupOptions root={t("ชั้นนอกสุด", "Top level")} skip={group?.id} />
          </select>
        </label>
        {serverIds.length > 0 && (
          <p className="mut">
            {t(
              `จะย้าย ${serverCount(serverIds.length)}ที่เลือกเข้ากลุ่มนี้ด้วย`,
              `It starts with the ${serverCount(serverIds.length)} you selected.`,
            )}
          </p>
        )}
        {error && (
          <p className="err" role="alert">
            {error}
          </p>
        )}
        <div className="row">
          {group && (
            <button type="button" className="btn bad" onClick={() => deleteGroup(group, dialog)}>
              {t("ลบกลุ่ม", "Delete group")}
            </button>
          )}
          <span className="grow" />
          <button type="button" className="btn" onClick={closeOverlays}>
            {t("ยกเลิก", "Cancel")}
          </button>
          <button className="btn pri" disabled={saving}>
            {group ? t("บันทึก", "Save") : t("สร้างกลุ่ม", "Create group")}
          </button>
        </div>
      </form>
    </Modal>
  );
}
