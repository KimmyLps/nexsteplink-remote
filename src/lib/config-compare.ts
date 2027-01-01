// Which environments of a release setup can be compared, and how a difference is told.
import type { ConfigRow } from "../ipc/bindings/ConfigRow";
import type { DeployTarget } from "../ipc/bindings/DeployTarget";
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import { keyText } from "./images";

/** One workload that a setup deploys to. */
export interface ConfigPlace {
  id: string;
  target: DeployTarget;
  trackId: string;
  /** The environment's own name, where the setup gives it one and it goes to one place only. */
  name: string;
}

export const placeId = ({ workload, container }: DeployTarget): string => `${keyText(workload)} ${container ?? ""}`;

/** Every place once, in the order of the setup, which goes from testing to Production. */
export function configPlaces(app: ReleaseApp): ConfigPlace[] {
  const places = new Map<string, ConfigPlace>();
  for (const track of app.tracks) {
    const deploys = track.steps.flatMap((step) => (step.kind === "deploy" ? [step] : []));
    for (const target of deploys.flatMap(({ targets }) => targets)) {
      const id = placeId(target);
      if (!places.has(id)) places.set(id, { id, target, trackId: track.id, name: deploys.length === 1 ? track.name : "" });
    }
  }
  return [...places.values()];
}

/** Where the same program runs in the environment before. */
export function placeBefore(places: ConfigPlace[], id: string): ConfigPlace | undefined {
  const index = places.findIndex((place) => place.id === id);
  const own = places[index]?.target;
  if (!own) return undefined;
  const isElsewhere = ({ target: { workload } }: ConfigPlace) =>
    workload.namespace !== own.workload.namespace || workload.cluster !== own.workload.cluster || workload.rancherId !== own.workload.rancherId;
  const before = places.slice(0, index).filter(isElsewhere).reverse();
  const isSame = ({ target }: ConfigPlace) => target.workload.name === own.workload.name && target.container === own.container;
  // Names often hold the environment, as in `booking-uat`, so the last resort is what comes just before.
  const siblings = places.filter((place) => !isElsewhere(place));
  return before.find(isSame) ?? (siblings.length > 1 ? sameTurn(before, siblings.findIndex((place) => place.id === id)) : before[0]);
}

/** The third workload of one environment goes with the third of the other. */
function sameTurn(before: ConfigPlace[], turn: number): ConfigPlace | undefined {
  const namespace = before[0]?.target.workload.namespace;
  return before.filter(({ target }) => target.workload.namespace === namespace).reverse()[turn];
}

export type ConfigFilter = "need" | "kept" | "same" | "all";

/** What a row counts as, next to "all". */
export function groupOfRow({ needsLook, finding }: ConfigRow): "need" | "kept" | "same" {
  if (needsLook) return "need";
  return finding === "same" ? "same" : "kept";
}

const isMissing = ({ needsLook, finding }: ConfigRow) => needsLook && finding === "missing";

export const missingRows = (rows: ConfigRow[]): ConfigRow[] => rows.filter(isMissing);

/** The worst first. */
export function sortRows(rows: ConfigRow[]): ConfigRow[] {
  const rank = (row: ConfigRow) => {
    if (row.finding === "missing") return 0;
    if (row.warning) return 1;
    return { different: 2, extra: 3, unknown: 4, same: 5 }[row.finding];
  };
  return [...rows].sort((one, other) => rank(one) - rank(other) || one.name.localeCompare(other.name));
}

/** Lines to fill in. What is secret stays blank. */
export function missingText(rows: ConfigRow[]): string {
  return missingRows(rows)
    .filter(({ what }) => what === "variable")
    .map(({ name, left }) => `${name}=${left.kind === "value" && !left.text.includes("\n") ? left.text : ""}`)
    .join("\n");
}
