// Loading and saving what Rust stores.
import type { AppSettings } from "../ipc/bindings/AppSettings";
import type { WorkspaceTab } from "../ipc/bindings/WorkspaceTab";
import { ipc } from "../ipc/client";
import { fontsLoaded, terminalFont } from "../lib/fonts";
import { loadAutomation } from "./automation";
import { loadLeft } from "./kept";
import { attempt } from "./errors";
import { startMonitoring } from "./monitor";
import { loadLogSets } from "./logs";
import { loadNotes } from "./notify";
import { loadRanchers } from "./rancher";
import { loadReleases } from "./release";
import { loadDestinations } from "./destinations";
import { loadVpns } from "./vpns";
import { watchForUpdates } from "./updates";
import { checkVault, handleEvent, newPane } from "./sessions";
import { get, set, useStore, type Pane, type State, type Tab } from "./store";

export async function loadActivity(): Promise<void> {
  const activity = await ipc.loadActivity().catch(() => null);
  if (activity) set({ activity });
}

export async function refreshCatalog(): Promise<void> {
  set(await ipc.loadCatalog());
}

function restoreTabs(saved: WorkspaceTab[], servers: Set<string>): Pick<State, "tabs" | "panes"> {
  const tabs: Tab[] = [];
  const panes: Record<string, Pane> = {};
  for (const { id, tabType, title, serverId, config } of saved) {
    const restored =
      tabType === "sftp"
        ? [newPane(serverId, "files", config.path)]
        : config.panes.map((server, index) => ({ ...newPane(server, "terminal"), kept: config.kept[index] ?? null }));
    const usable = restored.filter(
      (pane) => (pane.serverId === null ? pane.kind === "terminal" : servers.has(pane.serverId)),
    );
    if (!usable.length) continue;
    for (const pane of usable) panes[pane.id] = pane;
    tabs.push({ id, title, panes: usable.map((pane) => pane.id), focus: usable[0]!.id });
  }
  return { tabs, panes };
}

function savedTabs({ tabs, panes }: State): WorkspaceTab[] {
  return tabs.flatMap(({ id, title, panes: ids }) => {
    // Pods come and go, so their shells aren't brought back. A file would have to be read again.
    const contents = ids.flatMap((id) => panes[id] ?? []).filter(({ pod, kind }) => !pod && kind !== "edit");
    if (!contents.length) return [];
    const first = contents[0];
    const isFiles = first?.kind === "files";
    return {
      id,
      title,
      serverId: first?.serverId ?? null,
      tabType: isFiles ? "sftp" : first?.serverId === null ? "local_terminal" : "terminal",
      config: {
        version: 1,
        path: isFiles ? first.folder : null,
        panes: isFiles ? [] : contents.map((pane) => pane.serverId),
        kept: isFiles ? [] : contents.map((pane) => pane.kept),
      },
    };
  });
}

function saveTabsOnChange(): void {
  let saved = JSON.stringify(savedTabs(get()));
  let timer: ReturnType<typeof setTimeout> | undefined;
  useStore.subscribe((state, previous) => {
    if (state.tabs === previous.tabs && state.panes === previous.panes) return;
    clearTimeout(timer);
    timer = setTimeout(() => {
      const tabs = savedTabs(get());
      const next = JSON.stringify(tabs);
      if (next === saved) return;
      saved = next;
      void attempt(() => ipc.saveWorkspace(tabs));
    }, 400);
  });
}

export async function start(): Promise<void> {
  await ipc.onEvent(handleEvent);
  // Left behind when the page reloads: nothing on screen can reach them any more.
  const [orphans, catalog, settings, snippets, workspace, hostKeys, transfers] = await Promise.all([
    ipc.listSessions(),
    ipc.loadCatalog(),
    ipc.loadSettings(),
    ipc.listSnippets(),
    ipc.loadWorkspace(),
    ipc.listHostKeys(),
    ipc.listTransfers(),
  ]);
  // Terminals measure their font as soon as they open.
  await fontsLoaded(terminalFont(settings.terminal.fontFamily));
  orphans.forEach((session) => void ipc.closeTerminal(session.id));
  const { servers } = catalog;
  const restored = restoreTabs(workspace, new Set(servers.map((server) => server.id)));
  set({
    ...restored,
    ...catalog,
    settings,
    snippets,
    hostKeys,
    transfers: Object.fromEntries(transfers.map((job) => [job.id, job])),
    activeTab: restored.tabs[0]?.id ?? null,
    selectedServer: servers[0]?.id ?? null,
    selectedSnippet: snippets[0]?.id ?? null,
    loaded: true,
  });
  saveTabsOnChange();
  void loadActivity();
  void checkVault();
  void attempt(loadLogSets);
  void attempt(loadNotes);
  void attempt(loadVpns);
  void attempt(loadDestinations);
  void attempt(loadAutomation);
  void attempt(loadRanchers);
  void attempt(loadReleases);
  void attempt(startMonitoring);
  void loadLeft();
  watchForUpdates();
}

let settingsTimer: ReturnType<typeof setTimeout> | undefined;

/** Applies at once and saves shortly after, so dragging a slider doesn't write every step. */
export function changeSettings(change: (settings: AppSettings) => AppSettings): void {
  set(({ settings }) => ({ settings: change(settings) }));
  clearTimeout(settingsTimer);
  settingsTimer = setTimeout(() => {
    void attempt(async () => {
      const { retentionDays } = get().settings.history;
      await ipc.saveSettings(get().settings);
      if (retentionDays < 30) await loadActivity();
    });
  }, 300);
}
