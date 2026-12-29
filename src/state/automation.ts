// Commands on connecting, saved tunnels and folder pairs. Rust owns them; this mirrors what it reports.
import type { OnConnect } from "../ipc/bindings/OnConnect";
import type { SyncRun } from "../ipc/bindings/SyncRun";
import type { TunnelStatus } from "../ipc/bindings/TunnelStatus";
import { ipc } from "../ipc/client";
import { set } from "./store";

const byServer = (all: OnConnect[]) => Object.fromEntries(all.map((one) => [one.serverId, one]));

/** Also after servers were deleted or imported, which takes theirs away or brings some. */
export async function loadAutomation(): Promise<void> {
  const [onConnect, tunnels, syncPairs] = await Promise.all([ipc.listOnConnect(), ipc.listTunnels(), ipc.listSyncPairs()]);
  set({ onConnect: byServer(onConnect), tunnels, syncPairs });
  await loadRunning();
}

/** What is running now, for when events were missed or came before anyone listened. */
export async function loadRunning(): Promise<void> {
  const [statuses, runs] = await Promise.all([ipc.tunnelStatuses(), ipc.syncRuns()]);
  set({
    tunnelStatuses: Object.fromEntries(statuses.map((status) => [status.tunnelId, status])),
    syncRuns: Object.fromEntries(runs.map((run) => [run.pairId, run])),
  });
}

export async function saveOnConnect(value: OnConnect): Promise<void> {
  const saved = await ipc.saveOnConnect(value);
  set(({ onConnect }) => ({ onConnect: { ...onConnect, [saved.serverId]: saved } }));
}

export function tunnelUpdated(status: TunnelStatus): void {
  set(({ tunnelStatuses }) => ({ tunnelStatuses: { ...tunnelStatuses, [status.tunnelId]: status } }));
}

export function syncUpdated(run: SyncRun): void {
  set(({ syncRuns }) => ({ syncRuns: { ...syncRuns, [run.pairId]: run } }));
}
