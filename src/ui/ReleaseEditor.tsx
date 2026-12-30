import { ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Download, Plus, ShieldCheck, Trash2, X } from "lucide-react";
import { useEffect, useRef } from "react";
import type { DeployTarget } from "../ipc/bindings/DeployTarget";
import type { TagRule } from "../ipc/bindings/TagRule";
import { ENVIRONMENTS } from "../lib/format";
import { containerOf, imageVersion, keyText, shortVersion, splitImage, targetName } from "../lib/images";
import {
  addEnvironment,
  changesImage,
  changeTrack,
  DOCKER_BUILD,
  imageAt,
  imageCommands,
  lastTargets,
  moved,
  moveEnvironment,
  removeEnvironment,
  stepCommand,
  stepHint,
  stepName,
  TAG_RULES,
  type DraftDeploy,
  type DraftStep,
  type DraftTrack,
  type ReleaseDraft,
  usualWatch,
  WATCH_CHOICES,
} from "../lib/release";
import { clusterName, findWorkload, isProduction, markOf } from "../state/rancher";
import { deleteSetup, exportSetup, saveDraft } from "../state/release";
import { get, set, tr, useStore, useText, type State } from "../state/store";
import { IconButton, ServerOptions } from "./parts";
import { RunAsFields, SavedLogins } from "./ReleaseLogin";
import { MarkTape } from "./Rollout";

const setDraft = (releaseDraft: ReleaseDraft) => set({ releaseDraft });

function changeOpen(change: Partial<DraftTrack>): void {
  const draft = get().releaseDraft;
  if (draft) setDraft(changeTrack(draft, change));
}

/** Of the place a release ends up. `undefined` when it has none yet. */
function endMark(state: State, track: { steps: DraftStep[] }) {
  const target = lastTargets(track).at(-1);
  return target && markOf(state, target.workload);
}

const exampleTag = (rule: TagRule) => ({ date: "2026.12.29", commit: "a41f9c2", gitTag: "v1.8.2", next: "1.8.2", pick: "1.8.2", typed: "1.8.2" })[rule];

function ruleName(rule: TagRule): string {
  return {
    next: tr("เลขถัดไป เช่น 1.8.2", "Next number, such as 1.8.2"),
    date: tr("วันที่ เช่น 2026.12.29", "Date, such as 2026.12.29"),
    commit: tr("รหัส commit เช่น a41f9c2", "Commit, such as a41f9c2"),
    gitTag: tr("git tag ล่าสุด เช่น v1.8.2", "Latest git tag, such as v1.8.2"),
    pick: tr("เลือกจาก image ที่มีในเครื่อง build", "Pick an image already on the build machine"),
    typed: tr("พิมพ์เองทุกครั้ง", "Type it every time"),
  }[rule];
}

