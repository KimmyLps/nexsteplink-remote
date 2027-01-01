// What is around a terminal in a pod: why it didn't open, why it ended, and which container to take.
import { X } from "lucide-react";
import type { PodTarget } from "../ipc/bindings/PodTarget";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { errorText } from "../state/errors";
import { containerPicked, findReplacement, pickContainer, reopen } from "../state/pods";
import { showWorkload } from "../state/rancher";
import { cancelConnect, connect } from "../state/sessions";
import { patchPane, say, tr, useText, type Dialog, type Pane } from "../state/store";
import { CloseButton, IconButton, Modal } from "./parts";

export function podPlaceText({ workload, container }: PodTarget): string {
  return `${workload.namespace}, container ${container}`;
}

export function PodFilesNote({ paneId }: { paneId: string }) {
  const t = useText();
  return (
    <div className="bstrip" role="status">
      <i className="led" />
      <span className="grow">
        {t("ไฟล์ที่แก้ในนี้จะหายเมื่อ pod ถูกเปลี่ยนหรือรีสตาร์ต", "Files changed in here are lost when the pod is replaced or restarted")}
      </span>
      <IconButton label={t("ปิด", "Close")} onClick={() => patchPane(paneId, { knowsPodFiles: true })}>
        <X size={14} />
      </IconButton>
    </div>
  );
}

interface Words {
  title: string;
  detail: string;
}

function trouble(pane: Pane, { workload, container }: PodTarget): Words {
  if (pane.replacedBy !== null) {
    return {
      title: tr("pod นี้ถูกแทนที่แล้ว", "This pod was replaced"),
      detail: tr("มี pod ใหม่ทำงานแทนแล้ว หรือกำลังจะมา", "A new pod runs in its place, or is about to."),
    };
  }
  switch (pane.error?.code) {
    case "RANCHER_FORBIDDEN":
      return {
        title: tr("บัญชีของคุณเปิด shell ใน namespace นี้ไม่ได้", "Your account cannot open a shell in this namespace"),
        detail: tr(
          `ขอให้ผู้ดูแล Rancher ให้สิทธิ์ create บน pods/exec ใน ${workload.namespace} ส่วน log ยังดูได้ตามปกติ`,
          `Ask the Rancher admin for create on pods/exec in ${workload.namespace}. You can still read its logs.`,
        ),
      };
    case "POD_SHELL_MISSING":
      return {
        title: tr(`container ${container} ไม่มี shell`, `Container ${container} has no shell`),
        detail: tr(
          "image แบบนี้มีแค่โปรแกรม ไม่มี bash หรือ sh ให้เปิด ดู log แทนได้ หรือเลือก container อื่นใน pod นี้",
          "This image holds only the program, with no bash or sh to open. Read its logs instead, or pick another container in this pod.",
        ),
      };
    case "POD_NOT_RUNNING":
      return {
        title: tr("pod นี้ยังไม่ทำงาน จึงเปิด shell ไม่ได้", "This pod is not running, so there is no shell to open"),
        detail: tr(
          "โปรแกรมข้างในอาจเปิดแล้วปิดเองซ้ำๆ หรือยังเปิดไม่เสร็จ ดู log เพื่อหาสาเหตุก่อน",
          "The program inside may keep stopping, or has not started yet. Read its log to find out why.",
        ),
      };
    default:
      return {
        title: pane.error ? errorText(pane.error) : tr("เปิด shell ไม่สำเร็จ", "Couldn't open a shell"),
        detail: "",
      };
  }
}

