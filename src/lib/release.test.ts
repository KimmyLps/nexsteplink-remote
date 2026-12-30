import { describe, expect, it } from "vitest";
import type { DeployTarget } from "../ipc/bindings/DeployTarget";
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import type { SharedApp } from "../ipc/bindings/SharedApp";
import type { Track } from "../ipc/bindings/Track";
import { isImageName, isTag, splitImage } from "./images";
import {
  addEnvironment,
  changeTrack,
  comparedWith,
  draftOf,
  findProblem,
  imageAt,
  inputOf,
  moveEnvironment,
  newDraft,
  plainOutput,
  releaseServers,
  removeEnvironment,
  sendsTo,
  stepCommand,
  type DraftStep,
  type ReleaseDraft,
} from "./release";
import { acceptedInput, isReviewComplete, isSameLine, reviewLines, sharedKey, sharedServers, type Review } from "./release-file";

const text = (_: string, english: string) => english;
const target = (namespace: string, container: string | null = null): DeployTarget => ({
  workload: { rancherId: "r", cluster: "c", namespace, kind: "deployment", name: "app" },
  container,
});

/** A setup that can be saved, with one environment for each name. */
function complete(names: string[]): ReleaseDraft {
  const draft = newDraft(names.length > 1 ? "environments" : "usual", names, "build", "Test");
  return {
    ...draft,
    name: "booking",
    tracks: draft.tracks.map((track, index) => ({
      ...track,
      folder: `~/booking/${index}`,
      branch: "main",
      image: `registry.example.com:5555/team/app/${index}`,
      steps: track.steps.map((step) => (step.kind === "deploy" ? { ...step, targets: [target(`ns-${index}`)] } : step)),
    })),
  };
}

const names = (draft: ReleaseDraft) => draft.tracks.map(({ name }) => name);
const change = (draft: ReleaseDraft, index: number, step: Partial<DraftStep>) =>
  changeTrack(draft, {
    steps: draft.tracks[draft.at]!.steps.map((one, other) => (other === index ? ({ ...one, ...step } as DraftStep) : one)),
  });

describe("image names", () => {
  it("tells a port from a tag", () => {
    expect(splitImage("registry.example.com:5555/team/app")).toEqual({ name: "registry.example.com:5555/team/app", version: "latest" });
    expect(splitImage("registry.example.com:5555/team/app:2.0.1")).toEqual({ name: "registry.example.com:5555/team/app", version: "2.0.1" });
    expect(splitImage("app:1@sha256:abc")).toEqual({ name: "app", version: "1" });
    expect(isImageName("registry.example.com:5555/team/app")).toBe(true);
    expect(isImageName("registry.example.com:5555/team/app:2.0.1")).toBe(false);
    expect(isTag("2.0.1")).toBe(true);
    expect(isTag("app:2.0.1")).toBe(false);
  });
});

describe("environments", () => {
  it.each([[["Dev", "UAT", "Live"]], [["Dev", "SIT", "UAT", "Live"]]])("saves %j in the team's order", (wanted) => {
    const draft = complete(wanted);
    expect(findProblem(draft, text)).toBeNull();
    const input = inputOf(draft);
    expect(input.tracks.map(({ name }) => name)).toEqual(wanted);
    expect(new Set(input.tracks.map(({ image }) => image)).size).toBe(wanted.length);
  });

  it("adds, moves and removes", () => {
    let draft = addEnvironment(complete([""]), true, "Production");
    expect(names(draft)).toEqual(["", "Production"]);
    expect(draft.at).toBe(0);
    expect(draft.tracks[0]!.steps.at(-1)).toMatchObject({ kind: "deploy", targets: [] });
    draft = addEnvironment(changeTrack(draft, { name: "Dev" }), false, "");
    expect(draft.at).toBe(1);
    draft = moveEnvironment(changeTrack(draft, { name: "UAT" }), 1);
    expect(names(draft)).toEqual(["Dev", "Production", "UAT"]);
    draft = removeEnvironment(removeEnvironment(draft));
    expect(draft).toMatchObject({ hasNames: false, at: 0 });
    expect(names(draft)).toEqual([""]);
  });

  it("forgets a comparison with one that is gone", () => {
    let draft = complete(["A", "B", "C"]);
    const [first] = draft.tracks;
    draft = changeTrack({ ...draft, at: 2 }, { compareWith: { kind: "track", id: first!.id } });
    draft = removeEnvironment({ ...draft, at: 0 });
    expect(draft.tracks[1]!.compareWith).toEqual({ kind: "before" });
  });

  it("compares with the one before, a chosen one or none", () => {
    const { tracks } = inputOf(complete(["A", "B", "C"]));
    const app: ReleaseApp = { id: "a", name: "booking", serverId: null, runAs: { with: "sudoSu", user: "root" }, shareId: null, needsReview: false, tracks: tracks };
    const [a, b, c] = app.tracks;
    expect(comparedWith(app, a!)).toBeUndefined();
    expect(comparedWith(app, c!)).toBe(b);
    expect(comparedWith(app, { ...c!, compareWith: { kind: "track", id: a!.id } })).toBe(a);
    expect(comparedWith(app, { ...c!, compareWith: { kind: "nothing" } })).toBeUndefined();
  });

  it("says what is missing and where", () => {
    const draft = complete(["Dev", "UAT", "Live"]);
    const third = { ...draft, at: 2 };
    expect(findProblem(changeTrack(third, { name: "dev " }), text)).toMatchObject({ at: 2 });
    expect(findProblem(changeTrack(third, { branch: "" }), text)).toMatchObject({ at: 2, openStep: null });
    expect(findProblem(change(third, 3, { targets: [] }), text)).toMatchObject({ at: 2, openStep: 3 });
    expect(findProblem(change(third, 3, { targets: [target("x", "")] }), text)).toMatchObject({ at: 2, openStep: 3 });
    expect(findProblem(change(third, 3, { image: "registry.example.com/other" }), text)).toMatchObject({ openStep: 3 });
    expect(findProblem(change(third, 1, { command: " " }), text)).toMatchObject({ openStep: 1 });
  });
});

