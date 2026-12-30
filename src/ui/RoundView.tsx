// Several apps in one release round: choosing them, one yes for all, and how far each one is.
import { ArrowDown, ArrowUp, Check, Play, Square } from "lucide-react";
import { useEffect, useState } from "react";
import type { ReleaseRun } from "../ipc/bindings/ReleaseRun";
import type { Round } from "../ipc/bindings/Round";
import type { RoundTrack } from "../ipc/bindings/RoundTrack";
import type { Track } from "../ipc/bindings/Track";
import { asAppError, ipc } from "../ipc/client";
import { ENVIRONMENTS } from "../lib/format";
import { imageVersion, isTag, shortVersion, targetName } from "../lib/images";
import { isLate, lastTargets, moved, stepName, trackTargets } from "../lib/release";
import { errorText } from "../state/errors";
import { isProduction, markOf } from "../state/rancher";
import { dayText, findTrack, openRelease, runningVersion } from "../state/release";
import {
  allTracks,
  askToTakeBack,
  canRelease,
  carryOnRound,
  changedIn,
  closeRound,
  haltRound,
  labelOf,
  outOf,
  proceedRound,
  runOf,
  startRound,
} from "../state/round";
import { set, tr, useStore, useText, type State } from "../state/store";
import { Empty, IconButton, Segments } from "./parts";
import { LoginBox } from "./ReleaseLogin";
import { PlannedChange } from "./ReleasePage";
import { MarkTape } from "./Rollout";

/** For the list beside the page. */
export function roundWord(round: Round | null): string {
  switch (round?.state) {
    case "asking":
      return tr("รอคุณ", "Needs you");
    case "halted":
      return tr("หยุดอยู่", "Stopped");
    case "preparing":
    case "changing":
      return tr("กำลังทำ", "Running");
    default:
      return "";
  }
}

export function RoundView() {
  const round = useStore((state) => state.round);
  return round ? <RoundProgress round={round} /> : <RoundSetup />;
}

/** Shows the environment as marked in Rancher, and the team's own name for it. */
function TrackName({ track, name }: { track: Track; name: string }) {
  const mark = useStore((state) => {
    const target = lastTargets(track).at(-1);
    return target ? markOf(state, target.workload) : null;
  });
  return (
    <>
      <b style={{ fontWeight: 600 }}>{name}</b>
      {track.name && <span className="mut">{track.name}</span>}
      <MarkTape mark={mark} />
    </>
  );
}

/* Choosing */

/** The tag that the setup's rule offers for each of these. */
function useOffers(ids: string[]): Record<string, string> {
  const [offers, setOffers] = useState<Record<string, string>>({});
  const state = useStore();
  const wanted = ids.flatMap((id) => {
    const track = findTrack(state, id)?.track;
    return track && (track.tagRule === "next" || track.tagRule === "date") ? [`${id} ${runningVersion(state, track) ?? ""}`] : [];
  });
  const key = wanted.join("|");
  useEffect(() => {
    let isCurrent = true;
    for (const one of key ? key.split("|") : []) {
      const [id = "", now] = one.split(" ");
      ipc.suggestTags(id, now || null, null, dayText()).then(
        ([first]) => isCurrent && first && setOffers((all) => ({ ...all, [id]: first.tag })),
        () => {},
      );
    }
    return () => {
      isCurrent = false;
    };
  }, [key]);
  return offers;
}

