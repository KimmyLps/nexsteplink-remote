// Release setups while they are edited, and what their steps do. The checks here only say early what
// `src-tauri/src/domain/release.rs` would refuse.
import type { DeployTarget } from "../ipc/bindings/DeployTarget";
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import type { ReleaseAppInput } from "../ipc/bindings/ReleaseAppInput";
import type { RunAs } from "../ipc/bindings/RunAs";
import type { Step } from "../ipc/bindings/Step";
import type { TagRule } from "../ipc/bindings/TagRule";
import type { Track } from "../ipc/bindings/Track";
import type { TrackInput } from "../ipc/bindings/TrackInput";
import type { Watch } from "../ipc/bindings/Watch";
import type { WatchedPod } from "../ipc/bindings/WatchedPod";
import { isImageName, keyText } from "./images";

type Text = (thai: string, english: string) => string;
export type StepKind = Step["kind"];

export const DOCKER_BUILD = "docker build -t {image}:{tag} .";

/** A deploy in the editor may miss a workload, a container, or the answer to where its image comes from. */
export interface DraftDeploy {
  kind: "deploy";
  /** An empty container is one the user still has to choose. */
  targets: DeployTarget[];
  auto: boolean;
  /** Minutes to look after the new pods. `null` depends on whether it is Production, 0 is not at all. */
  watch: number | null;
  /** Empty for the image of the step before. */
  image: string;
  how: "copy" | "build" | null;
  command: string;
}
export type DraftStep = Exclude<Step, { kind: "deploy" }> | DraftDeploy;
export type DraftTrack = Omit<TrackInput, "steps"> & { steps: DraftStep[] };

export interface ReleaseDraft {
  /** `null` for a new setup. */
  id: string | null;
  shareId: string | null;
  name: string;
  serverId: string | null;
  runAs: RunAs | null;
  tracks: DraftTrack[];
  /** Which environment is open. */
  at: number;
  /** Whether environments are named, which a setup with only one doesn't need. */
  hasNames: boolean;
  openStep: number | null;
  /** The deploy step that has a row for one more workload. */
  addingTo: number | null;
  error: string | null;
}

export function stepTitle(kind: StepKind, t: Text): string {
  return {
    pull: t("ดึงโค้ดล่าสุด", "Pull the latest code"),
    build: t("Build image", "Build the image"),
    push: t("ส่ง image ขึ้น registry", "Push the image to the registry"),
    command: t("รันคำสั่ง", "Run a command"),
    ask: t("หยุดรอให้กดไปต่อ", "Wait for a yes"),
    deploy: t("Deploy ผ่าน Rancher", "Deploy through Rancher"),
  }[kind];
}

export function stepHint(kind: StepKind, t: Text): string {
  return {
    pull: t(
      "git pull แบบ fast-forward เท่านั้น ไม่ทิ้งไฟล์ที่แก้ค้างอยู่",
      "git pull, fast-forward only. Never discards changed files",
    ),
    build: t("ใช้ Docker, Podman หรือสคริปต์ของทีม", "With Docker, Podman or your own script"),
    push: t("ใช้ login ที่มีอยู่แล้วในเครื่อง build", "With the sign-in already on the build machine"),
    command: t("เช่น ชุดทดสอบ อัปเดตฐานข้อมูล หรือแจ้งทีม", "Such as tests, a database update or a message to the team"),
    ask: t("ใช้เมื่อต้องตรวจบางอย่างด้วยตาก่อน", "When someone should look at something first"),
    deploy: t(
      "เปลี่ยน tag ของ workload แล้วรอจน pod พร้อม",
      "Change the tag of workloads and wait until the pods are ready",
    ),
  }[kind];
}

export function stepName(step: { kind: StepKind; name?: string | null }, t: Text): string {
  return step.name || stepTitle(step.kind, t);
}

export const TAG_RULES: TagRule[] = ["next", "date", "commit", "gitTag", "pick", "typed"];

/** Only known once the code has been pulled. */
export function isLate(rule: TagRule): boolean {
  return rule === "commit" || rule === "gitTag";
}

/** What `{image}` and the others stand for. Goes through the text once, as Rust does. */
export function fillCommand(command: string, values: { image: string; tag: string; branch: string; commit: string }): string {
  return command.replace(/\{(image|tag|branch|commit)\}/g, (_, name: keyof typeof values) => values[name]);
}