export function ReleaseEditor({ draft }: { draft: ReleaseDraft }) {
  const t = useText();
  const app = useStore((state) => state.releaseApps.find(({ id }) => id === draft.id));
  const track = draft.tracks[draft.at]!;
  const { steps } = track;
  const move = (index: number, by: -1 | 1) => {
    const next = changeTrack(draft, { steps: moved(steps, index, by) });
    setDraft({ ...next, openStep: draft.openStep === index ? index + by : null });
  };
  return (
    <>
      <div className="row" style={{ flexWrap: "wrap", gap: 10 }}>
        <h1 className="grow">{app ? t(`แก้ไข ${app.name}`, `Edit ${app.name}`) : t("ตั้งค่าการออกเวอร์ชันใหม่", "New release setup")}</h1>
        {app && (
          <>
            <button
              className="btn"
              title={t("บันทึกตามที่เคยบันทึกไว้ ไม่รวมที่กำลังแก้", "Saves the setup as last saved, without what you are editing")}
              onClick={() => void exportSetup(app)}
            >
              <Download size={15} />
              {t("บันทึกเป็นไฟล์ให้ทีม", "Save as a file for the team")}
            </button>
            <IconButton label={t("ลบชุดนี้", "Delete this setup")} onClick={() => deleteSetup(app)}>
              <Trash2 size={16} />
            </IconButton>
          </>
        )}
      </div>
      <div className="rfm">
        <label className="fld">
          {t("ชื่อ", "Name")}
          <input
            className="inp"
            placeholder="shop"
            maxLength={120}
            value={draft.name}
            onChange={(event) => setDraft({ ...draft, name: event.target.value, error: null })}
          />
        </label>
        <label className="fld">
          {t("เครื่อง build", "Build machine")}
          <select
            className="inp"
            value={draft.serverId ?? ""}
            onChange={(event) => setDraft({ ...draft, serverId: event.target.value || null, error: null })}
          >
            <option value="">{t("เลือกเซิร์ฟเวอร์", "Choose a server")}</option>
            <ServerOptions />
          </select>
        </label>
        <RunAsFields runAs={draft.runAs} onChange={(runAs) => setDraft({ ...draft, runAs, error: null })} />
      </div>
      {draft.runAs && (
        <p className="mut" style={{ marginTop: -8 }}>
          {t(
            "ทุกขั้นบนเครื่อง build ทำงานเป็น user นี้ ส่วน ~ ในโฟลเดอร์โค้ดยังหมายถึง home ของ user ที่ใช้เชื่อมต่อ",
            "Every step on the build machine runs as this user. In the code folder, ~ still means the home of the user that connects.",
          )}
        </p>
      )}
      <Environments draft={draft} />
      <div className="rfm">
        {draft.hasNames && <EnvironmentFields draft={draft} track={track} />}
        <label className="fld">
          {t("โฟลเดอร์โค้ด", "Code folder")}
          <input className="inp mono" placeholder="~/shop" spellCheck={false} value={track.folder} onChange={(event) => changeOpen({ folder: event.target.value })} />
        </label>
        <label className="fld">
          Branch
          <input className="inp mono" spellCheck={false} value={track.branch} onChange={(event) => changeOpen({ branch: event.target.value })} />
        </label>
        <label className="fld">
          Image
          <input
            className="inp mono"
            placeholder="registry.example.com/shop"
            spellCheck={false}
            value={track.image}
            onChange={(event) => changeOpen({ image: event.target.value })}
          />
        </label>
        <label className="fld">
          {t("tag ของเวอร์ชันใหม่", "Tag of a new version")}
          <select className="inp" value={track.tagRule} onChange={(event) => changeOpen({ tagRule: event.target.value as TagRule })}>
            {TAG_RULES.map((rule) => (
              <option key={rule} value={rule}>
                {ruleName(rule)}
              </option>
            ))}
          </select>
        </label>
      </div>
      <p className="mut" style={{ marginTop: -8 }}>
        {t(
          "ถ้า sudo, git, registry หรือคำสั่งไหนถามรหัสระหว่างทำ โปรแกรมจะขึ้นช่องให้ตอบแล้วทำต่อ และไม่เก็บคำตอบไว้ เว้นแต่คุณติ๊กให้จำ",
          "When sudo, git, a registry or a command asks for a password, the app shows the question and carries on after your answer. It keeps no answer unless you tick to save it.",
        )}
      </p>
      {draft.serverId && <SavedLogins key={draft.serverId} serverId={draft.serverId} />}
      <div className="col" style={{ gap: 8 }}>
        <h2>{t("ขั้นตอน ทำจากบนลงล่าง", "Steps, from top to bottom")}</h2>
        {steps.map((step, index) => (
          <StepBox
            key={`${track.id} ${index}`}
            track={track}
            step={step}
            index={index}
            isOpen={draft.openStep === index}
            onToggle={() => setDraft({ ...draft, openStep: draft.openStep === index ? null : index })}
            onMove={(by) => move(index, by)}
            onRemove={() => setDraft({ ...changeTrack(draft, { steps: steps.filter((_, other) => other !== index) }), openStep: null })}
          />
        ))}
        {!steps.length && <p className="mut">{t("ยังไม่มีขั้นตอน", "No steps yet")}</p>}
        <div>
          <button className="btn" onClick={() => set({ dialog: { kind: "newStep" } })}>
            <Plus size={15} />
            {t("เพิ่มขั้นตอน", "Add a step")}
          </button>
        </div>
      </div>
      <div className="bulk" style={{ padding: "12px 14px 12px 18px" }}>
        <span className="grow err" role="alert">{draft.error}</span>
        <button className="btn" onClick={() => set({ releaseDraft: null })}>
          {t("ยกเลิก", "Cancel")}
        </button>
        <button className="btn pri" onClick={() => void saveDraft()}>
          {t("บันทึก", "Save")}
        </button>
      </div>
    </>
  );
}

/* Environments */