/** In place of the terminal while there is none. */
export function PodPanel({ pane, target }: { pane: Pane; target: PodTarget }) {
  const t = useText();
  const code = pane.error?.code;
  const isForbidden = code === "RANCHER_FORBIDDEN";
  const isMissing = code === "POD_SHELL_MISSING";
  const isGone = pane.replacedBy !== null;
  const isFailed = pane.status === "failed";
  const isBusy = pane.status === "connecting";
  const words = trouble(pane, target);
  let title = t("ยังไม่ได้เปิด shell", "The shell is not open");
  if (isBusy) title = t("กำลังเปิด shell ใน pod", "Opening a shell in the pod");
  else if (isFailed) title = words.title;
  const askAdmin = () => {
    void writeText(`pods/exec: create, namespace ${target.workload.namespace}`)
      .then(() => say(tr("คัดลอกแล้ว", "Copied")))
      .catch(() => {});
  };
  return (
    <div className="conn">
      <div className="connin">
        <div className="cplain">
          <div className="col" style={{ gap: 6 }}>
            <h2 style={{ fontSize: 18 }}>{title}</h2>
            <p className="mut full">{podPlaceText(target)}</p>
            {isFailed && words.detail && <p>{words.detail}</p>}
          </div>
          <div className="row" style={{ flexWrap: "wrap" }}>
            {isBusy && (
              <button className="btn" onClick={() => cancelConnect(pane.id)}>
                {t("ยกเลิก", "Cancel")}
              </button>
            )}
            {isFailed && isGone && <NewPodButton pane={pane} target={target} />}
            {isFailed && !isGone && isForbidden && (
              <button className="btn pri" onClick={askAdmin}>
                {t("คัดลอกข้อความถึงผู้ดูแล", "Copy a note for the admin")}
              </button>
            )}
            {isFailed && !isGone && isMissing && (
              <button className="btn pri" onClick={() => void pickContainer(pane.id)}>
                {t("เลือก container อื่น", "Pick another container")}
              </button>
            )}
            {isFailed && (
              <button className={`btn ${code === "POD_NOT_RUNNING" && !isGone ? "pri" : ""}`} onClick={() => showWorkload(target.workload)}>
                {code === "POD_NOT_RUNNING" ? t("ดู log ใน Rancher", "See the log in Rancher") : t("ดูใน Rancher", "See it in Rancher")}
              </button>
            )}
            {!isBusy && !isGone && !isMissing && (
              <button className={`btn ${isFailed ? "" : "pri"}`} onClick={() => void connect(pane.id)}>
                {isFailed ? t("ลองอีกครั้ง", "Try again") : t("เปิด shell", "Open a shell")}
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

function NewPodButton({ pane, target }: { pane: Pane; target: PodTarget }) {
  const t = useText();
  const { replacedBy } = pane;
  if (replacedBy) {
    return (
      <button className="btn pri" title={replacedBy} onClick={() => reopen(pane.id, { ...target, pod: replacedBy })}>
        {t("เปิดใน pod ใหม่", "Open in the new pod")}
      </button>
    );
  }
  return (
    <button className="btn pri" onClick={() => void findReplacement(pane.id)}>
      {t("หา pod ใหม่", "Look for the new pod")}
    </button>
  );
}

/** Under the text of a shell that has ended. */
export function PodEndedBar({ pane, target }: { pane: Pane; target: PodTarget }) {
  const t = useText();
  const isGone = pane.replacedBy !== null;
  let text = t("ปิด shell แล้ว pod ยังทำงานตามเดิม", "The shell is closed. The pod keeps running.");
  if (pane.error) text = t("สายที่ต่อกับ pod หลุด ข้อความด้านบนยังอยู่ครบ", "The line to the pod was lost. Everything above is kept.");
  if (pane.replacedBy) text = t(`pod นี้ถูกแทนที่แล้ว shell จึงปิดไป ตอนนี้ใช้ ${pane.replacedBy}`, `This pod was replaced, so the shell closed. ${pane.replacedBy} runs now.`);
  else if (isGone) text = t("pod นี้ไม่อยู่แล้ว shell จึงปิดไป และยังไม่มี pod ใหม่ที่พร้อม", "This pod is gone, so the shell closed. No new pod is ready yet.");
  return (
    <div className="foot row" style={{ flexDirection: "row", flexWrap: "wrap" }}>
      <p className="grow full" style={{ minWidth: 180 }}>{text}</p>
      {isGone ? (
        <NewPodButton pane={pane} target={target} />
      ) : (
        <button className="btn pri" onClick={() => void connect(pane.id)}>
          {t("เปิดอีกครั้ง", "Open again")}
        </button>
      )}
    </div>
  );
}

export function PodShellDialog({ target, containers, paneId }: Extract<Dialog, { kind: "podShell" }>) {
  const t = useText();
  const title = t("เปิด shell ใน container ไหน", "Which container to open a shell in");
  return (
    <Modal label={title} width={480}>
      <div className="col" style={{ padding: "22px 24px", gap: 14 }}>
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        <p className="mut mono full" style={{ fontSize: 12.5 }}>{target.pod}</p>
        <div className="kds">
          {containers.map(({ name, image }) => (
            <button key={name} className="kd" onClick={() => containerPicked({ ...target, container: name }, paneId)}>
              <b className="full" style={{ fontWeight: 600 }}>{name}</b>
              <br />
              <span className="mono full" style={{ fontSize: 12.5 }}>{image}</span>
            </button>
          ))}
        </div>
      </div>
    </Modal>
  );
}
