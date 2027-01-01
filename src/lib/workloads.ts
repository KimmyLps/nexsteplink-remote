// Workloads in the order people look for them: by namespace, then by name.
import type { Pod } from "../ipc/bindings/Pod";
import type { WorkloadKey } from "../ipc/bindings/WorkloadKey";

/** One namespace of one cluster. Two clusters can have a namespace of the same name. */
export const groupOf = ({ rancherId, cluster, namespace }: WorkloadKey) => JSON.stringify([rancherId, cluster, namespace]);

type Group = [WorkloadKey, ...WorkloadKey[]];

export function groupWorkloads(workloads: { key: WorkloadKey }[]): Group[] {
  const groups = new Map<string, Group>();
  for (const { key } of workloads) {
    const group = groups.get(groupOf(key));
    if (group) group.push(key);
    else groups.set(groupOf(key), [key]);
  }
  const sorted = [...groups.values()].sort(([a], [b]) => a.namespace.localeCompare(b.namespace) || groupOf(a).localeCompare(groupOf(b)));
  for (const group of sorted) group.sort((a, b) => a.name.localeCompare(b.name));
  return sorted;
}

/** The pod to open instead of one that is gone: a ready one of the newest version if there is one. */
export function podToTry(pods: Pod[]): string {
  const ready = pods.filter(({ isReady }) => isReady);
  return (ready.find(({ isNew }) => isNew) ?? ready[0])?.name ?? "";
}