function Environments({ draft }: { draft: ReleaseDraft }) {
  const t = useText();
  const state = useStore();
  const add = () => {
    const mark = endMark(state, draft.tracks[draft.at]!);
    // What people call it, where the marks can tell.
    setDraft(addEnvironment(draft, mark === "production", mark ? ENVIRONMENTS[mark].name : ""));
  };
  if (!draft.hasNames) {
    return (
      <div>
        <button className="btn" onClick={add}>
          <Plus size={15} />
          {t("เพิ่มสภาพแวดล้อมที่ build แยก", "Add an environment with its own build")}
        </button>
      </div>
    );
  }
  return (
    <div className="rvw" role="group" aria-label={t("สภาพแวดล้อม", "Environments")}>
      {draft.tracks.map((track, index) => {
        const mark = endMark(state, track) ?? null;
        const isOpen = index === draft.at;
        const folder = track.folder || t("ยังไม่ได้ใส่โฟลเดอร์", "No folder yet");
        return (
          <button
            key={track.id}
            className={`rvn ${mark ? ENVIRONMENTS[mark].tape : "none"} ${isOpen ? "on" : ""}`}
            aria-pressed={isOpen}
            onClick={() => !isOpen && setDraft({ ...draft, at: index, openStep: null, error: null })}
          >
            <MarkTape mark={mark} name={track.name || t("ยังไม่มีชื่อ", "No name yet")} />
            <small className="mono mut cut" title={folder}>{folder}</small>
          </button>
        );
      })}
      <button className="btn" style={{ alignSelf: "center" }} onClick={add}>
        <Plus size={15} />
        {t("เพิ่ม", "Add")}
      </button>
    </div>
  );
}

function EnvironmentFields({ draft, track }: { draft: ReleaseDraft; track: DraftTrack }) {
  const t = useText();
  const before = draft.tracks[draft.at - 1];
  const { compareWith } = track;
  const nameOf = ({ name }: DraftTrack) => name || t("ยังไม่มีชื่อ", "No name yet");
  // The first one has none before it, which is the same as not comparing.
  const value = compareWith.kind === "track" ? compareWith.id : compareWith.kind === "before" && before ? "before" : "nothing";
  return (
    <>
      <div className="row" style={{ alignItems: "flex-end", gap: 4 }}>
        <label className="fld grow">
          {t("ชื่อสภาพแวดล้อม", "Environment name")}
          <input className="inp" placeholder="UAT" maxLength={60} value={track.name} onChange={(event) => changeOpen({ name: event.target.value })} />
        </label>
        <IconButton label={t("เลื่อนไปก่อนหน้า", "Move earlier")} disabled={draft.at === 0} onClick={() => setDraft(moveEnvironment(draft, -1))}>
          <ArrowLeft size={16} />
        </IconButton>
        <IconButton
          label={t("เลื่อนไปถัดไป", "Move later")}
          disabled={draft.at === draft.tracks.length - 1}
          onClick={() => setDraft(moveEnvironment(draft, 1))}
        >
          <ArrowRight size={16} />
        </IconButton>
        <IconButton
          label={t("เอาสภาพแวดล้อมนี้ออก", "Remove this environment")}
          disabled={draft.tracks.length < 2}
          onClick={() => setDraft(removeEnvironment(draft))}
        >
          <X size={16} />
        </IconButton>
      </div>
      <label className="fld">
        {t("เทียบโค้ดกับ", "Compare the code with")}
        <select
          className="inp"
          value={value}
          onChange={({ target }) =>
            changeOpen({
              compareWith:
                target.value === "before" || target.value === "nothing" ? { kind: target.value } : { kind: "track", id: target.value },
            })
          }
        >
          {before && <option value="before">{t(`ตัวก่อนหน้า (${nameOf(before)})`, `The one before it (${nameOf(before)})`)}</option>}
          {draft.tracks
            .filter(({ id }) => id !== track.id)
            .map((other) => (
              <option key={other.id} value={other.id}>
                {nameOf(other)}
              </option>
            ))}
          <option value="nothing">{t("ไม่เทียบ", "Do not compare")}</option>
        </select>
      </label>
    </>
  );
}

/* Steps */

function changeStep(index: number, change: Partial<DraftDeploy> | object): void {
  const draft = get().releaseDraft;
  if (!draft) return;
  const { steps } = draft.tracks[draft.at]!;
  changeOpen({ steps: steps.map((step, other) => (other === index ? ({ ...step, ...change } as DraftStep) : step)) });
}