type AnyStep = Step | DraftStep;
type AnyTrack = { image: string; branch: string; steps: AnyStep[] };

function ownImage(step: AnyStep | undefined): string {
  if (step?.kind !== "deploy") return "";
  return (typeof step.image === "string" ? step.image : (step.image?.name ?? "")).trim();
}

/** The image that the step at `index` works with. */
export function imageAt({ image, steps }: AnyTrack, index: number): string {
  for (let at = index; at >= 0; at--) if (ownImage(steps[at])) return ownImage(steps[at]);
  return image.trim();
}

/** Whether the deploy at `index` first has to make an image under another name. */
export function changesImage(track: AnyTrack, index: number): boolean {
  return track.steps[index]?.kind === "deploy" && imageAt(track, index) !== imageAt(track, index - 1);
}

function sourceOf(step: AnyStep | undefined): { how: "copy" | "build" | null; command: string } {
  if (step?.kind !== "deploy" || !step.image) return { how: null, command: "" };
  if (typeof step.image === "string") return { how: (step as DraftDeploy).how, command: (step as DraftDeploy).command };
  return { how: step.image.how, command: step.image.how === "build" ? step.image.command : "" };
}

/** The commands that make a deploy's own image, or an empty text when it uses the one from before. */
export function imageCommands(track: AnyTrack, index: number, tag: string, commit = "a41f9c2"): string {
  const { how, command } = sourceOf(track.steps[index]);
  if (!how || !changesImage(track, index)) return "";
  const image = imageAt(track, index);
  if (how === "copy") return `docker buildx imagetools create -t ${image}:${tag} ${imageAt(track, index - 1)}:${tag}`;
  return `${fillCommand(command, { image, tag, branch: track.branch, commit })} && docker push ${image}:${tag}`;
}

/** What a step runs on a server. */
export function stepCommand(track: AnyTrack, index: number, tag: string, commit = "a41f9c2"): string {
  const step = track.steps[index];
  const image = imageAt(track, index);
  switch (step?.kind) {
    case "pull":
      return `git pull --ff-only origin ${track.branch}`;
    case "push":
      return `docker push ${image}:${tag}`;
    case "build":
    case "command":
      return fillCommand(step.command, { image, tag, branch: track.branch, commit });
    default:
      return "";
  }
}

export function trackTargets(track: { steps: AnyStep[] }): DeployTarget[] {
  return track.steps.flatMap((step) => (step.kind === "deploy" ? step.targets : []));
}

/** Where a release ends up. */
export function lastTargets(track: { steps: AnyStep[] }): DeployTarget[] {
  const deploys = track.steps.filter((step) => step.kind === "deploy" && step.targets.length > 0);
  const last = deploys.at(-1);
  return last?.kind === "deploy" ? last.targets : [];
}

/** The environment whose code a release is compared with. */
export function comparedWith(app: ReleaseApp, track: Track): Track | undefined {
  const { compareWith } = track;
  if (compareWith.kind === "nothing") return undefined;
  if (compareWith.kind === "track") return app.tracks.find(({ id }) => id === compareWith.id);
  return app.tracks[app.tracks.findIndex(({ id }) => id === track.id) - 1];
}

export function trackLabel(app: { name: string }, track: { name: string }): string {
  return track.name ? `${app.name} ${track.name}` : app.name;
}

/** The servers that the steps run on, so that all can be signed in to first. */
export function releaseServers(app: { serverId: string | null }, track: { steps: Step[] }): string[] {
  const all = track.steps.flatMap((step): (string | null)[] => {
    if (step.kind === "ask" || (step.kind === "deploy" && !step.image)) return [];
    return [step.kind === "build" || step.kind === "command" ? (step.serverId ?? app.serverId) : app.serverId];
  });
  return [...new Set(all.filter((id) => id !== null))];
}

/* Looking after new pods */

export const WATCH_CHOICES = [0, 2, 5, 15, 30];

/** How long the pods are watched when a setup doesn't say, as in `usual_watch` of Rust. */
export function usualWatch(isProduction: boolean): number {
  return isProduction ? 5 : 2;
}

export function clock(ms: number): string {
  const seconds = Math.floor(ms / 1000);
  return `${Math.floor(seconds / 60)}:${String(seconds % 60).padStart(2, "0")}`;
}

export function watchFalls({ pods }: Watch): number {
  return pods.reduce((sum, { falls }) => sum + falls.length, 0);
}

export const WATCH_CELLS = 20;

