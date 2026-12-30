import { Fragment } from "react";
import type { DeployTarget } from "../ipc/bindings/DeployTarget";
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import type { RunAs } from "../ipc/bindings/RunAs";
import { ipc } from "../ipc/client";
import { keyText, containerOf, splitImage } from "../lib/images";
import { sendsTo } from "../lib/release";
import {
  isReviewComplete,
  isSameLine,
  needsServer,
  oldTrack,
  reviewLines,
  sharedKey,
  sharedServers,
  sharedTargets,
  trackLines,
  type Review,
  type ReviewLine,
} from "../lib/release-file";
import { attempt } from "../state/errors";
import { findWorkload, markOf } from "../state/rancher";
import { acceptReview, editSetup, isLive } from "../state/release";
import { serverName } from "../state/sessions";
import { set, tr, useStore, useText } from "../state/store";
import { ServerOptions } from "./parts";
import { runAsText } from "./ReleaseLogin";
import { ContainerSelect, WorkloadSelect } from "./ReleaseEditor";
import { MarkTape } from "./Rollout";

/** The account that every step on the build machine runs as. */
function runAsLine(runAs: RunAs | null | undefined): ReviewLine {
  return {
    kind: "runAs",
    title: tr("ทำงานบนเครื่อง build ด้วย", "Works on the build machine as"),
    text: runAs ? runAsText(runAs) : tr("user ที่ใช้เชื่อมต่อ", "The user that connects"),
    isCommand: !!runAs,
  };
}

/** A setup from a file runs only after someone here has seen every command in it. */
export function ReleaseReview({ review }: { review: Review }) {
  const t = useText();
  const { file, old, serverId, servers } = review;
  // Its steps can't change under a run.
  const isRunning = useStore(({ releaseRuns }) => Object.values(releaseRuns).some(({ appId, state }) => appId === old?.id && isLive(state)));
  const change = (next: Partial<Review>) => set({ releaseReview: { ...review, ...next } });
  const tracks = file.environments.map((track, index) => ({ track, before: oldTrack(old, index, track.name) }));
  const calls = (name: string | null) => (
    <span className="mut" style={{ fontWeight: 400 }}>
      {t("ในไฟล์ใช้ชื่อ", "The file calls it")} {name || t("ไม่ได้ระบุ", "nothing")}
    </span>
  );
  return (
    <>
      <div className="col" style={{ gap: 6, maxWidth: 760 }}>
        <h1>
          {old
            ? t(`ตรวจ ${file.name} ที่นำเข้าใหม่`, `Check the new copy of ${file.name}`)
            : t(`ตรวจ ${file.name} ก่อนใช้ครั้งแรก`, `Check ${file.name} before its first run`)}
        </h1>
        <p>
          {old
            ? t(
                "ช่องที่เน้นไว้คือส่วนที่ต่างจากที่คุณเคยอนุญาต ดูจุดที่ต่างก่อนใช้ต่อ",
                "The highlighted steps differ from what you allowed. Look at the difference before using it.",
              )
            : t(
                "ไฟล์นี้จะรันคำสั่งด้านล่างบนเซิร์ฟเวอร์ของคุณ ใช้ต่อเมื่อคุณเข้าใจทุกคำสั่ง",
                "This file will run the commands below on your servers. Use it only if you understand every one.",
              )}
        </p>
      </div>
      {(file.runAs || old?.runAs) && (
        <ol className="rvl">
          <Line
            now={runAsLine(file.runAs)}
            before={old ? runAsLine(old.runAs) : runAsLine(file.runAs)}
          />
        </ol>
      )}
      {tracks.map(({ track, before }) => (
        <div key={track.name} className="col" style={{ gap: 6 }}>
          {track.name && <h2>{track.name}</h2>}
          <p className="mono mut" style={{ fontSize: 12.5, overflowWrap: "anywhere" }}>
            {track.image}
            {before && before.image !== track.image && (
              <>
                {" "}
                <span className="old">{before.image}</span>
              </>
            )}
          </p>
          <ol className="rvl">
            {reviewLines(track, before, serverName, t).map(({ now, before: past }, index) => (
              <Line key={index} number={index + 1} now={now} before={before ? past : now} />
            ))}
          </ol>
        </div>
      ))}
      <div className="rfm">
        {needsServer(file) && (
          <label className="fld">
            {t("รันบนเครื่องไหนของคุณ", "Which of your servers runs it?")}
            <select className="inp" value={serverId ?? ""} onChange={(event) => change({ serverId: event.target.value || null })}>
              <option value="">{t("เลือกเซิร์ฟเวอร์", "Choose a server")}</option>
              <ServerOptions />
            </select>
            {calls(file.server)}
          </label>
        )}
        {sharedServers(file).map((name) => (
          <label key={name} className="fld">
            {t(`ขั้นที่รันบน ${name}`, `Steps that run on ${name}`)}
            <select
              className="inp"
              value={servers[name] ?? ""}
              onChange={(event) => change({ servers: { ...servers, [name]: event.target.value } })}
            >
              <option value="">{t("เลือกเซิร์ฟเวอร์", "Choose a server")}</option>
              <ServerOptions />
            </select>
            {calls(name)}
          </label>
        ))}
      </div>
      <Targets review={review} onChange={(targets) => change({ targets })} calls={calls} />
      <div className="row">
        <button className="btn pri" disabled={isRunning || !isReviewComplete(review)} onClick={() => void acceptReview(review)}>
          {old ? t("อนุญาตและใช้ชุดใหม่", "Allow and use the new copy") : t("อนุญาตคำสั่งเหล่านี้", "Allow these commands")}
        </button>
        <button className="btn" onClick={() => set({ releaseReview: null })}>
          {old ? t("ใช้ชุดเดิมต่อ", "Keep the old one") : t("ไม่ใช้ไฟล์นี้", "Do not use this file")}
        </button>
        {isRunning && <span className="mut">{t("รอให้รอบที่ทำอยู่จบก่อน", "Wait for the release in progress to end first")}</span>}
      </div>
    </>
  );
}

