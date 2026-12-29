// Names of container images, as in `src-tauri/src/domain/image.rs`, and what tells workloads apart.
import type { DeployTarget } from "../ipc/bindings/DeployTarget";
import type { Workload } from "../ipc/bindings/Workload";
import type { WorkloadContainer } from "../ipc/bindings/WorkloadContainer";
import type { WorkloadDetail } from "../ipc/bindings/WorkloadDetail";
import type { WorkloadKey } from "../ipc/bindings/WorkloadKey";

/** Splits `registry.example.com:5555/app:1.8.2`. The registry's port is not a tag. */
export function splitImage(image: string): { name: string; version: string } {
  const [rest = "", digest] = image.split("@");
  const colon = rest.lastIndexOf(":");
  if (colon > rest.lastIndexOf("/")) return { name: rest.slice(0, colon), version: rest.slice(colon + 1) };
  return { name: rest, version: digest ?? "latest" };
}

export const imageVersion = (image: string): string => splitImage(image).version;

/** A digest is too long to read. */
export function shortVersion(version: string): string {
  return version.startsWith("sha256:") ? version.slice(0, 19) : version;
}

export function isTag(text: string): boolean {
  return /^\w[\w.-]{0,127}$/.test(text);
}

export function isImageName(text: string): boolean {
  return /^[A-Za-z0-9][\w.:-]*(\/[A-Za-z0-9][\w.:-]*)*$/.test(text) && !/:[^/]*$/.test(text);
}

export function keyText({ rancherId, cluster, namespace, kind, name }: WorkloadKey): string {
  return [rancherId, cluster, namespace, kind, name].join("/");
}

export function placeText({ rancherId, cluster }: Pick<WorkloadKey, "rancherId" | "cluster">): string {
  return `${rancherId}/${cluster}`;
}

/** The container a target is about: the only one when it names none. */
export function containerOf(workload: Workload | undefined, container: string | null): WorkloadContainer | undefined {
  if (!workload) return undefined;
  return container ? workload.containers.find(({ name }) => name === container) : workload.containers[0];
}

export function targetName({ workload, container }: DeployTarget): string {
  return `${workload.namespace} / ${workload.name}${container ? ` (${container})` : ""}`;
}

/** Images this container ran before, newest first, each once. */
export function earlierVersions(detail: WorkloadDetail | null, container: string | undefined): { image: string; at: string | null }[] {
  if (!detail) return [];
  const imageIn = (containers: { name: string; image: string }[]) => containers.find(({ name }) => name === container)?.image;
  const now = imageIn(detail.workload.containers);
  const all = new Map<string, string | null>();
  for (const { containers, createdAt } of detail.revisions) {
    const image = imageIn(containers);
    if (image && image !== now && !all.has(image)) all.set(image, createdAt);
  }
  return [...all].map(([image, at]) => ({ image, at }));
}
