// Shells in pods. They are terminals like any other, except that a pod can be replaced under them.
import type { Environment } from "../ipc/bindings/Environment";
import type { Pod } from "../ipc/bindings/Pod";
import type { PodTarget } from "../ipc/bindings/PodTarget";
import type { WorkloadKey } from "../ipc/bindings/WorkloadKey";
import { ipc } from "../ipc/client";
import { podToTry } from "../lib/workloads";
import { markOf } from "./rancher";
import { addTab, connect, newPane } from "./sessions";
import { get, patchPane, say, set, tr, type Pane, type State } from "./store";

/** The environment a pod's namespace is marked with. `null` when nobody has marked it. */
export function paneMark(state: State, { pod }: Pane): Environment | null {
  return pod && markOf(state, pod.workload);
}

function open(target: PodTarget): void {
  const pane = newPane(null, "terminal", null, target);
  addTab(`${target.workload.name} pod`, [pane]);
  void connect(pane.id);
}

/** Opens a shell, after asking for the container when there are several. */
export function openPodShell(workload: WorkloadKey, { name, containers }: Pod): void {
  const target = { workload, pod: name };
  const only = containers.length === 1 ? containers[0] : undefined;
  if (only) open({ ...target, container: only.name });
  else set({ dialog: { kind: "podShell", target, containers, paneId: null } });
}

/** Another container of the same pod, in the same pane. */
export async function pickContainer(paneId: string): Promise<void> {
  const target = get().panes[paneId]?.pod;
  if (!target) return;
  const detail = await ipc.readWorkload(target.workload).catch(() => null);
  const containers = detail?.pods.find(({ name }) => name === target.pod)?.containers ?? detail?.workload.containers ?? [];
  if (containers.length > 1) return set({ dialog: { kind: "podShell", target, containers, paneId } });
  say(tr("pod นี้มี container เดียว", "This pod has only one container"));
}

export function containerPicked(target: PodTarget, paneId: string | null): void {
  set({ dialog: null });
  if (paneId && get().panes[paneId]) reopen(paneId, target);
  else open(target);
}

export function reopen(paneId: string, target: PodTarget): void {
  patchPane(paneId, { pod: target, replacedBy: null, knowsPodFiles: false });
  void connect(paneId);
}

/** A shell closes a moment before its pod is gone, and the new pod takes a moment to run. */
const LOOK_AGAIN_MS = [1500, 4000, 10_000];

/** Finds out whether a shell ended because its pod is gone, and which pod runs instead. */
export async function findReplacement(paneId: string): Promise<void> {
  const target = get().panes[paneId]?.pod;
  if (!target) return;
  const isWaiting = () => {
    const pane = get().panes[paneId];
    return pane?.pod === target && (pane.status === "closed" || pane.status === "failed");
  };
  for (const wait of [0, ...LOOK_AGAIN_MS]) {
    await new Promise((resolve) => setTimeout(resolve, wait));
    if (!isWaiting()) return;
    const detail = await ipc.readWorkload(target.workload).catch(() => null);
    if (!detail || !isWaiting()) return;
    if (detail.pods.some(({ name, status }) => name === target.pod && status !== "Terminating")) continue;
    const replacedBy = podToTry(detail.pods.filter(({ name }) => name !== target.pod));
    patchPane(paneId, { replacedBy });
    if (replacedBy) return;
  }
}