/** A setup from a backup file. Everything it needs is here, so only its commands are left to read. */
export function BackupReview({ app }: { app: ReleaseApp }) {
  const t = useText();
  const accept = () =>
    void attempt(async () => {
      const accepted = await ipc.acceptRelease(app.id);
      set(({ releaseApps }) => ({ releaseApps: releaseApps.map((one) => (one.id === app.id ? accepted : one)) }));
    });
  const runAs = app.runAs && runAsLine(app.runAs);
  return (
    <>
      <div className="col" style={{ gap: 6, maxWidth: 760 }}>
        <h1>{t(`ตรวจ ${app.name} ก่อนรันครั้งแรก`, `Check ${app.name} before its first run`)}</h1>
        <p>
          {t(
            `ชุดนี้มาจากไฟล์สำรอง และจะรันคำสั่งด้านล่าง${app.serverId ? `บน ${serverName(app.serverId)}` : ""} ใช้ต่อเมื่อคุณเข้าใจทุกคำสั่ง`,
            `This setup came from a backup file and runs the commands below${app.serverId ? ` on ${serverName(app.serverId)}` : ""}. Use it only if you understand every one.`,
          )}
        </p>
      </div>
      {runAs && (
        <ol className="rvl">
          <Line now={runAs} before={runAs} />
        </ol>
      )}
      {app.tracks.map((track) => (
        <div key={track.id} className="col" style={{ gap: 6 }}>
          {track.name && <h2>{track.name}</h2>}
          <p className="mono mut" style={{ fontSize: 12.5, overflowWrap: "anywhere" }}>{track.image}</p>
          <ol className="rvl">
            {trackLines(track, serverName, t).map((line, index) => (
              <Line key={index} number={index + 1} now={line} before={line} />
            ))}
          </ol>
        </div>
      ))}
      <div className="row">
        <button className="btn pri" onClick={accept}>{t("อนุญาตคำสั่งเหล่านี้", "Allow these commands")}</button>
        <button className="btn" onClick={() => editSetup(app, app.tracks[0]!.id)}>{t("แก้ขั้นตอน", "Edit steps")}</button>
      </div>
    </>
  );
}