function StepBox(props: {
  track: DraftTrack;
  step: DraftStep;
  index: number;
  isOpen: boolean;
  onToggle: () => void;
  onMove: (by: -1 | 1) => void;
  onRemove: () => void;
}) {
  const t = useText();
  const state = useStore();
  const { track, step, index, isOpen } = props;
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (isOpen) box.current?.scrollIntoView({ block: "nearest" });
  }, [isOpen]);
  const name = stepName("name" in step ? step : { kind: step.kind }, t);
  let summary = "";
  let isMissing = false;
  if (step.kind === "deploy") {
    isMissing = !step.targets.length;
    summary = step.targets.map(targetName).join(", ") || t("ยังไม่ได้เลือก workload", "No workload chosen");
  } else if (step.kind === "ask") summary = step.message || stepHint("ask", t);
  else if (step.kind === "pull") summary = `git pull --ff-only origin ${track.branch}`;
  else if (step.kind === "push") summary = "docker push {image}:{tag}";
  else {
    isMissing = !step.command.trim();
    summary = step.command || t("ยังไม่มีคำสั่ง", "No command yet");
  }
  const marks = step.kind === "deploy" ? [...new Set(step.targets.map(({ workload }) => markOf(state, workload)))] : [];
  return (
    <div ref={box} className={`stp ${isOpen ? "op" : ""}`}>
      <div className="row" style={{ gap: 4 }}>
        <button className="grow sth" aria-expanded={isOpen} onClick={props.onToggle}>
          <span className="mut mono">{index + 1}</span>
          <span className="col grow" style={{ minWidth: 0 }}>
            <span className="row">
              <b>{name}</b>
              {marks.map((mark) => (
                <MarkTape key={mark ?? "none"} mark={mark} />
              ))}
            </span>
            <span className={`mono cut ${isMissing ? "y" : "mut"}`} style={{ fontSize: 12.5 }}>{summary}</span>
          </span>
        </button>
        <IconButton label={t(`เลื่อน ${name} ขึ้น`, `Move ${name} up`)} disabled={index === 0} onClick={() => props.onMove(-1)}>
          <ArrowUp size={16} />
        </IconButton>
        <IconButton label={t(`เลื่อน ${name} ลง`, `Move ${name} down`)} disabled={index === track.steps.length - 1} onClick={() => props.onMove(1)}>
          <ArrowDown size={16} />
        </IconButton>
        <IconButton label={t(`เอา ${name} ออก`, `Remove ${name}`)} onClick={props.onRemove}>
          <X size={16} />
        </IconButton>
      </div>
      {isOpen && (
        <div className="stb">
          {(step.kind === "pull" || step.kind === "push") && <p className="mut">{stepHint(step.kind, t)}</p>}
          {(step.kind === "build" || step.kind === "command") && <CommandFields track={track} step={step} index={index} />}
          {step.kind === "ask" && (
            <label className="fld">
              {t("ข้อความที่จะแสดงตอนรอ", "What to show while waiting")}
              <input
                className="inp"
                maxLength={500}
                placeholder={t("เช่น ลองสั่งซื้อบน Staging ก่อน", "Such as: place a test order on Staging first")}
                value={step.message}
                onChange={(event) => changeStep(index, { message: event.target.value })}
              />
            </label>
          )}
          {step.kind === "deploy" && <DeployFields track={track} step={step} index={index} />}
        </div>
      )}
    </div>
  );
}

