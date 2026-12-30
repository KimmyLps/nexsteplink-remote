// What a release shows while it looks after its new pods, and when one of them falls over.
import { TextAlignStart } from "lucide-react";
import { useEffect, useState } from "react";
import type { FallenPod } from "../ipc/bindings/FallenPod";
import type { ReleaseRun } from "../ipc/bindings/ReleaseRun";
import type { Watch } from "../ipc/bindings/Watch";
import type { WatchedPod } from "../ipc/bindings/WatchedPod";
import { asAppError, ipc } from "../ipc/client";
import { clock, plainOutput, WATCH_CELLS, watchCells, watchFalls } from "../lib/release";
import { errorText } from "../state/errors";
import { showPlaces } from "../state/logs";
import { goOnRelease } from "../state/release";
import { useText } from "../state/store";

export function WatchBox({ run, watch }: { run: ReleaseRun; watch: Watch }) {
  const t = useText();
  const falls = watchFalls(watch);
  const isWatching = run.state === "watching";
  return (
    <div className={`wtc ${isWatching ? "" : "fell"}`}>
      <div className="row" style={{ flexWrap: "wrap", gap: "4px 12px" }}>
        <b>
          {falls
            ? t(`pod เริ่มใหม่ ${falls} ครั้ง`, `Pods have restarted ${falls === 1 ? "once" : `${falls} times`}`)
            : watch.pods.length
              ? t("ทุก pod ปกติ", "Every pod is healthy")
              : t("กำลังเริ่มเฝ้าดู", "Starting to watch")}
        </b>
        <span className="mut mono">{t(`${clock(watch.elapsed)} จาก ${clock(watch.total)}`, `${clock(watch.elapsed)} of ${clock(watch.total)}`)}</span>
        <span className="grow" />
        {isWatching && (
          <button className="lnk mut" onClick={() => goOnRelease(run.trackId)}>
            {t("เลิกเฝ้าดู ถือว่าเสร็จ", "Stop watching, call it done")}
          </button>
        )}
      </div>
      <div className="wtg">
        {watch.pods.map((pod) => (
          <PodLine key={`${pod.workload.name}/${pod.name}`} pod={pod} watch={watch} />
        ))}
      </div>
    </div>
  );
}

function PodLine({ pod, watch }: { pod: WatchedPod; watch: Watch }) {
  const t = useText();
  const times = pod.falls.length;
  let text = pod.isReady ? t("ปกติ", "Healthy") : t("ยังไม่พร้อม", "Not ready");
  if (times) text = t(`เริ่มใหม่ ${times}`, times === 1 ? "1 restart" : `${times} restarts`);
  return (
    <>
      <span className="mono cut" title={pod.name}>{pod.name}</span>
      <span className="wtl" role="img" aria-label={text} style={{ gridTemplateColumns: `repeat(${WATCH_CELLS}, minmax(0, 1fr))` }}>
        {watchCells(pod, watch).map((cell, index) => (
          <i key={index} className={cell} />
        ))}
      </span>
      <span className={times ? "err" : "mut"}>{text}</span>
    </>
  );
}

/** The log of the pod that fell over, and what can be done about it. */
export function FallenPodBox({ run, pod, children }: { run: ReleaseRun; pod: FallenPod; children?: React.ReactNode }) {
  const t = useText();
  const [isPrevious, setPrevious] = useState(pod.hasPrevious);
  const [log, setLog] = useState<{ of: boolean; text: string } | null>(null);
  const { workload, pod: name, container } = pod;
  useEffect(() => {
    let isCurrent = true;
    const show = (text: string) => {
      if (isCurrent) setLog({ of: isPrevious, text });
    };
    ipc
      .readPodLog(workload, name, container, 200, isPrevious)
      .then((text) => show(plainOutput(text).join("\n") || t("ไม่มีข้อความ", "Nothing was printed")))
      .catch((reason: unknown) => show(errorText(asAppError(reason))));
    return () => {
      isCurrent = false;
    };
  }, [run.id, workload, name, container, isPrevious, t]);
  const end = pod.end;
  return (
    <div className="plg" role="alert">
      <div className="row" style={{ flexWrap: "wrap", gap: "6px 12px" }}>
        <h2 className="err">{name}</h2>
        <span className="grow" />
        {pod.hasPrevious && (
          <div className="seg" role="group" aria-label={t("log ของรอบไหน", "Which log")}>
            {[true, false].map((previous) => (
              <button key={String(previous)} className={previous === isPrevious ? "on" : ""} aria-pressed={previous === isPrevious} onClick={() => setPrevious(previous)}>
                {previous ? t("รอบที่เพิ่งล้ม", "The run that fell over") : t("รอบปัจจุบัน", "The current run")}
              </button>
            ))}
          </div>
        )}
      </div>
      <div className="scr mono rout" tabIndex={0} aria-label={`log ${name}`}>
        {log?.of === isPrevious ? log.text : t("กำลังอ่าน", "Reading")}
      </div>
      {end && <p>{endText(end.reason, end.exitCode, t)}</p>}
      <div className="row" style={{ flexWrap: "wrap" }}>
        {children}
        <button className="btn ghost" onClick={() => showPlaces([{ kind: "pods", workload }])}>
          <TextAlignStart size={15} />
          {t("ดู log ของทุก pod", "Logs of every pod")}
        </button>
      </div>
    </div>
  );
}

function endText(reason: string, code: number, t: (thai: string, english: string) => string): string {
  if (reason === "OOMKilled") {
    return t(
      `ใช้หน่วยความจำเกินที่ตั้งไว้ Kubernetes จึงปิด (OOMKilled, exit ${code})`,
      `It used more memory than its limit, so Kubernetes stopped it (OOMKilled, exit ${code}).`,
    );
  }
  if (code === 0) return t("โปรแกรมจบเองโดยไม่มีข้อผิดพลาด (exit 0) ทั้งที่ควรทำงานต่อ", "The program ended by itself without an error (exit 0), but it should keep running.");
  return t(`โปรแกรมปิดตัวเอง (${reason || "Error"}, exit ${code})`, `The program ended (${reason || "Error"}, exit ${code}).`);
}