function RoundSetup() {
  const t = useText();
  const state = useStore();
  const [error, setError] = useState("");
  const [isStarting, setStarting] = useState(false);
  const all = allTracks(state);
  const { ids, tags, stopsOnFailure } = state.roundDraft;
  const chosen = ids.filter((id) => canRelease(state, id) && all.some(({ track }) => track.id === id));
  const offers = useOffers(chosen);
  if (all.length < 2) {
    return (
      <Empty
        title={t("ต้องมีอย่างน้อย 2 app", "It takes at least 2 apps")}
        detail={t("ตั้งค่า app เพิ่มก่อน แล้วจะออกพร้อมกันได้จากหน้านี้", "Set up another app first, then release them together from here.")}
      />
    );
  }
  const put = (change: Partial<State["roundDraft"]>) => {
    setError("");
    set(({ roundDraft }) => ({ roundDraft: { ...roundDraft, ...change } }));
  };
  const tagOf = (id: string) => tags[id] ?? offers[id] ?? "";
  const start = async () => {
    const items = chosen.map((trackId) => {
      const late = isLate(findTrack(state, trackId)!.track.tagRule);
      return { trackId, tag: late ? null : tagOf(trackId).trim() };
    });
    const wrong = items.find(({ tag }) => tag !== null && !isTag(tag));
    if (wrong) return setError(`${labelOf(state, wrong.trackId)}: ${t("ใส่ tag อย่างเดียว เช่น 1.8.2", "Enter only the tag, such as 1.8.2")}`);
    setStarting(true);
    setError("");
    try {
      await startRound(items, stopsOnFailure);
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    } finally {
      setStarting(false);
    }
  };
  const groups = new Map<string, { name: string; ids: string[] }>();
  for (const { track } of all) {
    if (!canRelease(state, track.id)) continue;
    const target = lastTargets(track).at(-1);
    const mark = target ? markOf(state, target.workload) : null;
    const group = groups.get(mark ?? "") ?? { name: mark ? ENVIRONMENTS[mark].name : t("ยังไม่ระบุ", "unmarked"), ids: [] };
    group.ids.push(track.id);
    groups.set(mark ?? "", group);
  }
  const count = chosen.length;
  return (
    <>
      <div className="col" style={{ gap: 5, maxWidth: 820 }}>
        <h1>{t("ออกหลาย app พร้อมกัน", "Release several apps")}</h1>
        <p className="mut">
          {t(
            "build ให้ครบทุกตัวก่อน แล้วถามคุณครั้งเดียว จากนั้นค่อยเปลี่ยนเวอร์ชันทีละ app ถ้าตัวไหน build ไม่ผ่าน จะยังไม่มีอะไรเปลี่ยนบน Production",
            "Everything is built first and you are asked once. Then the apps change one after another. If a build fails, nothing on Production has changed yet.",
          )}
        </p>
      </div>
      <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
        {[...groups].map(
          ([mark, group]) =>
            group.ids.length > 1 && (
              <button key={mark} className="chip tagc" onClick={() => put({ ids: group.ids })}>
                {t(`ทั้งหมดที่เป็น ${group.name}`, `Everything on ${group.name}`)}
                <span className="mut">{group.ids.length}</span>
              </button>
            ),
        )}
      </div>
      <div className="scrollx">
        <table className="tb btt">
          <thead>
            <tr>
              <th scope="col" style={{ width: "40%" }}>App</th>
              <th scope="col" style={{ width: "16%" }}>{t("รันอยู่ตอนนี้", "Running now")}</th>
              <th scope="col" style={{ width: "26%" }}>{t("เวอร์ชันใหม่", "New version")}</th>
              <th scope="col" style={{ width: "18%" }}>{t("ลำดับ", "Order")}</th>
            </tr>
          </thead>
          <tbody>
            {all.map(({ app, track }) => {
              const { id } = track;
              const at = chosen.indexOf(id);
              const isOn = at >= 0;
              const label = labelOf(state, id);
              const isFree = canRelease(state, id);
              const late = isLate(track.tagRule);
              return (
                <tr key={id} className={isOn ? "on" : ""}>
                  <th scope="row">
                    <div className="row" style={{ gap: 11 }}>
                      <button
                        className={`cb ${isOn ? "on" : ""}`}
                        role="checkbox"
                        aria-checked={isOn}
                        aria-label={label}
                        disabled={!isFree}
                        onClick={() => put({ ids: isOn ? chosen.filter((one) => one !== id) : [...chosen, id] })}
                      >
                        {isOn && <Check size={13} strokeWidth={3} />}
                      </button>
                      <TrackName track={track} name={app.name} />
                    </div>
                  </th>
                  <td className="mono">{runningVersion(state, track) ?? t("ไม่ทราบ", "Unknown")}</td>
                  <td>
                    {!isFree ? (
                      <span className="mut">{t("กำลังออกอยู่", "Being released")}</span>
                    ) : late ? (
                      <span className="mut">{t("รู้หลังดึงโค้ด", "Known after the pull")}</span>
                    ) : (
                      isOn && (
                        <input
                          className="inp mono"
                          style={{ height: 30, maxWidth: 170 }}
                          aria-label={t(`เวอร์ชันใหม่ของ ${label}`, `New version of ${label}`)}
                          spellCheck={false}
                          value={tagOf(id)}
                          onChange={(event) => put({ tags: { ...tags, [id]: event.target.value } })}
                        />
                      )
                    )}
                  </td>
                  <td>
                    {isOn && (
                      <div className="row" style={{ gap: 2 }}>
                        <b className="mono" style={{ width: 20 }}>{at + 1}</b>
                        <IconButton label={t(`ทำ ${label} ก่อนหน้านี้`, `Do ${label} earlier`)} disabled={at === 0} onClick={() => put({ ids: moved(chosen, at, -1) })}>
                          <ArrowUp size={15} />
                        </IconButton>
                        <IconButton label={t(`ทำ ${label} ทีหลัง`, `Do ${label} later`)} disabled={at === count - 1} onClick={() => put({ ids: moved(chosen, at, 1) })}>
                          <ArrowDown size={15} />
                        </IconButton>
                      </div>
                    )}
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      <div className="row" style={{ flexWrap: "wrap", gap: "8px 14px" }}>
        <span>{t("ถ้ามีตัวหนึ่งไม่ผ่าน", "If one of them fails")}</span>
        <Segments
          label={t("ถ้ามีตัวหนึ่งไม่ผ่าน", "If one of them fails")}
          value={stopsOnFailure ? "stop" : "go"}
          options={[
            ["stop", t("หยุดทั้งรอบ", "Stop the round")],
            ["go", t("ทำตัวที่เหลือต่อ", "Carry on with the rest")],
          ]}
          onChange={(value) => put({ stopsOnFailure: value === "stop" })}
        />
      </div>
      {error && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
      <div>
        <button className="btn pri" style={{ height: 42, padding: "0 22px" }} disabled={count < 2 || isStarting} onClick={() => void start()}>
          <Play size={16} />
          {count < 2 ? t("เลือกอย่างน้อย 2 app", "Choose at least 2 apps") : t(`เริ่มออก ${count} app`, `Release ${count} apps`)}
        </button>
      </div>
    </>
  );
}

/* Running */

const isTrouble = (run: ReleaseRun | undefined) => run !== undefined && ["failed", "unwell", "stopped"].includes(run.state);

function RoundProgress({ round }: { round: Round }) {
  const t = useText();
  const state = useStore();
  const [isChecking, setChecking] = useState(false);
  const count = round.tracks.length;
  const names = (ids: string[]) => ids.map((id) => labelOf(state, id)).join(", ");
  const lost = round.tracks.filter(({ trackId, error }) => error || isTrouble(runOf(state, round, trackId))).map(({ trackId }) => trackId);
  const changed = changedIn(state, round);
  const watching = round.tracks.filter(({ trackId }) => runOf(state, round, trackId)?.state === "watching").length;
  const needy = round.tracks.find(({ trackId }) => needsUser(state, round, trackId));
  const asking = round.tracks.flatMap(({ trackId }) => runOf(state, round, trackId) ?? []).find(({ question }) => question);
  const isOver = round.state === "halted" || round.state === "done";
  let title: string;
  let detail = "";
  let look = "";
  switch (round.state) {
    case "preparing":
      title = t(`กำลังเตรียมตัวที่ ${Math.min(round.at + 1, count)} จาก ${count}`, `Preparing ${Math.min(round.at + 1, count)} of ${count}`);
      detail = t("ทำทีละตัวตามลำดับ ยังไม่เปลี่ยนตัวที่ต้องถามคุณก่อน", "One at a time, in order. Nothing that needs your yes has changed yet.");
      break;
    case "asking":
      title = t("พร้อมแล้ว รอคุณยืนยันครั้งเดียว", "Ready. Waiting for one yes");
      look = "ask";
      break;
    case "changing": {
      const at = Math.min(round.at + 1, round.ready.length);
      title = t(`กำลังเปลี่ยนตัวที่ ${at} จาก ${round.ready.length}`, `Changing ${at} of ${round.ready.length}`);
      break;
    }
    case "halted":
      title =
        round.isHaltedByUser
          ? t("หยุดทั้งรอบตามที่คุณสั่ง", "You stopped the round")
          : !lost.length
            ? t("หยุดทั้งรอบอยู่", "The round is on hold")
            : t(`หยุดทั้งรอบเพราะ ${names(lost)}`, `The round stopped at ${names(lost)}`);
      detail = changed.length
        ? t(`เปลี่ยนไปแล้ว ${changed.length} app ที่เหลือยังใช้เวอร์ชันเดิม`, `${changed.length} already changed. The rest still run the old version.`)
        : t("ยังไม่มี app ไหนถูกเปลี่ยนใน Rancher", "Nothing has changed in Rancher yet");
      look = "fail";
      break;
    case "done": {
      const out = outOf(state, round).length;
      if (round.wentBack) title = goingBackTitle(state, round);
      else if (out < count) title = t(`ออกได้ ${out} จาก ${count} app`, `${out} of ${count} apps are out`);
      else if (watching) title = t(`ขึ้นครบแล้ว ยังเฝ้าดู ${watching} app`, `All up, still watching ${watching}`);
      else title = t(`ออกครบ ${count} app แล้ว`, `All ${count} apps are out`);
      look = round.wentBack ? "" : lost.length ? "fail" : watching || out < count ? "" : "done";
    }
  }
  if (needy && !isOver) {
    title = t(`${labelOf(state, needy.trackId)} รอคุณตอบ`, `${labelOf(state, needy.trackId)} is waiting for you`);
    look = "ask";
  }
  if (round.isStopping) detail = t("จะหยุดเมื่อตัวที่ทำอยู่เสร็จ", "It stops once the current app is done");
  const takeBack = async () => {
    setChecking(true);
    await askToTakeBack(round);
    setChecking(false);
  };
  return (
    <>
      <div className={`rsum ${look}`} role="status">
        <h1 className="grow" style={{ minWidth: 260 }}>{title}</h1>
        {(round.state === "preparing" || round.state === "changing") && (
          <button className="btn" disabled={round.isStopping} onClick={() => haltRound(round)}>
            <Square size={14} />
            {t("หยุดหลังตัวนี้", "Stop after this one")}
          </button>
        )}
        {isOver && changed.length > 0 && (
          <button className={`btn ${lost.length ? "pri" : ""}`} disabled={isChecking} onClick={() => void takeBack()}>
            {t(`ย้อนกลับ ${changed.length} app`, changed.length === 1 ? "Take 1 app back" : `Take ${changed.length} apps back`)}
          </button>
        )}
        {round.canCarryOn && (
          <button className="btn" onClick={() => carryOnRound(round)}>
            {t("ทำที่เหลือต่อ", "Carry on with the rest")}
          </button>
        )}
        {isOver && (
          <button className="btn" onClick={() => closeRound(round)}>
            {t("ปิดรอบนี้", "Close this round")}
          </button>
        )}
      </div>
      {detail && <p className="mut" style={{ marginTop: -12 }}>{detail}</p>}
      <ol className="btl">
        {round.tracks.map((track, index) => (
          <TrackRow key={track.trackId} round={round} track={track} number={index + 1} />
        ))}
      </ol>
      {asking?.question && (
        <div className="col" style={{ gap: 6 }}>
          <p className="mut">{labelOf(state, asking.trackId)}</p>
          <LoginBox key={asking.question.id} run={asking} question={asking.question} />
        </div>
      )}
      {round.state === "asking" && <OneYes round={round} />}
    </>
  );
}

function goingBackTitle(state: State, round: Round): string {
  const runs = round.tracks.flatMap(({ trackId }) => runOf(state, round, trackId) ?? []).filter(({ isGoingBack }) => isGoingBack);
  if (runs.some((run) => run.state === "goingBack")) return tr("กำลังย้อนกลับ", "Going back");
  return runs.some((run) => run.state === "failed") ? tr("บาง app ย้อนกลับไม่สำเร็จ", "Some apps could not go back") : tr("ย้อนกลับแล้ว", "Went back");
}

/** Whether this app waits for something that the one yes doesn't cover. */
function needsUser(state: State, round: Round, trackId: string): boolean {
  const run = runOf(state, round, trackId);
  if (!run) return false;
  if (run.question) return true;
  if (run.state !== "waiting" && run.state !== "moved") return false;
  const step = findTrack(state, trackId)?.track.steps[run.step];
  if (step?.kind !== "deploy") return true;
  return round.state === "changing" && round.ready[round.at] === trackId;
}

function TrackRow({ round, track: { trackId, tag, error }, number }: { round: Round; track: RoundTrack; number: number }) {
  const t = useText();
  const state = useStore();
  const found = findTrack(state, trackId);
  if (!found) return null;
  const { app, track } = found;
  const run = runOf(state, round, trackId);
  const isNeedy = needsUser(state, round, trackId);
  const { word, look, led } = error
    ? { word: errorText(error), look: "err", led: "fail" }
    : isNeedy
      ? { word: run?.question ? t("รอคุณตอบ", "Waiting for your answer") : t("รอคุณกดไปต่อ", "Waiting for you"), look: "y", led: "ask" }
      : howIsIt(run, track);
  const before = run?.changes[0] ?? run?.planned[0];
  const from = before ? shortVersion(imageVersion(before.from)) : runningVersion(state, track);
  return (
    <li>
      <span className="mono mut">{number}</span>
      <i className={`led ${led}`} />
      <div className="btn2">
        <TrackName track={track} name={app.name} />
      </div>
      <div className="row mono" style={{ gap: 8 }}>
        <span className="mut">{from ?? "?"}</span>
        <i className="cbl" style={{ maxWidth: 26 }} />
        <b>{run?.tag ?? tag ?? "…"}</b>
      </div>
      <div className="btg" aria-hidden="true">
        {track.steps.map((step, index) => (
          <i key={index} className={`bts ${partLook(run, index)}`} title={stepName("name" in step ? step : { kind: step.kind }, t)} />
        ))}
      </div>
      <span className={look}>{word}</span>
      <button className="btn" style={{ height: 28 }} onClick={() => openRelease(trackId)}>
        {t("ดูรายละเอียด", "Details")}
      </button>
    </li>
  );
}

function partLook(run: ReleaseRun | undefined, index: number): string {
  if (!run) return "";
  if (run.steps[index]?.tookMs != null || run.state === "done") return "dn";
  if (index !== run.step || run.isGoingBack) return "";
  if (run.state === "failed" || run.state === "unwell") return "bd";
  if (run.question || run.state === "waiting" || run.state === "moved" || run.state === "stopped") return "st";
  return run.state === "watching" ? "dn" : "nw";
}

function howIsIt(run: ReleaseRun | undefined, track: Track): { word: string; look: string; led: string } {
  if (!run) return { word: tr("รอคิว", "In the queue"), look: "mut", led: "" };
  const step = track.steps[run.step];
  const falls = run.steps.reduce((sum, { watched }) => sum + (watched?.kind === "restarted" ? watched.times : 0), 0);
  switch (run.state) {
    case "running":
      return { word: step ? stepName("name" in step ? step : { kind: step.kind }, tr) : tr("กำลังทำ", "Working"), look: "mut", led: "busy" };
    case "deploying":
      return { word: tr("กำลังเปลี่ยน pod", "Replacing pods"), look: "mut", led: "busy" };
    case "watching":
      return { word: tr("ขึ้นแล้ว เฝ้าดูอยู่", "Up, being watched"), look: "mut", led: "ready" };
    case "unwell":
      return { word: tr("ขึ้นแล้วแต่ pod ล้ม", "Up, but a pod falls over"), look: "err", led: "fail" };
    case "waiting":
      return { word: tr("build เสร็จ รอเปลี่ยน", "Built, ready to change"), look: "mut", led: "" };
    case "moved":
      return { word: tr("พร้อม แต่มีคนเปลี่ยนระหว่างนี้", "Ready, but someone changed it meanwhile"), look: "y", led: "" };
    case "failed":
      return { word: run.isGoingBack ? tr("ย้อนกลับไม่สำเร็จ", "Going back did not work out") : tr("ไม่ผ่าน", "Failed"), look: "err", led: "fail" };
    case "stopped":
      return { word: tr("หยุดไว้", "Stopped"), look: "mut", led: "" };
    case "goingBack":
      return { word: tr("กำลังย้อนกลับ", "Going back"), look: "mut", led: "busy" };
    case "wentBack":
      return { word: tr("ย้อนกลับแล้ว", "Back on the old version"), look: "mut", led: "" };
    case "done":
      return falls
        ? { word: tr(`เสร็จ แต่ pod เริ่มใหม่ ${falls} ครั้ง`, `Done, but ${falls} pod ${falls === 1 ? "restart" : "restarts"}`), look: "y", led: "ready" }
        : { word: tr("เสร็จแล้ว", "Done"), look: "ok", led: "ready" };
  }
}

function OneYes({ round }: { round: Round }) {
  const t = useText();
  const state = useStore();
  const count = round.ready.length;
  const runs = round.ready.flatMap((id) => state.releaseRuns[id] ?? []);
  const marks = runs.flatMap(({ planned }) => planned.map(({ target }) => markOf(state, target.workload)));
  const isProd = marks.some(isProduction);
  const taken = runs.filter((run) => run.state === "moved").map(({ trackId }) => labelOf(state, trackId));
  const hasLater = runs.some((run) => {
    const track = findTrack(state, run.trackId)?.track;
    return track?.steps.slice(run.step + 1).some(({ kind }) => kind === "deploy");
  });
  const needed = round.ready.flatMap((id) => {
    const track = findTrack(state, id)?.track;
    return track ? trackTargets(track) : [];
  });
  const isLoaded = runs.length === count && needed.length > 0;
  const title = t(`เปลี่ยน ${count} app ในรอบนี้`, count === 1 ? "Change 1 app in this round" : `Change ${count} apps in this round`);
  return (
    <div className={`rask ${isProd ? "prod" : "stg"}`} role="group" aria-label={title}>
      <h2>{title}</h2>
      <p>
        {t(
          "image ครบทุกตัวแล้ว จะเปลี่ยนทีละ app ตามลำดับ และเฝ้าดูให้ทุกตัว",
          "Every image is ready. Apps change one after another, and each one is watched.",
        )}
        {marks.some((mark) => mark === null) &&
          t(" namespace ที่ยังไม่มีใครระบุสภาพแวดล้อมจะถามเหมือน Production", " Namespaces that nobody has marked are treated as Production.")}
      </p>
      {taken.length > 0 && (
        <p className="y">
          {t(
            `มีคน deploy ${taken.join(", ")} ระหว่างที่คุณ build ถ้ายืนยัน งานของเขาจะถูกแทนที่`,
            `Someone deployed ${taken.join(", ")} while you were building. Your yes replaces their version.`,
          )}
        </p>
      )}
      {runs.flatMap(({ trackId, planned }) => planned.map((change) => <PlannedChange key={`${trackId} ${targetName(change.target)}`} change={change} />))}
      {hasLater && (
        <p className="mut">
          {t("ขั้น deploy ถัดไปของ app ที่มีหลายขั้นจะถามแยกอีกครั้ง", "Apps with more than one deploy step ask again before the next one.")}
        </p>
      )}
      <div className="row">
        <button className="btn pri" disabled={!isLoaded} onClick={() => proceedRound(round)}>
          {count === 1 ? t("ยืนยัน 1 app", "Yes to 1 app") : t(`ยืนยันทั้ง ${count} app`, `Yes to all ${count}`)}
        </button>
        <button className="btn" onClick={() => haltRound(round)}>
          {t("หยุดไว้ก่อน", "Stop here")}
        </button>
      </div>
    </div>
  );
}
