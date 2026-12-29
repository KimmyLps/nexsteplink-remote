// What runs in Rancher, and changing the version of it. Rust talks to Rancher and follows the pods.
import { useEffect } from "react";
import type { Environment } from "../ipc/bindings/Environment";
import type { ErrorCode } from "../ipc/bindings/ErrorCode";
import type { RancherConnect } from "../ipc/bindings/RancherConnect";
import type { RancherView } from "../ipc/bindings/RancherView";
import type { Rollout } from "../ipc/bindings/Rollout";
import type { Workload } from "../ipc/bindings/Workload";
import type { WorkloadChange } from "../ipc/bindings/WorkloadChange";
import type { WorkloadKey } from "../ipc/bindings/WorkloadKey";
import { asAppError, ipc } from "../ipc/client";
import { imageVersion, keyText, placeText, shortVersion } from "../lib/images";
import { attempt } from "./errors";
import { get, say, set, tr, useStore, type State } from "./store";

/** Someone else may change what runs. */
const REFRESH_MS = 15_000;
const NEEDS_TOKEN: ReadonlySet<ErrorCode> = new Set<ErrorCode>(["RANCHER_TOKEN_REJECTED", "RANCHER_TOKEN_REQUIRED"]);

function without<T>(items: Record<string, T>, isGone: (key: string) => boolean): Record<string, T> {
  return Object.fromEntries(Object.entries(items).filter(([key]) => !isGone(key)));
}

export async function loadRanchers(): Promise<void> {
  set({ ranchers: await ipc.listRanchers() });
  await loadRollouts();
}

export async function loadRollouts(): Promise<void> {
  const rollouts = await ipc.listRollouts();
  set({ rollouts: Object.fromEntries(rollouts.map((rollout) => [keyText(rollout.workload), rollout])) });
}

/* Reading */

function noteError(key: string, reason: unknown): void {
  set(({ rancherErrors }) => ({ rancherErrors: { ...rancherErrors, [key]: asAppError(reason) } }));
}

function clearError(...keys: string[]): void {
  set(({ rancherErrors }) =>
    keys.some((key) => rancherErrors[key]) ? { rancherErrors: without(rancherErrors, (key) => keys.includes(key)) } : {},
  );
}

/** Also chooses a cluster for the page when none is. */
export async function loadClusters(rancherId: string): Promise<void> {
  try {
    const clusters = await ipc.listClusters(rancherId);
    clearError(rancherId);
    set((state) => {
      const first = clusters.find(({ isReady }) => isReady) ?? clusters[0];
      const place = first && placeText({ rancherId, cluster: first.id });
      return {
        clusters: { ...state.clusters, [rancherId]: clusters },
        rancherPlace: state.rancherPlace ?? place ?? null,
      };
    });
  } catch (reason) {
    noteError(rancherId, reason);
  }
}

const reading = new Map<string, Promise<void>>();

/** Reads once however many ask for it at the same time. */
export function loadPlace(place: string): Promise<void> {
  const [rancherId = "", cluster = ""] = place.split("/");
  const current = reading.get(place);
  if (current) return current;
  const work = ipc
    .loadCluster(rancherId, cluster)
    .then(
      (contents) => {
        clearError(place, rancherId);
        set((state) => ({ clusterContents: { ...state.clusterContents, [place]: contents } }));
      },
      (reason) => noteError(place, reason),
    )
    .finally(() => reading.delete(place));
  reading.set(place, work);
  return work;
}

/** After a change of our own, when an answer that is on its way may be from before it. */
async function reloadPlace(place: string): Promise<void> {
  await reading.get(place);
  await loadPlace(place);
}

/** Keeps the contents of these clusters fresh while something on screen shows them. */
export function usePlaces(places: string[]): void {
  const wanted = [...new Set(places)].sort().join(" ");
  useEffect(() => {
    const all = wanted.split(" ").filter(Boolean);
    const read = () => {
      const { ranchers, rancherErrors } = get();
      for (const place of all) {
        const id = place.split("/")[0]!;
        // Asking again with a refused token changes nothing, and could lock the account.
        const isRefused = rancherErrors[place] && NEEDS_TOKEN.has(rancherErrors[place].code);
        if (!isRefused && !document.hidden && ranchers.some((rancher) => rancher.id === id)) void loadPlace(place);
      }
    };
    read();
    const timer = setInterval(read, REFRESH_MS);
    return () => clearInterval(timer);
  }, [wanted]);
}

/** Lists the clusters of every Rancher. */
export function useClusters(): void {
  const ids = useStore((state) => state.ranchers.map(({ id }) => id).join(" "));
  useEffect(() => {
    for (const id of ids.split(" ").filter(Boolean)) void loadClusters(id);
  }, [ids]);
}

export function findWorkload(state: State, key: WorkloadKey): Workload | undefined {
  const text = keyText(key);
  return state.clusterContents[placeText(key)]?.workloads.find((workload) => keyText(workload.key) === text);
}

