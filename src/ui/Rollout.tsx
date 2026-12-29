import type { Environment } from "../ipc/bindings/Environment";
import type { Rollout } from "../ipc/bindings/Rollout";
import { ENVIRONMENTS } from "../lib/format";
import { imageVersion, shortVersion, splitImage } from "../lib/images";
import { tr, useText } from "../state/store";

/** A namespace's mark. Without one it counts as Production, and says that nobody has marked it. */
export function MarkTape({ mark, name, short }: { mark: Environment | null; name?: string; short?: boolean }) {
  const t = useText();
  if (mark === null) return <span className="tape none">{name ?? t("ยังไม่ระบุ", "Not marked")}</span>;
  const { tape, short: brief, name: full } = ENVIRONMENTS[mark];
  return <span className={`tape ${tape}`}>{name ?? (short ? brief : full)}</span>;
}

/** Enough to see how far it is. The words beside them have the exact number. */
const MOST_DOTS = 12;

function Dots({ count, kind }: { count: number; kind: string }) {
  return Array.from({ length: Math.min(count, MOST_DOTS) }, (_, index) => <i key={`${kind}${index}`} className={kind} />);
}

const CABLES = { running: "nw", done: "dn", failed: "bd" } as const;

/** Pods moving from one version to the next. */
export function RolloutPods({ rollout }: { rollout: Rollout }) {
  const t = useText();
  const { from, to, state, desired, newReady, oldReady } = rollout;
  const isRestart = rollout.kind === "restart";
  const isSameName = splitImage(from).name === splitImage(to).name;
  const version = (image: string) => (isSameName ? shortVersion(imageVersion(image)) : image);
  return (
    <div className="rt vs">
      <span className="rtn">
        <b className="mono cut" title={from}>{isRestart ? t("pod เดิม", "Old pods") : version(from)}</b>
        <span className="pds">
          <Dots count={oldReady} kind="pd" />
          <span className="mut">
            {state === "done" && !oldReady ? t("ปิดแล้ว", "Gone") : t(`ยังทำงาน ${oldReady}`, `${oldReady} still running`)}
          </span>
        </span>
      </span>
      <i className={`cbl ${CABLES[state]}`} />
      <span className={`rtn new ${state === "failed" ? "bad" : ""}`}>
        <b className="mono cut" title={to}>{isRestart ? t("pod ใหม่", "New pods") : version(to)}</b>
        <span className="pds">
          <Dots count={newReady} kind="pd" />
          {newReady < desired && state !== "done" && <i className={`pd ${state === "failed" ? "x" : "w"}`} />}
          <span className="mut">{t(`พร้อม ${newReady} จาก ${desired}`, `${newReady} of ${desired} ready`)}</span>
        </span>
      </span>
    </div>
  );
}

/** Why a change didn't work out, and what still runs. */
export function rolloutProblem({ problem, message, to, oldReady, newReady }: Rollout): string {
  const version = shortVersion(imageVersion(to));
  const said = message ? ` (${message})` : "";
  const left = oldReady
    ? tr(` pod เดิมยังทำงานอยู่ ${oldReady} ตัว`, ` ${oldReady === 1 ? "1 old pod is" : `${oldReady} old pods are`} still running.`)
    : "";
  switch (problem) {
    case "image":
      return tr(`ดึง image ไม่ได้ ตรวจว่ามี ${to} ใน registry${said}`, `Could not pull the image. Check that ${to} is in the registry${said}.`) + left;
    case "crash":
      return tr(`${version} เปิดแล้วปิดเองซ้ำๆ${said}`, `${version} keeps starting and stopping${said}.`) + left;
    case "stuck":
      return tr(`${version} ไม่พร้อมใช้งานภายในเวลาที่ Kubernetes กำหนด${said}`, `${version} was not ready in the time Kubernetes allows${said}.`) + left;
    case "paused":
      return tr(
        "workload นี้ถูกพักการ deploy ไว้ใน Kubernetes จึงยังไม่เปลี่ยน pod กดให้ทำต่อใน Rancher",
        "This workload’s rollout is paused in Kubernetes, so no pods were replaced. Resume it in Rancher.",
      );
    case "replaced":
      return tr("มีคนเปลี่ยน workload นี้อีกครั้งระหว่างที่กำลังเปลี่ยน", "Someone changed this workload again while it was changing");
    case "lost":
      return tr(
        "ติดต่อ Rancher ไม่ได้ จึงไม่รู้ว่าเปลี่ยนครบหรือยัง ดูสถานะล่าสุดในตาราง",
        "Lost contact with Rancher, so the outcome is unknown. See the table for the latest state.",
      );
    default:
      return tr(`${version} ใช้ไม่ได้ ${newReady} pod พร้อม`, `${version} did not work out. ${newReady} pods are ready.`);
  }
}
