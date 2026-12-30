// A release setup that came as a file: what is in it, what it needs here, and what changed.
import type { DeployTarget } from "../ipc/bindings/DeployTarget";
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import type { ReleaseAppInput } from "../ipc/bindings/ReleaseAppInput";
import type { SharedApp } from "../ipc/bindings/SharedApp";
import type { SharedStep } from "../ipc/bindings/SharedStep";
import type { SharedTarget } from "../ipc/bindings/SharedTarget";
import type { SharedTrack } from "../ipc/bindings/SharedTrack";
import type { Step } from "../ipc/bindings/Step";
import type { Track } from "../ipc/bindings/Track";
import { stepName, type StepKind } from "./release";

type Text = (thai: string, english: string) => string;

export interface Review {
  file: SharedApp;
  /** The setup that an earlier copy of this file became. */
  old: ReleaseApp | null;
  /** The build machine here. */
  serverId: string | null;
  /** Other servers, by the name in the file. */
  servers: Record<string, string>;
  /** By `sharedKey`. */
  targets: Record<string, DeployTarget>;
}

export function sharedKey({ cluster, namespace, workloadKind, name, container }: SharedTarget): string {
  return [cluster, namespace, workloadKind, name, container ?? ""].join("/");
}

function deploysOf(track: SharedTrack): SharedTarget[] {
  return track.steps.flatMap((step) => (step.kind === "deploy" ? step.targets : []));
}

export function sharedTargets(file: SharedApp): SharedTarget[] {
  return [...new Map(file.environments.flatMap(deploysOf).map((target) => [sharedKey(target), target])).values()];
}

/** The names of servers besides the build machine. */
export function sharedServers(file: SharedApp): string[] {
  const names = file.environments
    .flatMap(({ steps }) => steps)
    .flatMap((step) => ((step.kind === "build" || step.kind === "command") && step.server ? step.server : []));
  return [...new Set(names)];
}

export function needsServer(file: SharedApp): boolean {
  return file.environments.some(({ steps }) =>
    steps.some((step) => (step.kind === "deploy" ? step.image !== null : step.kind !== "ask")),
  );
}

export function oldTrack(old: ReleaseApp | null, index: number, name: string): Track | undefined {
  return old?.tracks.find((track) => track.name.toLowerCase() === name.toLowerCase()) ?? (old?.tracks.length === 1 && index === 0 ? old.tracks[0] : undefined);
}

export interface ReviewLine {
  kind: StepKind | "runAs";
  title: string;
  /** The command, or for a deploy what it does. */
  text: string;
  isCommand: boolean;
}

function commandLines(
  track: { folder: string; branch: string },
  step: SharedStep | Step,
  targets: string,
  server: string | null,
  t: Text,
): ReviewLine {
  const { kind } = step;
  const at = server ? t(` บน ${server}`, ` on ${server}`) : "";
  const line = { kind, title: stepName(step, t) + at, isCommand: true };
  switch (step.kind) {
    case "pull":
      return { ...line, text: `cd ${track.folder} && git pull --ff-only origin ${track.branch}` };
    case "push":
      return { ...line, text: "docker push {image}:{tag}" };
    case "build":
    case "command":
      return { ...line, text: step.command };
    case "ask":
      return { ...line, text: step.message, isCommand: false };
    case "deploy": {
      const { image, auto } = step;
      const own = image && (image.how === "build" ? `${image.command}\n${image.name}` : t(`คัดลอกเป็น ${image.name}`, `Copied to ${image.name}`));
      const asks = auto
        ? t("ทำต่อเลยโดยไม่ถาม ยกเว้น Production", "Goes ahead without asking, except on Production")
        : t("ถามยืนยันก่อนเสมอ", "Always asks first");
      return { ...line, text: [targets, own, asks].filter(Boolean).join("\n"), isCommand: false };
    }
  }
}

/** What an environment of a saved setup does. */
export function trackLines(track: Track, serverNameOf: (id: string) => string, t: Text): ReviewLine[] {
  return track.steps.map((step) =>
    commandLines(
      track,
      step,
      step.kind === "deploy" ? step.targets.map(({ workload }) => `${workload.namespace} / ${workload.name}`).join(", ") : "",
      "serverId" in step && step.serverId ? serverNameOf(step.serverId) : null,
      t,
    ),
  );
}

/** What an environment of the file does, next to what it did here before. */
export function reviewLines(
  file: SharedTrack,
  old: Track | undefined,
  serverNameOf: (id: string) => string,
  t: Text,
): { now: ReviewLine | null; before: ReviewLine | null }[] {
  const names = (targets: { namespace: string; name: string }[]) => targets.map(({ namespace, name }) => `${namespace} / ${name}`).join(", ");
  const now = file.steps.map((step) =>
    commandLines(file, step, step.kind === "deploy" ? names(step.targets) : "", "server" in step ? step.server : null, t),
  );
  const before = old ? trackLines(old, serverNameOf, t) : [];
  return Array.from({ length: Math.max(now.length, before.length) }, (_, index) => ({
    now: now[index] ?? null,
    before: old ? (before[index] ?? null) : null,
  }));
}

export function isSameLine(one: ReviewLine | null, other: ReviewLine | null): boolean {
  return one?.kind === other?.kind && one?.title === other?.title && one?.text === other?.text;
}

export function isReviewComplete({ file, serverId, servers, targets }: Review): boolean {
  return (
    (serverId !== null || !needsServer(file)) &&
    sharedServers(file).every((name) => servers[name]) &&
    sharedTargets(file).every((target) => {
      const chosen = targets[sharedKey(target)];
      return chosen && chosen.container !== "";
    })
  );
}

/** The setup to save once the user has allowed every command. */
export function acceptedInput({ file, old, serverId, servers, targets }: Review): ReleaseAppInput {
  const ids = file.environments.map(({ name }, index) => oldTrack(old, index, name)?.id ?? crypto.randomUUID());
  return {
    name: file.name,
    serverId,
    runAs: file.runAs ?? null,
    shareId: file.shareId,
    tracks: file.environments.map((track, index) => {
      const { compareWith, steps, ...rest } = track;
      const other = file.environments.findIndex(({ name }) => compareWith && name === compareWith);
      return {
        ...rest,
        id: ids[index]!,
        compareWith:
          compareWith === null
            ? { kind: "before" }
            : other >= 0 && other !== index
              ? { kind: "track", id: ids[other]! }
              : { kind: "nothing" },
        steps: steps.map((step): Step => {
          switch (step.kind) {
            case "build":
            case "command": {
              const { server, ...own } = step;
              return { ...own, serverId: server ? (servers[server] ?? null) : null };
            }
            case "deploy":
              return { ...step, watch: step.watch ?? null, targets: step.targets.flatMap((target) => targets[sharedKey(target)] ?? []) };
            default:
              return step;
          }
        }),
      };
    }),
  };
}