/** `null` when nobody has marked the namespace. It counts as Production then. */
export function markOf(state: State, key: Pick<WorkloadKey, "rancherId" | "cluster" | "namespace">): Environment | null {
  const namespaces = state.clusterContents[placeText(key)]?.namespaces;
  return namespaces?.find(({ name }) => name === key.namespace)?.environment ?? null;
}

export function isProduction(environment: Environment | null): boolean {
  return environment === null || environment === "production";
}

export function clusterName({ clusters }: State, rancherId: string, cluster: string): string {
  return clusters[rancherId]?.find(({ id }) => id === cluster)?.name ?? cluster;
}

export function rancherHost(address: string): string {
  return address.replace(/^https:\/\//, "");
}

export function needsToken(state: State, rancher: RancherView): boolean {
  if (rancher.needsToken) return true;
  return Object.entries(state.rancherErrors).some(([key, { code }]) => key.startsWith(rancher.id) && NEEDS_TOKEN.has(code));
}

/* Connecting */

export async function connectRancher(request: RancherConnect): Promise<RancherView> {
  const saved = await ipc.connectRancher(request);
  set((state) => ({
    ranchers: state.ranchers.some(({ id }) => id === saved.id)
      ? state.ranchers.map((one) => (one.id === saved.id ? saved : one))
      : [...state.ranchers, saved],
    rancherErrors: without(state.rancherErrors, (key) => key.startsWith(saved.id)),
  }));
  await loadClusters(saved.id);
  return saved;
}

export function disconnectRancher({ id }: RancherView): Promise<boolean> {
  return attempt(async () => {
    await ipc.deleteRancher(id);
    const isGone = (key: string) => key.startsWith(id);
    set((state) => ({
      ranchers: state.ranchers.filter((one) => one.id !== id),
      clusters: without(state.clusters, isGone),
      clusterContents: without(state.clusterContents, isGone),
      rancherErrors: without(state.rancherErrors, isGone),
      rollouts: without(state.rollouts, isGone),
      rancherPlace: state.rancherPlace?.startsWith(id) ? null : state.rancherPlace,
      selectedWorkload: state.selectedWorkload?.startsWith(id) ? null : state.selectedWorkload,
    }));
    const next = get().ranchers[0];
    if (next) await loadClusters(next.id);
  });
}

export function markNamespaces(place: string, namespaces: string[], environment: Environment): Promise<boolean> {
  const [rancherId = "", cluster = ""] = place.split("/");
  return attempt(async () => {
    await ipc.markNamespaces(rancherId, cluster, namespaces, environment);
    set(({ clusterContents }) => {
      const contents = clusterContents[place];
      if (!contents) return {};
      const marked = contents.namespaces.map((one) => (namespaces.includes(one.name) ? { ...one, environment } : one));
      return { clusterContents: { ...clusterContents, [place]: { ...contents, namespaces: marked } } };
    });
  });
}

/* Changing */

export async function changeWorkload(request: WorkloadChange): Promise<void> {
  const place = placeText(request.workload);
  try {
    await ipc.changeWorkload(request);
    set({ selectedWorkload: keyText(request.workload) });
  } finally {
    void reloadPlace(place);
  }
}

/** A release tells about its own workloads. */
function isPartOfRelease({ releaseRuns }: State, rollout: Rollout): boolean {
  return Object.values(releaseRuns).some(
    ({ state, planned }) =>
      (state === "deploying" || state === "goingBack") &&
      planned.some(({ target }) => keyText(target.workload) === keyText(rollout.workload)),
  );
}

export function rolloutUpdated(rollout: Rollout): void {
  const key = keyText(rollout.workload);
  const before = get().rollouts[key];
  set(({ rollouts }) => ({ rollouts: { ...rollouts, [key]: rollout } }));
  if (before && before.state === rollout.state && before.startedAt === rollout.startedAt) return;
  void reloadPlace(placeText(rollout.workload));
  if (rollout.state !== "done" || isPartOfRelease(get(), rollout)) return;
  const { name } = rollout.workload;
  const version = shortVersion(imageVersion(rollout.to));
  say(
    rollout.kind === "restart"
      ? tr(`รีสตาร์ต ${name} ครบแล้ว`, `${name} has restarted`)
      : tr(`${name} ใช้ ${version} ครบทุก pod แล้ว`, `${name} now runs ${version} on every pod`),
  );
}

export function dismissRollout(rollout: Rollout): void {
  const key = keyText(rollout.workload);
  set(({ rollouts }) => ({ rollouts: without(rollouts, (one) => one === key) }));
  void ipc.dismissRollout(rollout.workload);
}

/** Opens a workload on the Rancher page. */
export function showWorkload(key: WorkloadKey): void {
  set({ screen: "rancher", rancherPlace: placeText(key), selectedWorkload: keyText(key), palette: false });
}
