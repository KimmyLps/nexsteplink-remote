import { GitCompareArrows, Play, Plus, Settings, Ship, Square, SquareTerminal } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import type { Change } from "../ipc/bindings/Change";
import type { Code } from "../ipc/bindings/Code";
import type { Commit } from "../ipc/bindings/Commit";
import type { Environment } from "../ipc/bindings/Environment";
import type { LocalImage } from "../ipc/bindings/LocalImage";
import type { Release } from "../ipc/bindings/Release";
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import type { ReleaseRun } from "../ipc/bindings/ReleaseRun";
import type { Step } from "../ipc/bindings/Step";
import type { TagIdea } from "../ipc/bindings/TagIdea";
import type { TagReason } from "../ipc/bindings/TagReason";
import type { Track } from "../ipc/bindings/Track";
import { asAppError, ipc } from "../ipc/client";
import { ENVIRONMENTS, formatDate } from "../lib/format";
import { imageVersion, isTag, keyText, placeText, shortVersion, splitImage, targetName } from "../lib/images";
import { changesImage, comparedWith, imageAt, isLate, lastTargets, plainOutput, stepCommand, stepName, trackLabel, trackTargets } from "../lib/release";
import { attempt, errorText } from "../state/errors";
import { findWorkload, isProduction, markOf, showWorkload, useClusters, usePlaces } from "../state/rancher";
import {
  askToGoBack,
  canReturnTo,
  closeRelease,
  dayText,
  editSetup,
  findTrack,
  goOnRelease,
  isLive,
  loadHistory,
  openRelease,
  proceedRelease,
  readLocalImages,
  readyPlaces,
  retryRelease,
  runningImage,
  runningVersion,
  startRelease,
  stopRelease,
  targetImage,
} from "../state/release";
import { allTracks, isHeld, openRound } from "../state/round";
import { openServer, serverName } from "../state/sessions";
import { set, tr, useStore, useText, type State } from "../state/store";
import { Empty, IconButton } from "./parts";
import { ReleaseEditor } from "./ReleaseEditor";
import { LoginBox, PasswordForm, TypeAnswer } from "./ReleaseLogin";
import { BackupReview, ReleaseReview } from "./ReleaseReview";
import { roundWord, RoundView } from "./RoundView";
import { FallenPodBox, WatchBox } from "./ReleaseWatch";
import { canCompare, openConfig } from "../state/config";
import { ConfigNotes } from "./ConfigPage";
import { MarkTape, RolloutPods, rolloutProblem } from "./Rollout";

const addSetup = () => set({ dialog: { kind: "newRelease", from: "templates" } });

export function ReleasePage() {
  const t = useText();
  const state = useStore();
  const { releaseApps, releaseDraft, releaseReview, releaseTrack, isRoundOpen } = state;
  const first = releaseApps[0];
  const open = findTrack(state, releaseTrack) ?? (first && { app: first, track: mainTrack(state, first) });
  useClusters();
  const isChoosing = releaseDraft !== null || releaseReview !== null || isRoundOpen;
  const needed = releaseApps.flatMap(({ tracks }) => tracks.flatMap(trackTargets)).map(({ workload }) => placeText(workload));
  usePlaces(releaseDraft || releaseReview ? readyPlaces(state) : needed);
  return (
    <>
      <section className="page" style={{ flex: "0 0 236px", padding: "24px 12px 24px 16px", gap: 12 }}>
        <div className="row" style={{ paddingLeft: 8 }}>
          <h1 className="grow">{t("ออกเวอร์ชัน", "Releases")}</h1>
          <IconButton label={t("ตั้งค่าชุดใหม่", "New setup")} onClick={addSetup}>
            <Plus size={18} />
          </IconButton>
        </div>
        <div className="col" style={{ gap: 2 }}>
          {releaseApps.map((app) => {
            const track = mainTrack(state, app);
            const { word, led } = look(state, track);
            const isOn = !isChoosing && open?.app.id === app.id;
            return (
              <button
                key={app.id}
                className={`it ${isOn ? "on" : ""}`}
                style={{ padding: "9px 10px" }}
                aria-pressed={isOn}
                onClick={() => !isOn && openRelease(track.id)}
              >
                <i className={`led ${led}`} />
                <b className="cut grow" style={{ fontWeight: 600 }}>{app.name}</b>
                <span className="mut mono" style={{ fontSize: 12.5, whiteSpace: "nowrap" }}>{word}</span>
              </button>
            );
          })}
        </div>
        {allTracks(state).length > 1 && (
          <button className={`nav ${isRoundOpen ? "on" : ""}`} aria-pressed={isRoundOpen} onClick={openRound}>
            <Ship size={16} />
            <span className="grow">{t("ออกหลาย app", "Several apps")}</span>
            <span className="mut">{roundWord(state.round)}</span>
          </button>
        )}
      </section>
      <section className="page rel" style={{ borderLeft: "1px solid var(--line)" }}>
        {releaseReview ? (
          <ReleaseReview review={releaseReview} />
        ) : releaseDraft ? (
          <ReleaseEditor draft={releaseDraft} />
        ) : isRoundOpen ? (
          <RoundView />
        ) : open?.app.needsReview ? (
          <BackupReview app={open.app} />
        ) : open ? (
          <AppView key={open.track.id} {...open} />
        ) : (
          <Empty
            title={t("Build, push และ deploy จากหน้าเดียว", "Build, push and deploy from one page")}
            detail={t(
              "ตั้งค่าครั้งเดียวต่อหนึ่งโปรแกรม จากนั้นกดเริ่มแล้วโปรแกรมจะทำทีละขั้นให้ และหยุดถามก่อนเปลี่ยน Production ทุกครั้ง",
              "Set it up once per app. Then press start and each step runs in order, always stopping to ask before Production changes.",
            )}
          >
            <button className="btn pri" onClick={addSetup}>
              {t("ตั้งค่าชุดแรก", "Set up the first one")}
            </button>
          </Empty>
        )}
      </section>
    </>
  );
}

/* Which one to show, and how it is doing */

/** `null` for a namespace nobody has marked, `undefined` when the environment has no workload yet. */
function endMark(state: State, track: Track): Environment | null | undefined {
  const target = lastTargets(track).at(-1);
  return target && markOf(state, target.workload);
}

/** The environment that needs someone, or else the one that matters most. */
function mainTrack(state: State, { tracks }: ReleaseApp): Track {
  const busy = tracks.find(({ id }) => {
    const run = state.releaseRuns[id];
    return run && (isLive(run.state) || run.state === "failed" || run.state === "unwell");
  });
  const production = tracks.find((track) => {
    const mark = endMark(state, track);
    return mark !== undefined && isProduction(mark);
  });
  return busy ?? production ?? tracks.at(-1)!;
}

