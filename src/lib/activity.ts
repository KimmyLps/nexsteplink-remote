import type { Activity } from "../ipc/bindings/Activity";

export const DAYS = 30;

export interface DaySummary {
  connected: number;
  failed: number;
}

export interface ServerActivity {
  /** Oldest day first, ending today. */
  days: DaySummary[];
  connected: number;
  failed: number;
  /** Milliseconds each successful connection took, oldest first. */
  latencies: number[];
  last: number | null;
}

export function summarise(activity: Activity[], now = new Date()): Map<string, ServerActivity> {
  const today = Date.UTC(now.getFullYear(), now.getMonth(), now.getDate());
  const servers = new Map<string, ServerActivity>();
  // Newest first, as Rust returns them.
  for (const { serverId, startedAt, latencyMs, failed } of activity) {
    let summary = servers.get(serverId);
    if (!summary) {
      const days = Array.from({ length: DAYS }, () => ({ connected: 0, failed: 0 }));
      summary = { days, connected: 0, failed: 0, latencies: [], last: null };
      servers.set(serverId, summary);
    }
    const at = new Date(startedAt);
    const age = Math.round((today - Date.UTC(at.getFullYear(), at.getMonth(), at.getDate())) / 86_400_000);
    const day = summary.days[DAYS - 1 - age];
    const outcome = failed ? "failed" : "connected";
    if (day) day[outcome]++;
    summary[outcome]++;
    if (!failed) {
      summary.last ??= startedAt;
      if (latencyMs !== null) summary.latencies.unshift(latencyMs);
    }
  }
  return servers;
}