/** The time of the watch in equal parts: well, fell over, or still to come. */
export function watchCells({ since, falls }: WatchedPod, { elapsed, total }: Watch): ("o" | "x" | "")[] {
  const cellOf = (at: number) => Math.min(WATCH_CELLS - 1, Math.floor((at / total) * WATCH_CELLS));
  const fell = new Set(falls.map(cellOf));
  return Array.from({ length: WATCH_CELLS }, (_, cell) => {
    if (fell.has(cell)) return "x";
    return cell >= cellOf(since) && elapsed > 0 && cell <= cellOf(elapsed) ? "o" : "";
  });
}

/* Editing */

const deployStep = (auto = false): DraftDeploy => ({ kind: "deploy", targets: [], auto, watch: null, image: "", how: null, command: "" });

export function newStep(kind: StepKind): DraftStep {
  switch (kind) {
    case "build":
      return { kind, name: null, command: DOCKER_BUILD, serverId: null };
    case "command":
      return { kind, name: null, command: "", serverId: null };
    case "ask":
      return { kind, message: "" };
    case "deploy":
      return deployStep();
    default:
      return { kind };
  }
}

const usual = (): DraftStep[] => [newStep("pull"), newStep("build"), newStep("push"), newStep("deploy")];

export type TemplateId = "environments" | "usual" | "path" | "pick" | "empty";
export const TEMPLATES: TemplateId[] = ["environments", "usual", "path", "pick", "empty"];

export function templateSteps(id: TemplateId, testName: string): { rule: TagRule; steps: DraftStep[] } {
  if (id === "pick") return { rule: "pick", steps: [newStep("push"), newStep("deploy")] };
  if (id === "empty") return { rule: "typed", steps: [] };
  if (id !== "path") return { rule: "next", steps: usual() };
  const [pull, build, push] = usual();
  const test: DraftStep = { kind: "command", name: testName, command: "npm test", serverId: null };
  return { rule: "next", steps: [pull!, test, build!, push!, deployStep(true), deployStep(), deployStep()] };
}

/** Only names to begin with. What asks for a yes is the mark on a workload's namespace. */
export const FIRST_ENVIRONMENTS = ["Dev", "UAT", "Production"];
export const MORE_ENVIRONMENTS = ["Dev", "SIT", "UAT", "Staging", "Production"];

/** One environment for each name, or a single one without a name. */
export function newDraft(template: TemplateId, names: string[], serverId: string | null, testName: string): ReleaseDraft {
  const { rule } = templateSteps(template, testName);
  const track = (name: string): DraftTrack => ({
    id: crypto.randomUUID(),
    name,
    folder: "",
    branch: names.length > 1 ? "" : "main",
    image: "",
    tagRule: rule,
    compareWith: { kind: "before" },
    steps: templateSteps(template, testName).steps,
  });
  return {
    id: null,
    shareId: null,
    name: "",
    serverId,
    runAs: null,
    tracks: names.length > 1 ? names.map(track) : [track("")],
    at: 0,
    hasNames: names.length > 1,
    openStep: null,
    addingTo: null,
    error: null,
  };
}

export function draftOf({ id, shareId, name, serverId, runAs, tracks }: ReleaseApp, trackId: string | null): ReleaseDraft {
  return {
    id,
    shareId,
    name,
    serverId,
    runAs,
    tracks: tracks.map((track) => ({
      ...track,
      steps: track.steps.map((step): DraftStep => {
        if (step.kind !== "deploy") return step;
        const { how, command } = sourceOf(step);
        return { ...step, image: step.image?.name ?? "", how, command };
      }),
    })),
    at: Math.max(0, tracks.findIndex((track) => track.id === trackId)),
    hasNames: tracks.length > 1,
    openStep: null,
    addingTo: null,
    error: null,
  };
}

export function inputOf({ name, serverId, runAs, shareId, tracks }: ReleaseDraft): ReleaseAppInput {
  return {
    name: name.trim(),
    serverId,
    runAs,
    shareId,
    tracks: tracks.map((track) => ({
      ...track,
      name: tracks.length > 1 ? track.name.trim() : "",
      image: track.image.trim(),
      steps: track.steps.map((step, index): Step => {
        if (step.kind !== "deploy") return step;
        const { targets, auto, watch, how, command } = step;
        const image = step.image.trim();
        const isOwn = image && changesImage(track, index) && how;
        return {
          kind: "deploy",
          targets,
          auto,
          watch,
          image: isOwn ? { name: image, ...(how === "copy" ? { how } : { how, command: command.trim() }) } : null,
        };
      }),
    })),
  };
}