function look(state: State, track: Track): { word: string; led: string; isRunning: boolean } {
  const running = runningVersion(state, track) ?? "";
  const run = state.releaseRuns[track.id];
  const at = (word: string, led: string) => ({ word, led, isRunning: true });
  if (run?.question) return at(tr("รอคุณ", "Needs you"), "ask");
  switch (run?.state) {
    case "running":
      return at(tr("กำลังทำ", "Running"), "busy");
    case "deploying":
      return at(tr("กำลัง deploy", "Deploying"), "busy");
    case "goingBack":
      return at(tr("กำลังย้อนกลับ", "Going back"), "busy");
    case "waiting":
    case "moved":
      return at(tr("รอคุณ", "Needs you"), "ask");
    case "watching":
      return at(tr("เฝ้าดูอยู่", "Watching"), "busy");
    case "unwell":
      return at(tr("pod ล้ม", "Pod fell over"), "fail");
    case "failed":
      return at(tr("หยุดอยู่", "Stopped"), "fail");
    case "done":
      return { word: running, led: "ready", isRunning: false };
    default:
      return { word: running, led: "", isRunning: false };
  }
}

/* One environment of one app */

function AppView({ app, track }: { app: ReleaseApp; track: Track }) {
  const t = useText();
  const state = useStore();
  const run = state.releaseRuns[track.id];
  const [typed, setTyped] = useState<string | null>(null);
  const [images, setImages] = useState<LocalImage[] | null>(null);
  const now = runningVersion(state, track);
  const other = comparedWith(app, track);
  const ideas = useTagIdeas(track.id, now, other ? runningVersion(state, other) : null);
  useEffect(() => {
    void loadHistory(track.id);
  }, [track.id]);
  const isAutomatic = track.tagRule === "next" || track.tagRule === "date";
  const offered = track.tagRule === "pick" ? images?.[0]?.tag : isAutomatic ? ideas[0]?.tag : undefined;
  const tag = run ? run.tag : isLate(track.tagRule) ? null : (typed ?? offered ?? "");
  const isEditable = !app.tracks.some(({ id }) => isLive(state.releaseRuns[id]?.state));
  return (
    <>
      <div className="row" style={{ flexWrap: "wrap", gap: "10px 12px" }}>
        <h1 className="grow">{app.name}</h1>
        {canCompare(app) && (
          <button className="btn" onClick={() => openConfig(app, track.id)}>
            <GitCompareArrows size={15} />
            {t("เทียบ config", "Compare config")}
          </button>
        )}
        <button className="btn" disabled={!isEditable} onClick={() => editSetup(app, track.id)}>
          <Settings size={15} />
          {t("แก้ขั้นตอน", "Edit steps")}
        </button>
      </div>
      {app.tracks.length > 1 && <Environments app={app} open={track} />}
      <ImageWay app={app} track={track} run={run} tag={tag} />
      {run ? (
        <RunSummary track={track} run={run} />
      ) : (
        <StartBox
          app={app}
          track={track}
          tag={tag}
          ideas={ideas}
          images={images}
          onImages={setImages}
          onTag={setTyped}
        />
      )}
      <Steps key={run?.id} app={app} track={track} run={run} tag={tag} />
      <History track={track} run={run} />
    </>
  );
}

/** `now` is what the next version follows, and `same` what runs in the environment this one is compared with. */
function useTagIdeas(trackId: string, now: string | null, same: string | null): TagIdea[] {
  const releases = useStore((state) => state.releaseHistory[trackId]?.length);
  const [ideas, setIdeas] = useState<TagIdea[]>([]);
  useEffect(() => {
    let isCurrent = true;
    ipc.suggestTags(trackId, now, same, dayText()).then(
      (found) => isCurrent && setIdeas(found),
      () => {},
    );
    return () => {
      isCurrent = false;
    };
  }, [trackId, now, same, releases]);
  return ideas;
}

function Environments({ app, open }: { app: ReleaseApp; open: Track }) {
  const t = useText();
  const state = useStore();
  return (
    <div className="rvw" role="group" aria-label={t("ออกไปที่ไหน", "Where to release")}>
      {app.tracks.map((track) => {
        const mark = endMark(state, track) ?? null;
        const { word, led, isRunning } = look(state, track);
        const isOpen = track.id === open.id;
        const place = [track.folder, track.branch].filter(Boolean).join(", ");
        return (
          <button
            key={track.id}
            className={`rvn ${mark ? ENVIRONMENTS[mark].tape : "none"} ${isOpen ? "on" : ""}`}
            aria-pressed={isOpen}
            onClick={() => openRelease(track.id)}
          >
            <MarkTape mark={mark} name={track.name} />
            <b className="mono">{runningVersion(state, track) ?? t("ยังไม่มี", "Not yet")}</b>
            {isRunning && (
              <span className="row" style={{ gap: 6 }}>
                <i className={`led ${led}`} />
                {word}
              </span>
            )}
            <small className="mono mut cut" title={place}>{place}</small>
          </button>
        );
      })}
    </div>
  );
}

/* The way of the image: where it is made, where it is kept, where it runs */

/** Waiting, now, needs someone, went wrong, done. */
type Phase = "wt" | "nw" | "st" | "bd" | "dn";

function phaseOf(run: ReleaseRun | undefined, index: number): Phase {
  if (!run) return "wt";
  if (run.state === "done" || run.steps[index]?.tookMs != null) return "dn";
  if (index !== run.step) return "wt";
  if (run.question) return "st";
  switch (run.state) {
    case "running":
    case "deploying":
    case "watching":
      return "nw";
    case "waiting":
    case "moved":
    case "stopped":
      return "st";
    default:
      return "bd";
  }
}

/** What the steps built and sent. A run that goes back has the older tag, which it never built. */
function builtTag(run: ReleaseRun | undefined, tag: string | null): string | null {
  if (!run?.isGoingBack) return tag;
  const built = run.changes[0]?.to;
  return built ? imageVersion(built) : null;
}

