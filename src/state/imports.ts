// Adding servers from the files of other programs.
import type { ImportChoice } from "../ipc/bindings/ImportChoice";
import { ipc } from "../ipc/client";
import { loadAutomation } from "./automation";
import { refreshCatalog } from "./data";
import { attempt } from "./errors";
import { wayTo } from "../lib/jumps";
import { serverCount } from "./organise";
import { get, say, set, tr } from "./store";

async function reload(): Promise<void> {
  await refreshCatalog();
  await loadAutomation();
}

/** Takes the servers away again, with the groups made for them. */
async function undo(serverIds: string[], groupIds: string[]): Promise<void> {
  // Those that others are reached through go last.
  const { servers: all } = get();
  const depth = (id: string) => wayTo(all, id).length;
  const ordered = [...serverIds].sort((a, b) => depth(b) - depth(a));
  for (const id of ordered) await ipc.deleteServer(id);
  for (const id of groupIds) await ipc.deleteGroup(id);
  await reload();
  const { servers, selectedServer } = get();
  if (!servers.some((server) => server.id === selectedServer)) set({ selectedServer: servers[0]?.id ?? null });
}

export async function importServers(choices: ImportChoice[]): Promise<void> {
  const before = new Set(get().groups.map((group) => group.id));
  const added = await ipc.addImport(choices);
  await reload();
  const groupIds = get().groups.flatMap((group) => (before.has(group.id) ? [] : group.id));
  set({
    screen: "servers",
    environment: "all",
    tagFilter: new Set(),
    collapsedGroups: new Set(),
    selectedServer: added[0] ?? null,
  });
  say(tr(`นำเข้า ${added.length} เครื่องแล้ว`, `Imported ${serverCount(added.length)}`), () => void attempt(() => undo(added, groupIds)));
}
