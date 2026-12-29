import type { FileState } from "../ipc/bindings/FileState";
import type { SyncChoice } from "../ipc/bindings/SyncChoice";
import type { SyncRow } from "../ipc/bindings/SyncRow";
import type { TransferDirection } from "../ipc/bindings/TransferDirection";

/** `older` means that the destination has the newer copy, and `extra` that only the destination has the file. */
export type Difference = "new" | "changed" | "older" | "extra";

export interface SyncFile {
  path: string;
  difference: Difference;
  source: FileState | null;
  destination: FileState | null;
  ticked: boolean;
}

/**
 * What a run in this direction would do with each file. `picks` are the ticks the user changed, and files to
 * delete are only ticked while `deletes` is on.
 */
export function syncFiles(rows: SyncRow[], direction: TransferDirection, picks: Record<string, boolean>, deletes: boolean): SyncFile[] {
  const uploads = direction === "upload";
  return rows.map(({ path, local, remote, newer }) => {
    const [source, destination] = uploads ? [local, remote] : [remote, local];
    let difference: Difference = "changed";
    if (!destination) difference = "new";
    else if (!source) difference = "extra";
    else if (newer === (uploads ? "remote" : "local")) difference = "older";
    const ticked = difference === "extra" ? deletes && (picks[path] ?? true) : (picks[path] ?? difference !== "older");
    return { path, difference, source, destination, ticked };
  });
}

export function choiceOf(files: SyncFile[]): SyncChoice {
  const ticked = files.filter((file) => file.ticked);
  return {
    copy: ticked.filter(({ difference }) => difference !== "extra").map(({ path }) => path),
    delete: ticked.filter(({ difference }) => difference === "extra").map(({ path }) => path),
  };
}