function ImageWay({ app, track, run, tag }: { app: ReleaseApp; track: Track; run: ReleaseRun | undefined; tag: string | null }) {
  const t = useText();
  const state = useStore();
  const { steps } = track;
  const stops: { name: string; text: string; phase: Phase; mark?: Environment | null }[] = [];
  const build = steps.findIndex(({ kind }) => kind === "build");
  const push = steps.findIndex(({ kind }) => kind === "push");
  const deploys = steps.flatMap((step, index) => (step.kind === "deploy" ? [{ step, index }] : []));
  if (steps.some(({ kind }) => kind !== "deploy" && kind !== "ask")) {
    let phase = build < 0 ? "dn" : phaseOf(run, build);
    if (run && run.step < build) phase = run.state === "failed" ? "bd" : run.state === "running" ? "nw" : phase;
    stops.push({ name: serverName(app.serverId), text: (phase === "dn" && builtTag(run, tag)) || track.branch, phase });
  }
  if (push >= 0) {
    const [host = "", ...path] = track.image.split("/");
    const phase = phaseOf(run, push);
    stops.push({ name: host, text: phase === "dn" && tag ? tag : path.join("/"), phase });
  }
  for (const { step, index } of deploys) {
    const target = step.targets[0];
    if (!target) continue;
    const mark = markOf(state, target.workload);
    const image = targetImage(state, target);
    const name = (deploys.length === 1 && track.name) || (mark ? ENVIRONMENTS[mark].name : target.workload.namespace);
    stops.push({ name, text: image ? shortVersion(imageVersion(image)) : t("ยังไม่มี", "Not yet"), phase: phaseOf(run, index), mark });
  }
  return (
    <div className="rway" role="group" aria-label={t("เส้นทางของ image", "The way of the image")}>
      {stops.map(({ name, text, phase, mark }, index) => (
        <Stop key={index} cable={index > 0} phase={phase}>
          <b className={mark === undefined ? "rtn" : `rtm ${mark ? ENVIRONMENTS[mark].tape : "prod"}`}>{name}</b>
          <small className="mono">{text}</small>
        </Stop>
      ))}
    </div>
  );
}

function Stop({ cable, phase, children }: { cable: boolean; phase: Phase; children: React.ReactNode }) {
  return (
    <>
      {cable && <i className={`cbl ${phase}`} />}
      <span className={`rst ${phase}`}>{children}</span>
    </>
  );
}

/* Before a run */

function reasonText(reason: TagReason, other: string): string {
  return {
    fix: tr("แก้ไข", "Fix"),
    feature: tr("เพิ่มความสามารถ", "Feature"),
    major: tr("รุ่นหลัก", "Major"),
    date: tr("วันนี้", "Today"),
    same: tr(`เลขเดียวกับ ${other}`, `Same number as ${other}`),
  }[reason];
}

function StartBox(props: {
  app: ReleaseApp;
  track: Track;
  tag: string | null;
  ideas: TagIdea[];
  images: LocalImage[] | null;
  onImages: (images: LocalImage[]) => void;
  onTag: (tag: string) => void;
}) {
  const t = useText();
  const state = useStore();
  const { app, track, tag, ideas, images } = props;
  const [error, setError] = useState("");
  const [isStarting, setStarting] = useState(false);
  const [isReading, setReading] = useState(false);
  const [needsPassword, setNeedsPassword] = useState(false);
  const now = runningVersion(state, track);
  const target = lastTargets(track).at(-1);
  const problem = target && (state.rancherErrors[placeText(target.workload)] ?? state.rancherErrors[target.workload.rancherId]);
  const hasRancher = !target || trackTargets(track).every(({ workload }) => state.ranchers.some(({ id }) => id === workload.rancherId));
  const late = isLate(track.tagRule);
  const other = comparedWith(app, track)?.name ?? "";
  const isOdd = track.tagRule === "next" && now !== null && ideas.length < 2;
  const chips =
    track.tagRule === "pick"
      ? (images ?? []).map((image) => ({ tag: image.tag, detail: image.created }))
      : ideas.map((idea) => ({ tag: idea.tag, detail: reasonText(idea.reason, other) }));
  const choose = (value: string) => {
    props.onTag(value);
    setError("");
  };
  const start = async () => {
    const wanted = late ? null : (tag ?? "").trim();
    if (wanted !== null && !isTag(wanted)) return setError(t("ใส่ tag อย่างเดียว เช่น 1.8.2", "Enter only the tag, such as 1.8.2"));
    setStarting(true);
    setError("");
    try {
      await startRelease(track.id, wanted);
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    } finally {
      setStarting(false);
    }
  };
  const readImages = async (password: string | null = null) => {
    setReading(true);
    setNeedsPassword(false);
    await attempt(async () => {
      try {
        await readLocalImages(track.id, password, props.onImages);
      } catch (reason) {
        if (asAppError(reason).code !== "RELEASE_LOGIN_NEEDED") throw reason;
        setNeedsPassword(true);
      }
    });
    setReading(false);
  };
  const where = track.name;
  const canStart = hasRancher && !isStarting && (late || !!tag);
  return (
    <>
      <div className="rgo">
        {target && (
          <div className="rnow">
            <span className="mut">{t("รันอยู่ตอนนี้", "Running now")}</span>
            <b className="mono">{now ?? (problem ? t("ไม่รู้", "Unknown") : t("ยังไม่มี", "Not yet"))}</b>
          </div>
        )}
        {late ? (
          <p className="grow mut">
            {track.tagRule === "gitTag"
              ? t("ใช้ git tag ล่าสุด จะรู้หลังดึงโค้ด", "Uses the latest git tag, known after the pull")
              : t("ใช้รหัส commit จะรู้หลังดึงโค้ด", "Uses the commit, known after the pull")}
          </p>
        ) : (
          <div className="grow col" style={{ gap: 8, minWidth: 250 }}>
            <label className="rnew">
              <span className="mut">{t("เวอร์ชันใหม่", "New version")}</span>
              <input
                className="inp mono"
                spellCheck={false}
                autoComplete="off"
                value={tag ?? ""}
                aria-label={t("tag ของเวอร์ชันใหม่", "Tag of the new version")}
                onChange={(event) => choose(event.target.value)}
                onKeyDown={(event) => {
                  if (event.key === "Enter" && !event.nativeEvent.isComposing && canStart) void start();
                }}
              />
            </label>
            <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
              {chips.map((chip) => (
                <button
                  key={chip.tag}
                  className={`chip tagc ${chip.tag === tag ? "on" : ""}`}
                  aria-pressed={chip.tag === tag}
                  onClick={() => choose(chip.tag)}
                >
                  <b className="mono" style={{ fontWeight: 600 }}>{chip.tag}</b>
                  <span className="mut">{chip.detail}</span>
                </button>
              ))}
              {track.tagRule === "pick" && (
                <button className="btn" disabled={isReading} onClick={() => void readImages()}>
                  {isReading ? t("กำลังอ่าน", "Reading") : t("ดู image ในเครื่อง build", "Show the images on the build machine")}
                </button>
              )}
            </div>
            {needsPassword && (
              <PasswordForm
                label={t(`รหัสสำหรับทำงานเป็น ${app.runAs?.user ?? ""} บน ${serverName(app.serverId)}`, `Password to work as ${app.runAs?.user ?? ""} on ${serverName(app.serverId)}`)}
                onPassword={(password) => void readImages(password)}
              />
            )}
            {images?.length === 0 && (
              <p className="mut">{t(`ไม่มี image ชื่อ ${track.image} ในเครื่อง build`, `The build machine has no image named ${track.image}`)}</p>
            )}
          </div>
        )}
        <div className="col" style={{ gap: 7, alignItems: "stretch" }}>
          <button className="btn pri" style={{ height: 42, padding: "0 22px" }} disabled={!canStart} onClick={() => void start()}>
            <Play size={16} />
            {late
              ? t("เริ่มออกเวอร์ชัน", "Start the release")
              : t(`เริ่มออก ${tag || "…"}${where && ` ไป ${where}`}`, `Release ${tag || "…"}${where && ` to ${where}`}`)}
          </button>
        </div>
      </div>
      {error && <p className="err" role="alert" style={{ marginTop: -10 }}>{error}</p>}
      {isOdd && !tag && (
        <p className="y" style={{ marginTop: -10 }}>
          {t(`อ่านรูปแบบของ ${now} ไม่ออก ใส่ tag ใหม่เอง`, `The format of ${now} is not recognised. Type the new tag.`)}
        </p>
      )}
      {(!hasRancher || problem) && (
        <p className="row y">
          {hasRancher && problem ? errorText(problem) : t("ยังไม่ได้เชื่อมต่อ Rancher", "Rancher is not connected")}
          <button className="btn" onClick={() => set({ screen: "rancher" })}>
            {t("ไปที่ Rancher", "Go to Rancher")}
          </button>
        </p>
      )}
    </>
  );
}