function CommandFields({ track, step, index }: { track: DraftTrack; step: Extract<DraftStep, { kind: "build" | "command" }>; index: number }) {
  const t = useText();
  return (
    <>
      <div className="two">
        <label className="fld">
          {t("ชื่อขั้นตอน", "Step name")}
          <input
            className="inp"
            maxLength={120}
            placeholder={stepName({ kind: step.kind }, t)}
            value={step.name ?? ""}
            onChange={(event) => changeStep(index, { name: event.target.value || null })}
          />
        </label>
        <label className="fld">
          {t("รันบน", "Runs on")}
          <select className="inp" value={step.serverId ?? ""} onChange={(event) => changeStep(index, { serverId: event.target.value || null })}>
            <option value="">{t("เครื่อง build ของชุดนี้", "This setup’s build machine")}</option>
            <ServerOptions />
          </select>
        </label>
      </div>
      <label className="fld">
        {t("คำสั่ง", "Command")}
        <textarea
          className="inp mono"
          style={{ height: 62, padding: "8px 11px", resize: "vertical" }}
          spellCheck={false}
          value={step.command}
          onChange={(event) => changeStep(index, { command: event.target.value })}
        />
      </label>
      <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
        <span className="mut">{t("ใส่ค่า", "Insert")}</span>
        {["{image}", "{tag}", "{branch}", "{commit}"].map((value) => (
          <button key={value} type="button" className="chip tagc mono" onClick={() => changeStep(index, { command: `${step.command} ${value}`.trim() })}>
            {value}
          </button>
        ))}
      </div>
      {step.command.trim() && (
        <div className="fp mono" style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}>
          <span className="mut">{t("ตัวอย่างที่จะรัน", "Example of what runs")}</span>
          <br />
          {stepCommand(track, index, exampleTag(track.tagRule))}
        </div>
      )}
    </>
  );
}

/** The image a target runs today, if Rancher has said. */
function runs(state: State, target: DeployTarget): string | undefined {
  const image = containerOf(findWorkload(state, target.workload), target.container)?.image;
  return image && splitImage(image).name;
}