describe("steps", () => {
  it("fills in commands and follows the image from step to step", () => {
    const draft = change(complete([""]), 3, { image: "registry.example.com/live", how: "copy" });
    const [track] = draft.tracks;
    expect(stepCommand(track!, 1, "2.0.1")).toBe("docker build -t registry.example.com:5555/team/app/0:2.0.1 .");
    expect(imageAt(track!, 2)).toBe("registry.example.com:5555/team/app/0");
    expect(imageAt(track!, 3)).toBe("registry.example.com/live");
    const input = inputOf(draft);
    expect(input.tracks[0]!.steps[3]).toMatchObject({ image: { name: "registry.example.com/live", how: "copy" } });
    const saved: ReleaseApp = { id: "a", ...input, needsReview: false, tracks: input.tracks };
    expect(inputOf(draftOf(saved, null))).toEqual(input);
  });

  it("signs in to every server it runs on, once", () => {
    const { tracks } = inputOf(change(complete([""]), 1, { serverId: "other" }));
    expect(releaseServers({ serverId: "build" }, tracks[0]!)).toEqual(["build", "other"]);
  });

  it("shows output as a terminal would", () => {
    expect(plainOutput("a\x1b[31mred\x1b[0m\r\n10%\r50%\r100%\nlast\n")).toEqual(["ared", "100%", "last"]);
  });

  it("finds where a command sends data", () => {
    expect(sendsTo("curl https://a.example.com/x https://a.example.com/y http://b.example.com:81")).toEqual(["a.example.com", "b.example.com:81"]);
  });
});

describe("a file from the team", () => {
  const shared = { cluster: "main", namespace: "dev", workloadKind: "deployment" as const, name: "app", container: null };
  const file: SharedApp = {
    format: "nex-remote-release",
    version: 1,
    shareId: "s",
    name: "booking",
    server: "ci",
    environments: ["Dev", "UAT", "Live"].map((name) => ({
      name,
      folder: "~/booking",
      branch: "main",
      image: "registry.example.com/app",
      tagRule: "next",
      compareWith: name === "Live" ? "Dev" : null,
      steps: [
        { kind: "pull" },
        { kind: "command", name: null, command: "make test", server: name === "UAT" ? "tests" : null },
        { kind: "deploy", targets: [shared], auto: false, image: null },
      ],
    })),
  };
  const review: Review = { file, old: null, serverId: null, servers: {}, targets: {} };

  it("needs every server and workload before it can be accepted", () => {
    expect(sharedServers(file)).toEqual(["tests"]);
    expect(isReviewComplete(review)).toBe(false);
    const done = { ...review, serverId: "build", servers: { tests: "t" }, targets: { [sharedKey(shared)]: target("dev") } };
    expect(acceptedInput({ ...done, file: { ...file, runAs: { with: "su", user: "root" } } }).runAs).toEqual({ with: "su", user: "root" });
    expect(isReviewComplete(done)).toBe(true);
    const { tracks } = acceptedInput(done);
    expect(tracks[1]!.steps[1]).toMatchObject({ serverId: "t" });
    expect(tracks[2]!.compareWith).toEqual({ kind: "track", id: tracks[0]!.id });
    expect(tracks[2]!.steps[2]).toMatchObject({ targets: [target("dev")] });
    expect(isReviewComplete({ ...done, targets: { [sharedKey(shared)]: target("dev", "") } })).toBe(false);
  });

  it("points out only what changed", () => {
    const done = { ...review, serverId: "build", servers: { tests: "t" }, targets: { [sharedKey(shared)]: target("dev") } };
    const old = acceptedInput(done).tracks[0] as Track;
    const [dev] = file.environments;
    const lines = (next: typeof dev) => reviewLines(next!, old, () => "ci", text).map(({ now, before }) => isSameLine(now, before));
    expect(lines(dev)).toEqual([true, true, true]);
    const steps = dev!.steps.map((step) => (step.kind === "command" ? { ...step, command: "make all" } : step));
    expect(lines({ ...dev!, steps })).toEqual([true, false, true]);
    expect(lines({ ...dev!, steps: dev!.steps.slice(0, 2) })).toEqual([true, true, false]);
  });
});