/* During and after a run */

const versionsOf = (images: string[]) => [...new Set(images.map((image) => shortVersion(imageVersion(image))))].join(", ");

function RunSummary({ track, run }: { track: Track; run: ReleaseRun }) {
  const t = useText();
  const now = useStore((all) => runningVersion(all, track)) ?? "";
  const [isChecking, setChecking] = useState(false);
  const { state, changes, isGoingBack } = run;
  const tag = run.tag ?? "";
  const step = track.steps[run.step];
  const at = step ? stepName("name" in step ? step : { kind: step.kind }, t) : "";
  const title = {
    running: t(`กำลังออก ${tag}`, `Releasing ${tag}`),
    deploying: t(`กำลังเปลี่ยนเป็น ${tag}`, `Changing to ${tag}`),
    waiting: t("รอคุณกดไปต่อ", "Waiting for you"),
    watching: t(`${tag} ขึ้นแล้ว กำลังเฝ้าดู`, `${tag} is up and being watched`),
    unwell: t(`${tag} ขึ้นแล้ว แต่ pod ล้ม`, `${tag} is up, but a pod keeps falling over`),
    moved: t("หยุดไว้ก่อนเปลี่ยน Rancher", "Stopped before changing Rancher"),
    failed: isGoingBack ? t("ย้อนกลับไม่สำเร็จ", "Going back did not work out") : t(`หยุดอยู่ที่ ${at}`, `Stopped at: ${at}`),
    stopped: changes.length ? t("หยุดแล้ว", "Stopped") : t("หยุดแล้ว Rancher ยังไม่ถูกเปลี่ยน", "Stopped. Nothing has changed in Rancher"),
    done: t(`ออก ${tag} ครบแล้ว`, `${tag} is out`),
    goingBack: t("กำลังย้อนกลับ", "Going back"),
    wentBack: t(`กลับมาใช้ ${now} แล้ว`, `Back on ${now}`),
  }[state];
  const isAsking = run.question !== null;
  const look = { running: "", deploying: "", goingBack: "", wentBack: "", stopped: "", watching: "", unwell: "fail", waiting: "ask", moved: "moved", failed: "fail", done: "done" }[state];
  const canGoBack = changes.length > 0 && !["deploying", "goingBack", "wentBack", "running"].includes(state);
  const versions = versionsOf(changes.map(({ from }) => from));
  const goBack = async () => {
    setChecking(true);
    await askToGoBack(track.id, { kind: "beforeRun" });
    setChecking(false);
  };
  return (
    <div className={`rsum ${isAsking ? "ask" : look}`} role="status">
      <h2 className="grow">{isAsking ? t("รอคุณตอบ", "Waiting for your answer") : title}</h2>
      {state === "done" && <WatchedNote run={run} />}
      {state === "running" && (
        <button className="btn" onClick={() => stopRelease(track.id)}>
          <Square size={14} />
          {t("หยุด", "Stop")}
        </button>
      )}
      {state === "stopped" && !isGoingBack && (
        <button className="btn pri" onClick={() => void attempt(() => retryRelease(track.id))}>
          {t("ทำต่อจากขั้นนี้", "Carry on from here")}
        </button>
      )}
      {canGoBack && (
        <button className={`btn ${state === "failed" || state === "unwell" ? "pri" : ""}`} disabled={isChecking} onClick={() => void goBack()}>
          {t(`กลับไป ${versions}`, `Go back to ${versions}`)}
        </button>
      )}
      {!isLive(state) && (
        <button className="btn" onClick={() => void closeRelease(track.id)}>
          {t("ปิดรอบนี้", "Close this run")}
        </button>
      )}
    </div>
  );
}

/** How the new pods did. Says nothing when nobody looked. */
function WatchedNote({ run }: { run: ReleaseRun }) {
  const t = useText();
  const results = run.steps.flatMap(({ watched }) => watched ?? []);
  const times = results.reduce((sum, result) => sum + (result.kind === "restarted" ? result.times : 0), 0);
  if (times) return <span className="y">{t(`pod เริ่มใหม่ ${times} ครั้ง`, `Pods restarted ${times === 1 ? "once" : `${times} times`}`)}</span>;
  if (!results.length) return null;
  if (results.some(({ kind }) => kind === "unfinished")) return <span className="mut">{t("เฝ้าดูไม่ครบเวลา", "Not watched to the end")}</span>;
  return <span className="mut">{t("ทุก pod ปกติ", "Every pod is healthy")}</span>;
}

function duration(ms: number): string {
  const seconds = Math.max(1, Math.round(ms / 1000));
  if (seconds < 60) return tr(`${seconds} วินาที`, `${seconds}s`);
  return tr(`${Math.floor(seconds / 60)} นาที ${seconds % 60} วินาที`, `${Math.floor(seconds / 60)}m ${seconds % 60}s`);
}

const LEDS: Record<Phase, string> = { wt: "", dn: "ready", nw: "busy", st: "ask", bd: "fail" };

interface StepsProps {
  app: ReleaseApp;
  track: Track;
  run: ReleaseRun | undefined;
  tag: string | null;
}