function DeployFields({ track, step, index }: { track: DraftTrack; step: DraftDeploy; index: number }) {
  const t = useText();
  const state = useStore();
  const { targets, image, how, command, auto, watch } = step;
  const name = imageAt(track, index);
  const before = imageAt(track, index - 1);
  const isNew = changesImage(track, index);
  const odd = name ? targets.find((target) => target.container !== "" && ![undefined, name].includes(runs(state, target))) : undefined;
  const oddImage = odd && runs(state, odd);
  const asksAlways = targets.some(({ workload }) => isProduction(markOf(state, workload)));
  const minutes = watch ?? usualWatch(asksAlways);
  const make = isNew ? imageCommands(track, index, exampleTag(track.tagRule)) : "";
  const useRunning = () => {
    if (!oddImage) return;
    // The first deploy of a setup says what the whole setup builds.
    const isFirst = track.steps.findIndex(({ kind }) => kind === "deploy") === index && !image.trim();
    if (isFirst) changeOpen({ image: oddImage });
    else changeStep(index, { image: oddImage });
  };
  const hows = [
    [
      "copy",
      t("คัดลอก image เดิมไปชื่อใหม่", "Copy the same image to the new name"),
      t("ได้ตัวเดียวกับที่ทดสอบแล้ว ไม่ต้องรอ build", "Exactly what was tested, with no second build"),
    ],
    [
      "build",
      t("Build ใหม่สำหรับขั้นนี้", "Build again for this step"),
      t("ใช้เมื่อค่าของแต่ละที่ถูกฝังไว้ใน image", "When settings for each environment are baked into the image"),
    ],
  ] as const;
  const builds = track.steps.find((one) => one.kind === "build");
  return (
    <>
      <WorkloadPicks track={track} step={step} index={index} />
      {targets.map((target) => (
        <ContainerSelect
          key={keyText(target.workload)}
          target={target}
          onChange={(next) => changeStep(index, { targets: targets.map((one) => (one === target ? next : one)) })}
        />
      ))}
      <label className="fld">
        {t("ชื่อ image ของขั้นนี้", "Image name for this step")}
        <input
          className="inp mono"
          placeholder={before || "registry.example.com:5555/group/project/app/uat"}
          spellCheck={false}
          value={image}
          onChange={(event) => changeStep(index, { image: event.target.value })}
        />
        <span className="mut" style={{ fontWeight: 400 }}>
          {t("เว้นว่างถ้าใช้ชื่อเดียวกับขั้นก่อนหน้า", "Leave empty to use the same name as the step before")}
        </span>
      </label>
      {odd && (
        <div className="row" style={{ flexWrap: "wrap" }}>
          <p className="y" style={{ overflowWrap: "anywhere" }}>
            {t(
              `${odd.workload.name} รัน ${oddImage} อยู่ ไม่ตรงกับชื่อในขั้นนี้`,
              `${odd.workload.name} runs ${oddImage}, not the name used in this step`,
            )}
          </p>
          <button className="btn" onClick={useRunning}>
            {t("ใช้ชื่อที่รันอยู่", "Use the running name")}
          </button>
        </div>
      )}
      {isNew && (
        <div className="col" style={{ gap: 7 }} role="group" aria-label={t("วิธีได้ image ชื่อใหม่", "How to get the new image")}>
          <b>{t("ชื่อต่างจากขั้นก่อนหน้า จะได้ image นี้มาอย่างไร", "The name differs from the step before. How should this image be made?")}</b>
          <div className="rks">
            {hows.map(([value, title, detail]) => (
              <button
                key={value}
                className={`rtp ${how === value ? "on" : ""}`}
                aria-pressed={how === value}
                onClick={() =>
                  changeStep(index, {
                    how: value,
                    command: value === "build" ? command || (builds?.kind === "build" && builds.command) || DOCKER_BUILD : command,
                  })
                }
              >
                <b>{title}</b>
                <span className="mut">{detail}</span>
              </button>
            ))}
          </div>
        </div>
      )}
      {isNew && how === "build" && (
        <label className="fld">
          {t("คำสั่ง build", "Build command")}
          <input className="inp mono" spellCheck={false} value={command} onChange={(event) => changeStep(index, { command: event.target.value })} />
        </label>
      )}
      {make && (
        <div className="fp mono" style={{ overflowWrap: "anywhere" }}>
          <span className="mut">{t("ตัวอย่างที่จะรันก่อน deploy", "Example of what runs before the deploy")}</span>
          <br />
          {make}
        </div>
      )}
      {targets.length > 0 && asksAlways && (
        <p className="row">
          <ShieldCheck size={16} />
          {t("ถามยืนยันก่อนเปลี่ยน Production ทุกครั้ง ปิดไม่ได้", "Always asks before Production changes. This cannot be turned off.")}
        </p>
      )}
      {targets.length > 0 && !asksAlways && (
        <label className="row">
          <input type="checkbox" checked={auto} onChange={(event) => changeStep(index, { auto: event.target.checked })} />
          {t("ทำต่อเลยโดยไม่ต้องถาม", "Go ahead without asking")}
        </label>
      )}
      <label className="fld" style={{ maxWidth: 420 }}>
        {t("เฝ้าดูหลัง pod พร้อมครบ", "Keep watching once the pods are ready")}
        <select className="inp" value={minutes} onChange={(event) => changeStep(index, { watch: Number(event.target.value) })}>
          {[...new Set([...WATCH_CHOICES, minutes])].sort((a, b) => a - b).map((choice) => (
            <option key={choice} value={choice}>
              {choice === 0 ? t("ไม่เฝ้าดู", "Do not watch") : t(`${choice} นาที`, choice === 1 ? "1 minute" : `${choice} minutes`)}
            </option>
          ))}
        </select>
        <span className="mut" style={{ fontWeight: 400 }}>
          {t(
            "ถ้ามี pod เริ่มใหม่ตั้งแต่ 2 ครั้ง โปรแกรมจะเปิด log ให้ดู และให้คุณเลือกว่าจะกลับไปเวอร์ชันเดิมหรือไม่",
            "If a pod restarts twice, the app shows its log and lets you choose whether to go back.",
          )}
        </span>
      </label>
    </>
  );
}

