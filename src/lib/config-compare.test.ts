import { expect, test } from "vitest";
import type { ConfigRow } from "../ipc/bindings/ConfigRow";
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import type { Step } from "../ipc/bindings/Step";
import { configPlaces, missingText, placeBefore, sortRows } from "./config-compare";

const deploy = (...targets: string[]): Step => ({
  kind: "deploy",
  auto: false,
  image: null,
  watch: null,
  targets: targets.map((text) => {
    const [namespace, name] = text.split("/") as [string, string];
    return { container: null, workload: { rancherId: "r", cluster: "c", namespace, kind: "deployment", name } };
  }),
});

const app = (...tracks: [string, Step[]][]) =>
  ({ id: "a", name: "booking", tracks: tracks.map(([name, steps]) => ({ id: name, name, steps })) }) as unknown as ReleaseApp;

const before = (setup: ReleaseApp, place: string) => {
  const places = configPlaces(setup);
  const own = places.find(({ target: { workload } }) => `${workload.namespace}/${workload.name}` === place)!;
  const found = placeBefore(places, own.id)?.target.workload;
  return found && `${found.namespace}/${found.name}`;
};

test("each workload is compared with the same one in the environment before", () => {
  const setup = app(["UAT", [deploy("uat/web", "uat/worker")]], ["Production", [deploy("prod/web", "prod/worker")]]);
  expect(before(setup, "prod/web")).toBe("uat/web");
  expect(before(setup, "prod/worker")).toBe("uat/worker");
  expect(before(setup, "uat/web")).toBeUndefined();
});

test("names that hold the environment go by their turn", () => {
  const setup = app(["", [deploy("uat/web-uat", "uat/worker-uat"), deploy("prod/web-prod", "prod/worker-prod")]]);
  expect(before(setup, "prod/web-prod")).toBe("uat/web-uat");
  expect(before(setup, "prod/worker-prod")).toBe("uat/worker-uat");
  const three = app(["", [deploy("dev/app"), deploy("uat/app-uat"), deploy("prod/app-prod")]]);
  expect(before(three, "prod/app-prod")).toBe("uat/app-uat");
});

const row = (name: string, more: Partial<ConfigRow>): ConfigRow => ({
  id: name,
  name,
  what: "variable",
  source: { kind: "workload" },
  isSecret: false,
  left: { kind: "value", text: "1" },
  right: { kind: "none" },
  finding: "missing",
  warning: null,
  mark: "",
  isKept: false,
  needsLook: true,
  ...more,
});

test("what is missing is copied with secrets left blank, and comes first in the list", () => {
  const rows = [
    row("SAME", { finding: "same", needsLook: false }),
    row("SANDBOX", { finding: "same", warning: "testSystem" }),
    row("JWT", { isSecret: true, left: { kind: "hidden" } }),
    row("TIMEOUT", {}),
    row("OLD", { isKept: true, needsLook: false }),
  ];
  expect(missingText(rows)).toBe("JWT=\nTIMEOUT=1");
  expect(sortRows(rows).map(({ name }) => name)).toEqual(["JWT", "OLD", "TIMEOUT", "SANDBOX", "SAME"]);
});