function Steps(props: StepsProps) {
  const [open, setOpen] = useState<number | null>(null);
  const { track, run } = props;
  // Going back to an older release only changes Rancher. The last row tells when that fails.
  const isUnused = (step: Step, index: number) =>
    run?.isGoingBack && step.kind !== "deploy" && phaseOf(run, index) === "wt" && index < track.steps.length - 1;
  return (
    <ol className="rsl">
      {track.steps.map((step, index) =>
        isUnused(step, index) ? null : (
          <StepRow key={index} {...props} step={step} index={index} isOpen={open === index} onOpen={(isOpen) => setOpen(isOpen ? index : null)} />
        ),
      )}
    </ol>
  );
}

function StepRow(props: StepsProps & { step: Step; index: number; isOpen: boolean; onOpen: (isOpen: boolean) => void }) {
  const t = useText();
  const state = useStore();
  const { app, track, run, tag, step, index } = props;
  const phase = phaseOf(run, index);
  const result = run?.steps[index];
  const isCurrent = run !== undefined && index === run.step && run.state !== "done" && run.state !== "wentBack";
  const isStopped = run?.state === "stopped";
  const isDeploy = step.kind === "deploy";
  const isCommandFailure = run?.state === "failed" && run.error?.code === "RELEASE_COMMAND_FAILED";
  // Pods or a question take the place of the output once an image has been made.
  const isOver = isDeploy && run?.state !== "running" && !isCommandFailure;
  const isAuto = isCurrent && !isStopped;
  const isShown = isAuto ? !isOver : props.isOpen;
  const hasOutput = (result?.outputBytes ?? 0) > 0;
  const marks = isDeploy ? [...new Set(step.targets.map(({ workload }) => markOf(state, workload)))] : [];
  const server = "serverId" in step && step.serverId ? serverName(step.serverId) : "";
  const late = isLate(track.tagRule) ? "‹tag›" : "…";
  const row = useRef<HTMLLIElement>(null);
  let detail = stepCommand(track, index, builtTag(run, tag) || late, run?.code?.commit ?? "‹commit›");
  if (isDeploy) detail = step.targets.map(targetName).join(", ");
  else if (step.kind === "ask") detail = step.message;
  let when = result?.tookMs != null ? duration(result.tookMs) : "";
  if (isCurrent && run.question) when = t("รอคุณ", "Needs you");
  else if (isCurrent && (run.state === "running" || run.state === "deploying")) when = t("กำลังทำ", "Running");
  else if (isCurrent && isStopped) when = t("หยุดไว้", "Stopped");
  const own = imageAt(track, index);
  const code = step.kind === "pull" ? run?.code : null;
  const rollouts = isDeploy && run && (isCurrent || props.isOpen || run.isGoingBack) ? ownRollouts(state, run, step) : [];
  // A question or a failure further down would go unnoticed.
  useEffect(() => {
    if (isCurrent) row.current?.scrollIntoView({ block: "nearest" });
  }, [isCurrent, run?.state, run?.question?.id, rollouts.length]);
  return (
    <li ref={row} className={`rs ${phase}`} aria-current={isCurrent ? "step" : undefined}>
      <i className={`led ${isStopped && isCurrent ? "" : LEDS[phase]}`} />
      <div className="rsb">
        <div className="row" style={{ gap: 10, minHeight: 22 }}>
          <b>{stepName("name" in step ? step : { kind: step.kind }, t)}</b>
          {marks.map((mark) => (
            <MarkTape key={mark ?? "none"} mark={mark} />
          ))}
          {server && (
            <span className="mut">
              {t("บน", "on")} {server}
            </span>
          )}
          <span className="grow" />
          <span className="mut" style={{ whiteSpace: "nowrap" }}>{when}</span>
          {!isAuto && (hasOutput || (isDeploy && phase === "dn" && run)) && (
            <button className="lnk mut" aria-expanded={props.isOpen} onClick={() => props.onOpen(!props.isOpen)}>
              {t("ดูผล", "Output")}
            </button>
          )}
        </div>
        <div className="mono mut cut" style={{ fontSize: 12.5 }} title={detail}>{detail}</div>
        {isDeploy && changesImage(track, index) && step.image && (
          <div style={{ fontSize: 12.5, overflowWrap: "anywhere" }}>
            {step.image.how === "copy" ? t(`คัดลอก image เดิมเป็น ${own}`, `Copies the same image to ${own}`) : t(`Build ใหม่เป็น ${own}`, `Builds again as ${own}`)}
          </div>
        )}
        {code && <CodeNotes code={code} hasComparison={run?.state !== "done" && !run?.isGoingBack} />}
        {isShown && hasOutput && run && result && (
          <Output key={result.startedAt} runId={run.id} step={index} bytes={result.outputBytes} />
        )}
        {isCurrent &&
          run.state === "running" &&
          (run.question ? (
            <LoginBox key={run.question.id} run={run} question={run.question} />
          ) : (
            // The output beside it has the same time in its key.
            <TypeAnswer key={`type ${result?.startedAt}`} run={run} />
          ))}
        {rollouts.map((rollout) => (
          <div key={keyText(rollout.workload)} className="rrl">
            <span className="mut">
              {rollout.workload.namespace} / {rollout.workload.name}
            </span>
            <RolloutPods rollout={rollout} />
          </div>
        ))}
        {isCurrent && isDeploy && (run.state === "waiting" || run.state === "moved") && <AskBox app={app} track={track} run={run} step={step} />}
        {isCurrent && step.kind === "ask" && run.state === "waiting" && (
          <div className="row" style={{ paddingTop: 6 }}>
            <button className="btn pri" onClick={() => proceedRelease(run)}>
              {t("ไปต่อ", "Continue")}
            </button>
            <StopHere trackId={track.id} />
          </div>
        )}
        {isCurrent && isDeploy && run.watch && <WatchBox run={run} watch={run.watch} />}
        {isCurrent && isDeploy && run.state === "unwell" && (
          <div className="col" style={{ gap: 10 }}>
            {run.fallen && <FallenPodBox key={run.fallen.pod} run={run} pod={run.fallen} />}
            <div className="row">
              <button className="btn" onClick={() => goOnRelease(track.id)}>
                {t("เฝ้าดูต่อ", "Keep watching")}
              </button>
            </div>
          </div>
        )}
        {isCurrent && run.state === "failed" && !run.isGoingBack && <Failure {...props} run={run} />}
        {isCurrent && run.state === "failed" && !run.isGoingBack && run.fallen && <FallenPodBox key={run.fallen.pod} run={run} pod={run.fallen} />}
        {run?.isGoingBack && run.state === "failed" && index === Math.min(run.step, track.steps.length - 1) && (
          <p role="alert">{goingBackProblem(state, run)}</p>
        )}
      </div>
    </li>
  );
}

function StopHere({ trackId }: { trackId: string }) {
  const t = useText();
  return (
    <button className="btn" onClick={() => stopRelease(trackId)}>
      {t("หยุดไว้ก่อน", "Stop here")}
    </button>
  );
}