/** One workload is the usual case, so more are added one at a time. */
function WorkloadPicks({ track, step, index }: { track: DraftTrack; step: DraftDeploy; index: number }) {
  const t = useText();
  const hasRancher = useStore((state) => state.ranchers.length > 0);
  // A row that is still empty lives only on screen.
  const isAdding = useStore((state) => state.releaseDraft?.addingTo === index);
  const { targets } = step;
  const setAdding = (addingTo: number | null) => {
    const draft = get().releaseDraft;
    if (draft) setDraft({ ...draft, addingTo });
  };
  const choose = (at: number, target: DeployTarget | null) => {
    const next = [...targets];
    if (target) next[at] = target;
    else next.splice(at, 1);
    const change = { ...step, targets: next };
    const image = target && runs(get(), target.container === "" ? { ...target, container: null } : target);
    const isUnnamed = !track.image.trim() && image;
    const steps = track.steps.map((one, other) => (other === index ? change : one));
    if (isUnnamed && target.container === "") {
      const main = findWorkload(get(), target.workload)?.containers[0]?.name ?? "";
      next[at] = { ...target, container: main };
    }
    changeOpen(isUnnamed ? { steps, image } : { steps });
    setAdding(null);
  };
  if (!hasRancher) {
    return (
      <p className="row y">
        {t("ยังไม่ได้เชื่อมต่อ Rancher", "Rancher is not connected")}
        <button className="btn" onClick={() => set({ screen: "rancher" })}>
          {t("ไปที่ Rancher", "Go to Rancher")}
        </button>
      </p>
    );
  }
  const rows: (DeployTarget | null)[] = isAdding || !targets.length ? [...targets, null] : targets;
  return (
    <div className="col" style={{ gap: 8 }} role="group" aria-label="Workload">
      <b>Workload</b>
      {rows.map((target, at) => (
        <div key={target ? keyText(target.workload) : "new"} className="row">
          <WorkloadSelect
            target={target}
            skip={targets.filter((other) => other !== target)}
            image={imageAt(track, index)}
            onChange={(next) => choose(at, next)}
          />
          {target && <TargetMark target={target} />}
          {rows.length > 1 && (
            <IconButton label={t("เอา workload นี้ออก", "Remove this workload")} onClick={() => (target ? choose(at, null) : setAdding(null))}>
              <X size={16} />
            </IconButton>
          )}
        </div>
      ))}
      {targets.length > 0 && !isAdding && (
        <div>
          <button className="btn" onClick={() => setAdding(index)}>
            <Plus size={15} />
            {t("เพิ่มอีกตัว", "Add another")}
          </button>
        </div>
      )}
    </div>
  );
}

function TargetMark({ target }: { target: DeployTarget }) {
  return <MarkTape mark={useStore((state) => markOf(state, target.workload))} />;
}

/** Every workload the account may change. With an `image` it also picks the container that runs it. */
export function WorkloadSelect(props: {
  target: DeployTarget | null;
  skip?: DeployTarget[];
  image: string;
  onChange: (target: DeployTarget | null) => void;
}) {
  const t = useText();
  const state = useStore();
  const { target, image } = props;
  const taken = new Set((props.skip ?? []).map(({ workload }) => keyText(workload)));
  const all = Object.values(state.clusterContents).flatMap(({ workloads }) => workloads);
  const shown = all.filter((workload) => workload.canChange && !taken.has(keyText(workload.key)));
  const hasClusters = new Set(shown.map(({ key }) => `${key.rancherId}/${key.cluster}`)).size > 1;
  const value = target ? keyText(target.workload) : "";
  const isKnown = !target || shown.some(({ key }) => keyText(key) === value);
  const choose = (text: string) => {
    const workload = all.find(({ key }) => keyText(key) === text);
    if (!workload) return props.onChange(null);
    const { key, containers } = workload;
    const running = containers.find((one) => splitImage(one.image).name === image)?.name ?? "";
    props.onChange({ workload: key, container: containers.length > 1 ? running : null });
  };
  return (
    <select className="inp" style={{ maxWidth: 420 }} aria-label="Workload" value={value} onChange={(event) => choose(event.target.value)}>
      <option value="">{t("เลือก workload", "Choose a workload")}</option>
      {!isKnown && target && <option value={value}>{targetName({ ...target, container: null })}</option>}
      {shown.map(({ key }) => (
        <option key={keyText(key)} value={keyText(key)}>
          {hasClusters && `${clusterName(state, key.rancherId, key.cluster)}: `}
          {key.namespace} / {key.name}
        </option>
      ))}
    </select>
  );
}

/** Nothing for a workload with one container. */
export function ContainerSelect({ target, onChange }: { target: DeployTarget; onChange: (target: DeployTarget) => void }) {
  const t = useText();
  const containers = useStore((state) => findWorkload(state, target.workload)?.containers) ?? [];
  if (containers.length < 2) return null;
  return (
    <label className="fld" style={{ maxWidth: 420 }}>
      {t(`container ใน ${target.workload.name}`, `Container in ${target.workload.name}`)}
      <select className="inp" value={target.container ?? ""} onChange={(event) => onChange({ ...target, container: event.target.value })}>
        <option value="">{t("เลือก container ที่จะเปลี่ยน", "Choose the container to change")}</option>
        {containers.map(({ name, image }) => (
          <option key={name} value={name}>
            {name} ({splitImage(image).name.split("/").pop()}:{shortVersion(imageVersion(image))})
          </option>
        ))}
      </select>
    </label>
  );
}