function Line({ number, now, before }: { number?: number; now: ReviewLine | null; before: ReviewLine | null }) {
  const t = useText();
  const isChanged = !isSameLine(now, before);
  const hosts = now ? sendsTo(now.text) : [];
  return (
    <li className={`rvs ${isChanged ? "chg" : ""}`}>
      {number !== undefined && <span className="mut mono">{number}</span>}
      <div className="col" style={{ gap: 3, minWidth: 0 }}>
        <b>{now?.title ?? t("ขั้นนี้ถูกเอาออก", "This step was removed")}</b>
        {isChanged && before && (
          <span className="mono old" style={{ whiteSpace: "pre-wrap" }}>
            {before.title === now?.title ? before.text : `${before.title}\n${before.text}`.trim()}
          </span>
        )}
        {now?.text && (
          <span className={now.isCommand ? "mono" : "mut"} style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}>
            {now.text}
          </span>
        )}
        {hosts.length > 0 && <span className="y">{t(`ส่งข้อมูลออกไปที่ ${hosts.join(", ")}`, `Sends data to ${hosts.join(", ")}`)}</span>}
      </div>
    </li>
  );
}

function Targets(props: {
  review: Review;
  onChange: (targets: Record<string, DeployTarget>) => void;
  calls: (name: string) => React.ReactNode;
}) {
  const t = useText();
  const state = useStore();
  const { file, targets } = props.review;
  const wanted = sharedTargets(file);
  if (!wanted.length) return null;
  if (!state.ranchers.length) {
    return (
      <p className="row y">
        {t("ยังไม่ได้เชื่อมต่อ Rancher", "Rancher is not connected")}
        <button className="btn" onClick={() => set({ screen: "rancher" })}>
          {t("ไปที่ Rancher", "Go to Rancher")}
        </button>
      </p>
    );
  }
  // The image that each one gets, to notice a wrong pick.
  const images = new Map(
    file.environments.flatMap(({ image, steps }) => {
      let current = image;
      return steps.flatMap((step) => {
        if (step.kind !== "deploy") return [];
        current = step.image?.name ?? current;
        return step.targets.map((target): [string, string] => [sharedKey(target), current]);
      });
    }),
  );
  return (
    <div className="col" style={{ gap: 12 }}>
      <h2>{t("deploy ไปที่ไหน", "Deploy to")}</h2>
      {wanted.map((target) => {
        const key = sharedKey(target);
        const image = images.get(key) ?? "";
        const chosen = targets[key] ?? null;
        const running = chosen && chosen.container !== "" && containerOf(findWorkload(state, chosen.workload), chosen.container)?.image;
        const isOdd = running && splitImage(running).name !== image;
        const pick = (next: DeployTarget | null) => {
          const others = Object.fromEntries(Object.entries(targets).filter(([one]) => one !== key));
          props.onChange(next ? { ...others, [key]: next } : others);
        };
        return (
          <Fragment key={key}>
            <div className="fld">
              <div className="row">
                <WorkloadSelect target={chosen} image={image} onChange={pick} />
                {chosen && <MarkTape key={keyText(chosen.workload)} mark={markOf(state, chosen.workload)} />}
              </div>
              {props.calls(`${target.cluster}: ${target.namespace} / ${target.name}${target.container ? ` (${target.container})` : ""}`)}
            </div>
            {chosen && <ContainerSelect target={chosen} onChange={pick} />}
            {chosen && isOdd && (
              <p className="y" style={{ maxWidth: 860, overflowWrap: "anywhere" }}>
                {t(
                  `${chosen.workload.name} ใช้ image อื่นอยู่ (${splitImage(running).name}) การ deploy จะเปลี่ยนเป็น image ของชุดนี้ ตรวจว่าเลือกถูกตัว`,
                  `${chosen.workload.name} runs a different image today (${splitImage(running).name}). A deploy would replace it with this setup’s image. Check that you picked the right one.`,
                )}
              </p>
            )}
          </Fragment>
        );
      })}
    </div>
  );
}