/** The pods of what this run changed or takes back, unless someone has changed them again since. */
function ownRollouts(state: State, run: ReleaseRun, step: Extract<Step, { kind: "deploy" }>) {
  const keys = new Set(step.targets.map(({ workload }) => keyText(workload)));
  return (run.isGoingBack ? run.planned : run.changes).flatMap(({ target, to }) => {
    const key = keyText(target.workload);
    const rollout = keys.has(key) ? state.rollouts[key] : undefined;
    return rollout && rollout.to === to ? [rollout] : [];
  });
}

function failedRollout(state: State, run: ReleaseRun) {
  return run.changes.map(({ target }) => state.rollouts[keyText(target.workload)]).find((rollout) => rollout?.state === "failed");
}

function goingBackProblem(state: State, run: ReleaseRun): string {
  const rollout = failedRollout(state, run);
  return rollout ? rolloutProblem(rollout) : run.error ? errorText(run.error) : "";
}

/* What a step says */

function Commits({ commits }: { commits: Commit[] }) {
  return commits.map(({ id, subject }) => (
    <div key={id} className="row" style={{ fontSize: 12.5 }}>
      <span className="mono mut">{id.slice(0, 7)}</span>
      <span className="cut">{subject}</span>
    </div>
  ));
}

function comparisonText(comparison: NonNullable<Code["comparison"]>): string {
  const { with: name, result } = comparison;
  const version = comparison.version ? ` (${comparison.version})` : "";
  switch (result) {
    case "same":
      return tr(`commit เดียวกับที่รันบน ${name}${version}`, `The same commit that runs on ${name}${version}`);
    case "different":
      return tr(`โค้ดไม่ตรงกับที่รันบน ${name}${version}`, `Not the same code that runs on ${name}${version}`);
    case "unknown":
      return tr(
        `ไม่รู้ว่า ${name} รัน commit ไหนอยู่ เพราะ ${comparison.version ?? "เวอร์ชันนั้น"} ไม่ได้ออกจากโปรแกรมนี้`,
        `The commit running on ${name} is unknown, because ${comparison.version ?? "that version"} was not released from this app`,
      );
  }
}

const MATCH_LOOK = { same: "ok", different: "y", unknown: "" };

function CodeNotes({ code, hasComparison }: { code: Code; hasComparison: boolean }) {
  const t = useText();
  const { commits, comparison } = code;
  return (
    <>
      <Commits commits={commits} />
      {hasComparison && comparison && (
        <div className="rcm" role="note">
          <b className={MATCH_LOOK[comparison.result]}>{comparisonText(comparison)}</b>
          {comparison.ahead.length > 0 && (
            <>
              <span className="mut">{t(`ยังไม่เคยขึ้น ${comparison.with}`, `Not on ${comparison.with} yet`)}</span>
              <Commits commits={comparison.ahead} />
            </>
          )}
          {comparison.behind.length > 0 && (
            <>
              <span className="mut">
                {t(`อยู่บน ${comparison.with} แต่ไม่อยู่ในรอบนี้`, `On ${comparison.with} but not in this release`)}
              </span>
              <Commits commits={comparison.behind} />
            </>
          )}
        </div>
      )}
    </>
  );
}

/** Enough to see what went wrong. A build can print far more than a page can hold. */
const MOST_TEXT = 200_000;

function Output({ runId, step, bytes }: { runId: string; step: number; bytes: number }) {
  const t = useText();
  const [text, setText] = useState("");
  const box = useRef<HTMLDivElement>(null);
  const isAtEnd = useRef(true);
  const reader = useRef({ at: 0, wanted: 0, isBusy: false, isGone: false });
  useEffect(() => {
    const mine = reader.current;
    mine.isGone = false;
    return () => {
      mine.isGone = true;
    };
  }, []);
  useEffect(() => {
    const mine = reader.current;
    mine.wanted = bytes;
    if (mine.isBusy) return;
    mine.isBusy = true;
    const read = async () => {
      while (!mine.isGone && mine.at < mine.wanted) {
        const piece = await ipc.releaseOutput(runId, step, mine.at);
        if (piece.to <= mine.at) break;
        mine.at = piece.to;
        setText((before) => (before + piece.text).slice(-MOST_TEXT));
      }
    };
    // The run may have ended and been closed meanwhile.
    void read()
      .catch(() => {})
      .finally(() => {
        mine.isBusy = false;
      });
  }, [runId, step, bytes]);
  useLayoutEffect(() => {
    if (box.current && isAtEnd.current) box.current.scrollTop = box.current.scrollHeight;
  }, [text]);
  return (
    <div
      ref={box}
      className="scr mono rout"
      tabIndex={0}
      role="log"
      aria-label={t("ผลของขั้นนี้", "Output of this step")}
      onScroll={({ currentTarget: { scrollHeight, scrollTop, clientHeight } }) => {
        isAtEnd.current = scrollHeight - scrollTop - clientHeight < 24;
      }}
    >
      {plainOutput(text).join("\n")}
    </div>
  );
}

/* The question before Rancher changes */