/** Changes the open environment. */
export function changeTrack(draft: ReleaseDraft, change: Partial<DraftTrack>): ReleaseDraft {
  const tracks = draft.tracks.map((track, index) => (index === draft.at ? { ...track, ...change } : track));
  return { ...draft, tracks, error: null };
}

function open(draft: ReleaseDraft, tracks: DraftTrack[], at: number): ReleaseDraft {
  return { ...draft, tracks, at, openStep: null, addingTo: null, error: null };
}

/**
 * Adds an environment with the steps of the open one, but nowhere to deploy to yet. It goes after the
 * open one, or before it when that `isLast`.
 */
export function addEnvironment(draft: ReleaseDraft, isLast: boolean, firstName: string): ReleaseDraft {
  const current = draft.tracks[draft.at]!;
  const added: DraftTrack = {
    ...current,
    id: crypto.randomUUID(),
    name: "",
    folder: "",
    image: "",
    compareWith: { kind: "before" },
    steps: current.steps.map((step) => (step.kind === "deploy" ? deployStep() : step)),
  };
  const at = draft.at + (isLast ? 0 : 1);
  const tracks = draft.hasNames ? [...draft.tracks] : [{ ...current, name: firstName }];
  tracks.splice(at, 0, added);
  return { ...open(draft, tracks, at), hasNames: true };
}

export function moveEnvironment(draft: ReleaseDraft, by: -1 | 1): ReleaseDraft {
  return { ...open(draft, moved(draft.tracks, draft.at, by), draft.at + by), openStep: draft.openStep };
}

/** With only one left, it is a plain setup again. */
export function removeEnvironment(draft: ReleaseDraft): ReleaseDraft {
  const gone = draft.tracks[draft.at]!.id;
  const tracks = draft.tracks
    .filter(({ id }) => id !== gone)
    .map((track) => {
      const lost = track.compareWith.kind === "track" && track.compareWith.id === gone;
      return lost ? { ...track, compareWith: { kind: "before" as const } } : track;
    });
  if (tracks.length === 1) {
    const [only] = tracks;
    return { ...open(draft, [{ ...only!, name: "", compareWith: { kind: "before" } }], 0), hasNames: false };
  }
  return open(draft, tracks, Math.max(0, draft.at - 1));
}

export function moved<T>(items: T[], index: number, by: -1 | 1): T[] {
  const next = [...items];
  const [item] = next.splice(index, 1);
  next.splice(index + by, 0, item!);
  return next;
}

export function hasSameNames(names: string[]): boolean {
  return new Set(names.map((name) => name.trim().toLowerCase())).size < names.length;
}

/** The first thing that still has to be filled in: where it is, and what to say. */
export function findProblem(draft: ReleaseDraft, t: Text): { at: number; openStep: number | null; error: string } | null {
  for (const [at, track] of draft.tracks.entries()) {
    const problem = trackProblem(draft, track, t);
    if (problem) return { at, openStep: problem.step ?? null, error: problem.error };
  }
  if (!draft.hasNames) return null;
  const names = draft.tracks.map(({ name }) => name.trim().toLowerCase());
  const twin = names.findIndex((name, index) => names.indexOf(name) < index);
  if (twin < 0) return null;
  return {
    at: twin,
    openStep: null,
    error: t("มีชื่อสภาพแวดล้อมนี้แล้ว ใช้ชื่ออื่น", "Another environment already has this name"),
  };
}

