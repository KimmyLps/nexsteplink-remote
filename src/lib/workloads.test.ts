import { expect, test } from "vitest";
import type { WorkloadKey } from "../ipc/bindings/WorkloadKey";
import { groupWorkloads, podToTry } from "./workloads";

const workload = (cluster: string, namespace: string, name: string): { key: WorkloadKey } => ({
  key: { rancherId: "r", cluster, namespace, kind: "deployment", name },
});

test("workloads are grouped by namespace, and a namespace of another cluster stays apart", () => {
  const groups = groupWorkloads([
    workload("a", "storage-system", "storage-manager"),
    workload("a", "booking", "booking-web"),
    workload("b", "booking", "booking-web"),
    workload("a", "storage-system", "storage-driver"),
  ]);
  expect(groups.map((keys) => [keys[0].cluster, keys[0].namespace, ...keys.map(({ name }) => name)])).toEqual([
    ["a", "booking", "booking-web"],
    ["b", "booking", "booking-web"],
    ["a", "storage-system", "storage-driver", "storage-manager"],
  ]);
});

test("a shell moves to a pod that is ready, of the newest version if it can", () => {
  const pod = (name: string, isReady: boolean, isNew: boolean) =>
    ({ name, isReady, isNew, status: "Running", message: null, restarts: 0, containers: [], lastEnd: null });
  expect(podToTry([pod("old", true, false), pod("starting", false, true), pod("new", true, true)])).toBe("new");
  expect(podToTry([pod("old", true, false), pod("starting", false, true)])).toBe("old");
  expect(podToTry([pod("starting", false, true)])).toBe("");
});