function AskBox({ app, track, run, step }: { app: ReleaseApp; track: Track; run: ReleaseRun; step: Extract<Step, { kind: "deploy" }> }) {
  const t = useText();
  const state = useStore();
  const tag = run.tag ?? "";
  const { planned } = run;
  const isMoved = run.state === "moved";
  const marks = step.targets.map(({ workload }) => markOf(state, workload));
  const isProd = marks.some(isProduction);
  const mark = marks[0] ?? "production";
  const own = imageAt(track, run.step);
  const from = versionsOf(planned.map((change) => change.from));
  const where = track.name || ENVIRONMENTS[mark].name;
  // Several environments may be Production, so the name says which one.
  const label = track.name && track.name !== "Production" ? trackLabel(app, track) : app.name;
  const owners = planned.flatMap(({ target }) => findWorkload(state, target.workload)?.owner ?? []);
  const comparison = run.code?.comparison;
  let title = t(`พร้อม deploy ไป ${where}`, `Ready to deploy to ${where}`);
  if (isMoved) title = t(`มีคน deploy ${from} ไปแล้วระหว่างที่คุณ build`, `Someone deployed ${from} while you were building`);
  else if (isProd && marks.some((one) => one === null)) title = t(`เปลี่ยน ${label} เป็น ${tag}`, `Change ${label} to ${tag}`);
  else if (isProd) title = t(`เปลี่ยน ${label} บน Production เป็น ${tag}`, `Change ${label} on Production to ${tag}`);
  return (
    <div className={`rask ${isProd ? "prod" : ENVIRONMENTS[mark].tape}`} role="group" aria-label={title}>
      <h2>{title}</h2>
      {isMoved ? (
        <p>
          {t(
            "ตอนเริ่ม Rancher ใช้เวอร์ชันอื่นอยู่ คุยกับทีมก่อนว่าของใหม่รวมงานนั้นแล้วหรือยัง ถ้าไปต่อ งานของเขาจะถูกแทนที่",
            "Rancher ran another version when you started. Check with your team that your version includes their change. If you continue, theirs is replaced.",
          )}
        </p>
      ) : (
        isProd && (
          <p>
            {t(
              "image อยู่ใน registry แล้ว ผู้ใช้จะได้เวอร์ชันใหม่ทีละ pod",
              "The image is in the registry. Users move to the new version one pod at a time.",
            )}
            {marks.some((one) => one === null) &&
              t(
                " ยังไม่มีใครระบุว่า namespace นี้เป็นสภาพแวดล้อมไหน จึงถามเหมือน Production",
                " Nobody has marked this namespace’s environment, so it is treated as Production.",
              )}
          </p>
        )
      )}
      {planned.map((change) => (
        <PlannedChange key={targetName(change.target)} change={change} />
      ))}
      <div className="col" style={{ gap: 3 }}>
        <span className="mono" style={{ fontSize: 12.5, overflowWrap: "anywhere" }}>
          {own}:{tag}
        </span>
        {comparison ? (
          <span className={MATCH_LOOK[comparison.result]}>{comparisonText(comparison)}</span>
        ) : (
          step.image && (
            <span className={step.image.how === "build" ? "y" : ""}>
              {step.image.how === "copy"
                ? t("image ตัวเดียวกับขั้นก่อนหน้า แค่คัดลอกไปอีกชื่อ", "The same image as the step before, copied to another name")
                : t(
                    "build ใหม่สำหรับขั้นนี้ จึงไม่ใช่ image ตัวเดียวกับที่ทดสอบในขั้นก่อนหน้า",
                    "Built again for this step, so it is not the same image that was tested before",
                  )}
            </span>
          )
        )}
      </div>
      {!isHeld(state, track.id) && <ConfigNotes app={app} track={track} targets={step.targets} />}
      {owners.length > 0 && (
        <p className="y">
          {t(
            `${owners[0]} ดูแล workload นี้อยู่ การ deploy ครั้งถัดไปจาก ${owners[0]} อาจเปลี่ยนกลับ`,
            `${owners[0]} manages this workload. Its next deploy may undo this.`,
          )}
        </p>
      )}
      <div className="row" style={{ flexWrap: "wrap" }}>
        {isHeld(state, track.id) ? (
          <button className="btn" onClick={openRound}>
            {t("รอบออกหลาย app จะถามรวมครั้งเดียว", "The group release asks once for all of them")}
          </button>
        ) : (
          <button className={`btn ${isMoved ? "bad" : "pri"}`} onClick={() => proceedRelease(run)}>
            {isMoved ? t(`แทนที่ด้วย ${tag}`, `Replace it with ${tag}`) : t(`เปลี่ยนเป็น ${tag}`, `Change to ${tag}`)}
          </button>
        )}
        <StopHere trackId={track.id} />
      </div>
    </div>
  );
}

export function PlannedChange({ change: { target, from, to } }: { change: Change }) {
  const t = useText();
  const pods = useStore((state) => findWorkload(state, target.workload)?.desired);
  const [old, next] = [splitImage(from), splitImage(to)];
  const isSameName = old.name === next.name;
  return (
    <>
      <div className="rrw">
        <span style={{ whiteSpace: "normal", overflowWrap: "anywhere" }}>
          {target.workload.namespace} / <b>{target.workload.name}</b>
          {target.container && ` (${target.container})`}
        </span>
        <span className="mono">{shortVersion(old.version)}</span>
        <i className="cbl nw" />
        <b className="mono">{shortVersion(next.version)}</b>
        <span className="mut">{pods !== undefined && t(`${pods} pod`, pods === 1 ? "1 pod" : `${pods} pods`)}</span>
      </div>
      {!isSameName && (
        <p className="y" style={{ overflowWrap: "anywhere" }}>
          {t(`ตอนนี้ใช้ image อื่นอยู่: ${from}`, `It runs a different image now: ${from}`)}
        </p>
      )}
    </>
  );
}

/* When a step didn't work out */