function trackProblem(draft: ReleaseDraft, track: DraftTrack, t: Text): { step?: number; error: string } | null {
  const { steps, tagRule } = track;
  const first = (kind: StepKind) => steps.findIndex((step) => step.kind === kind);
  const last = (kind: StepKind) => steps.findLastIndex((step) => step.kind === kind);
  const pull = first("pull");
  if (!draft.name.trim()) return { error: t("ใส่ชื่อของชุดนี้", "Enter a name") };
  if (draft.hasNames && !track.name.trim()) return { error: t("ใส่ชื่อสภาพแวดล้อม", "Enter the environment name") };
  const needsServer = steps.some((step, index) => (step.kind === "deploy" ? changesImage(track, index) : step.kind !== "ask"));
  if (draft.runAs && !draft.runAs.user.trim()) return { error: t("ใส่ชื่อ user ที่จะใช้ทำงานบนเครื่อง build", "Enter the user that does the work on the build machine") };
  if (needsServer && !draft.serverId) return { error: t("เลือกเครื่อง build", "Choose the build machine") };
  if ((pull >= 0 || first("build") >= 0) && !/^(\/|~$|~\/)/.test(track.folder.trim())) {
    return { error: t("ใส่โฟลเดอร์โค้ดแบบเต็ม เช่น ~/shop", "Enter the full code folder, such as ~/shop") };
  }
  if (pull >= 0 && !track.branch.trim()) return { error: t("ใส่ branch ที่จะดึงโค้ด", "Enter the branch to pull") };
  if (!isImageName(track.image.trim())) {
    return {
      error: t(
        "ใส่ชื่อ image โดยไม่ต้องมี tag เช่น registry.example.com/shop",
        "Enter the image name without a tag, such as registry.example.com/shop",
      ),
    };
  }
  if (!steps.length) return { error: t("เพิ่มอย่างน้อยหนึ่งขั้นตอน", "Add at least one step") };
  for (const [step, one] of steps.entries()) {
    const at = (thai: string, english: string) => ({ step, error: t(`ขั้นที่ ${step + 1} ${thai}`, `Step ${step + 1} ${english}`) });
    if (one.kind === "build" || one.kind === "command") {
      if (!one.command.trim()) return at("ยังไม่มีคำสั่ง", "has no command");
    }
    const isEarly = pull < 0 || step < pull;
    const usesTag = one.kind === "build" || one.kind === "push" || one.kind === "deploy" || ("command" in one && one.command.includes("{tag}"));
    if (isEarly && ((isLate(tagRule) && usesTag) || ("command" in one && one.command.includes("{commit}")))) {
      return at("ใช้รหัส commit จึงต้องอยู่หลังขั้นดึงโค้ด", "uses the commit, so it has to come after the pull");
    }
    if (one.kind !== "deploy") continue;
    if (!one.targets.length) return at("ยังไม่ได้เลือก workload", "has no workload");
    if (one.image.trim() && !isImageName(one.image.trim())) return at("ใส่ชื่อ image โดยไม่ต้องมี tag", "needs an image name without a tag");
    if (one.targets.some(({ container }) => container === "")) return at("ยังไม่ได้เลือก container", "has no container chosen");
    if (!changesImage(track, step)) continue;
    if (!one.how) {
      return at("ใช้ชื่อ image ใหม่ เลือกก่อนว่าจะคัดลอกหรือ build ใหม่", "uses a new image name. Choose to copy or build again.");
    }
    if (one.how === "build" && !one.command.trim()) return at("ยังไม่มีคำสั่ง build", "has no build command");
  }
  const deploy = first("deploy");
  if (deploy >= 0 && Math.max(last("push"), last("build")) > deploy) {
    return { error: t("ขั้น build และ push ต้องอยู่ก่อน deploy", "Build and push must come before the deploy") };
  }
  if (first("push") >= 0 && last("build") > first("push")) {
    return { error: t("ขั้น build ต้องอยู่ก่อน push", "Build must come before the push") };
  }
  return null;
}

/** Whether two targets are about the same workload. */
export function isSameWorkload(one: DeployTarget, other: DeployTarget): boolean {
  return keyText(one.workload) === keyText(other.workload);
}

/** What a terminal would show at the end: no colours, and only the last state of a progress line. */
export function plainOutput(text: string): string[] {
  const lines = text
    // Titles and links first, because their text may hold anything.
    .replace(/\x1b\][^\x07\x1b]*(\x07|\x1b\\)/g, "")
    .replace(/\x1b\[[\d;?]*[ -/]*[@-~]|\x1b[@-Z\\-_()][A-Z0-9]?/g, "")
    .replace(/\r+\n/g, "\n")
    .split("\n")
    .map((line) => {
      const drawn = line.split("\r").filter(Boolean);
      return (drawn.at(-1) ?? "").replace(/[\x00-\x08\x0b-\x1f\x7f]/g, "");
    });
  if (lines.at(-1) === "") lines.pop();
  return lines;
}

/** Where a command sends something, for someone who reviews it. */
export function sendsTo(command: string): string[] {
  return [...new Set([...command.matchAll(/https?:\/\/([\w.-]+(?::\d+)?)/g)].map((match) => match[1]!))];
}