function Failure(props: StepsProps & { run: ReleaseRun; step: Step }) {
  const t = useText();
  const state = useStore();
  const { app, track, run, step } = props;
  const [isTrying, setTrying] = useState(false);
  const code = run.error?.code;
  const serverId = ("serverId" in step && step.serverId) || app.serverId;
  const server = serverName(serverId);
  const rollout = failedRollout(state, run);
  const untouched = run.changes.length ? "" : t(" Rancher ยังไม่ถูกเปลี่ยน", " Nothing has changed in Rancher.");
  const tries = async (change: Parameters<typeof retryRelease>[1]) => {
    setTrying(true);
    await attempt(() => retryRelease(track.id, change));
    setTrying(false);
  };
  const exit = run.error?.details?.kind === "exitCode" ? run.error.details.code : null;
  let text = run.error ? errorText(run.error) : "";
  if (code === "RELEASE_DIRTY") {
    text = t(
      `${track.folder} มีไฟล์ที่แก้ค้างอยู่ จึงหยุดก่อน โปรแกรมไม่ทิ้งงานของใคร เก็บหรือ commit ไฟล์เหล่านี้ในเครื่อง ${server} แล้วลองอีกครั้ง`,
      `${track.folder} has unsaved work, so this stopped. The app never discards anyone’s changes. Commit or stash the files on ${server}, then try again.`,
    );
  } else if (code === "RELEASE_TAG_EXISTS") {
    text = t(
      `${run.tag} มีอยู่ใน registry แล้ว ใช้ tag อื่นเพื่อไม่ให้ทับของเดิม`,
      `${run.tag} already exists in the registry. Use another tag so it is not overwritten.`,
    );
  } else if (code === "RELEASE_UNCHECKED") {
    text = t(
      `ถาม registry ไม่ได้ว่ามี ${run.tag} อยู่แล้วหรือไม่ ถ้ามี การส่งขึ้นไปอาจทับของเดิม ตรวจใน registry ก่อน แล้วค่อยทำต่อ`,
      `The registry could not be asked whether ${run.tag} is already there. If it is, a push may replace it. Check the registry before you carry on.`,
    );
  } else if (code === "RELEASE_IMAGE_MISSING") {
    const image = `${imageAt(track, run.step)}:${run.tag}`;
    text = t(`ไม่พบ ${image} ใน registry`, `${image} is not in the registry.`) + untouched;
  } else if (code === "RELEASE_COMMAND_FAILED" && exit === 96) {
    text = t(`ไม่พบโฟลเดอร์ ${track.folder} ในเครื่อง ${server}`, `There is no folder ${track.folder} on ${server}.`) + untouched;
  } else if (code === "RELEASE_COMMAND_FAILED") {
    const how = exit === null ? "" : ` (exit ${exit})`;
    text =
      t(
        `คำสั่งจบด้วยข้อผิดพลาด${how} แก้แล้วเริ่มต่อจากขั้นนี้ได้`,
        `The command failed${how}. Fix it and carry on from this step.`,
      ) + untouched;
  } else if (code === "RELEASE_SWITCH_FAILED") {
    const user = app.runAs?.user ?? "";
    text =
      t(`เข้าเป็น ${user} บน ${server} ไม่ได้`, `Could not become ${user} on ${server}.`) + (run.error?.message ? ` (${run.error.message})` : "") + untouched;
  } else if (code === "RELEASE_ROLLOUT_FAILED" && rollout) text = rolloutProblem(rollout);
  const isTaken = code === "RELEASE_TAG_EXISTS";
  const canUseExisting = isTaken && (step.kind === "push" || step.kind === "deploy");
  // Going back is what helps when the new version doesn't start.
  const isMain = !(code === "RELEASE_ROLLOUT_FAILED" || code === "RELEASE_UNCHECKED");
  return (
    <div className="col" style={{ gap: 10, paddingTop: 6 }} role="alert">
      <p style={{ overflowWrap: "anywhere" }}>{text}</p>
      {isTaken && run.changes.length === 0 && <OtherTag {...props} isTrying={isTrying} onTag={(tag) => void tries({ tag })} />}
      <div className="row" style={{ flexWrap: "wrap" }}>
        {code === "RELEASE_UNCHECKED" && (
          <button className="btn pri" disabled={isTrying} onClick={() => void tries({ unchecked: true })}>
            {t("ตรวจเองแล้ว ทำต่อ", "I have checked, carry on")}
          </button>
        )}
        {canUseExisting && (
          <button className="btn" disabled={isTrying} onClick={() => void tries({ useExisting: true })}>
            {t("ใช้ image ที่อยู่ใน registry แล้ว", "Use the image that is already there")}
          </button>
        )}
        {!isTaken && (
          <button className={`btn ${isMain ? "pri" : ""}`} disabled={isTrying} onClick={() => void tries({})}>
            {t("ลองอีกครั้งจากขั้นนี้", "Try again from here")}
          </button>
        )}
        {(code === "RELEASE_DIRTY" || code === "RELEASE_SWITCH_FAILED" || exit !== null) && serverId && (
          <button className="btn" onClick={() => openServer(serverId)}>
            <SquareTerminal size={15} />
            {t(`เปิดเทอร์มินัลที่ ${server}`, `Open a terminal on ${server}`)}
          </button>
        )}
        {rollout && (
          <button className="btn" onClick={() => showWorkload(rollout.workload)}>
            {t("ดู log ของ pod", "See the pod log")}
          </button>
        )}
      </div>
    </div>
  );
}

function OtherTag({ track, run, isTrying, onTag }: StepsProps & { run: ReleaseRun; isTrying: boolean; onTag: (tag: string) => void }) {
  const t = useText();
  const [typed, setTyped] = useState<string | null>(null);
  const [error, setError] = useState("");
  const ideas = useTagIdeas(track.id, run.tag, null);
  const value = typed ?? ideas.find(({ tag }) => tag !== run.tag)?.tag ?? "";
  return (
    <>
      <form
        className="row"
        onSubmit={(event) => {
          event.preventDefault();
          const tag = value.trim();
          if (!isTag(tag)) return setError(t("ใส่ tag อย่างเดียว เช่น 1.8.2", "Enter only the tag, such as 1.8.2"));
          onTag(tag);
        }}
      >
        <input
          className="inp mono"
          style={{ width: 180 }}
          spellCheck={false}
          value={value}
          aria-label={t("tag ใหม่", "New tag")}
          onChange={(event) => {
            setTyped(event.target.value);
            setError("");
          }}
        />
        <button className="btn pri" disabled={isTrying}>
          {t("ใช้ tag นี้แล้วทำต่อ", "Use this tag and carry on")}
        </button>
      </form>
      {error && <p className="err">{error}</p>}
    </>
  );
}

/* Past releases */

function History({ track, run }: { track: Track; run: ReleaseRun | undefined }) {
  const t = useText();
  const state = useStore();
  const [checking, setChecking] = useState<string | null>(null);
  const [gone, setGone] = useState<string[]>([]);
  const history = state.releaseHistory[track.id] ?? [];
  if (!history.length) return null;
  const image = runningImage(state, track);
  const now = history.find(({ changes }) => changes.some(({ to }) => to === image));
  const goBack = async ({ id }: Release) => {
    setChecking(id);
    if (await askToGoBack(track.id, { kind: "release", id })) setGone((before) => [...before, id]);
    setChecking(null);
  };
  const resultOf = (release: Release) => {
    if (release === now) return t("ใช้อยู่", "Running now");
    if (gone.includes(release.id)) return t("ไม่อยู่ใน registry แล้ว", "Gone from the registry");
    return {
      released: t("สำเร็จ", "Released"),
      rolledBack: t("ย้อนกลับแล้ว", "Rolled back"),
      partial: t("ไปไม่ครบ", "Did not finish"),
    }[release.outcome];
  };
  return (
    <div className="col" style={{ gap: 4 }}>
      <h2>{t("เวอร์ชันที่เคยออก", "Past releases")}</h2>
      <table className="tb" style={{ minWidth: 0 }}>
        <tbody>
          {history.map((release) => {
            const canGoBack =
              release !== now &&
              release.outcome === "released" &&
              !gone.includes(release.id) &&
              !isLive(run?.state) &&
              canReturnTo(release, track);
            return (
              <tr key={release.id}>
                <th scope="row" className="mono" style={{ width: "20%", fontWeight: 600 }}>{release.tag}</th>
                <td className="mono mut" style={{ width: "16%" }}>{release.commit?.slice(0, 7)}</td>
                <td className="mut" style={{ width: "18%" }}>{formatDate(release.releasedAt, state.settings.appearance.language)}</td>
                <td className={release === now ? "ok" : "mut"}>{resultOf(release)}</td>
                <td style={{ width: 112, textAlign: "right" }}>
                  {checking === release.id && <span className="mut" role="status">{t("กำลังตรวจ", "Checking")}</span>}
                  {canGoBack && checking !== release.id && (
                    <button
                      className="btn"
                      style={{ height: 28, padding: "0 10px" }}
                      disabled={checking !== null}
                      aria-label={t(`ย้อนกลับไป ${release.tag}`, `Go back to ${release.tag}`)}
                      onClick={() => void goBack(release)}
                    >
                      {t("ย้อนกลับ", "Go back")}
                    </button>
                  )}
                </td>
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}
