import { create } from "zustand";
import type { KeepCheck } from "../ipc/bindings/KeepCheck";
import type { Keeping } from "../ipc/bindings/Keeping";
import type { Activity } from "../ipc/bindings/Activity";
import type { AppError } from "../ipc/bindings/AppError";
import type { AppSettings } from "../ipc/bindings/AppSettings";
import type { ChatService } from "../ipc/bindings/ChatService";
import type { ChatView } from "../ipc/bindings/ChatView";
import type { Note } from "../ipc/bindings/Note";
import type { AuthPromptEvent } from "../ipc/bindings/AuthPromptEvent";
import type { Cluster } from "../ipc/bindings/Cluster";
import type { ClusterContents } from "../ipc/bindings/ClusterContents";
import type { EditedFile } from "../ipc/bindings/EditedFile";
import type { NginxCheck } from "../ipc/bindings/NginxCheck";
import type { CredentialKind } from "../ipc/bindings/CredentialKind";
import type { Environment } from "../ipc/bindings/Environment";
import type { HostTrustView } from "../ipc/bindings/HostTrustView";
import type { OnConnect } from "../ipc/bindings/OnConnect";
import type { RancherView } from "../ipc/bindings/RancherView";
import type { Release } from "../ipc/bindings/Release";
import type { ReleaseApp } from "../ipc/bindings/ReleaseApp";
import type { LogSet } from "../ipc/bindings/LogSet";
import type { Round } from "../ipc/bindings/Round";
import type { ReleaseRun } from "../ipc/bindings/ReleaseRun";
import type { PodTarget } from "../ipc/bindings/PodTarget";
import type { WorkloadContainer } from "../ipc/bindings/WorkloadContainer";
import type { Rollout } from "../ipc/bindings/Rollout";
import type { ServerGroup } from "../ipc/bindings/ServerGroup";
import type { ServerTag } from "../ipc/bindings/ServerTag";
import type { ServerView } from "../ipc/bindings/ServerView";
import type { Snippet } from "../ipc/bindings/Snippet";
import type { SyncComparison } from "../ipc/bindings/SyncComparison";
import type { SyncPair } from "../ipc/bindings/SyncPair";
import type { SyncRun } from "../ipc/bindings/SyncRun";
import type { TransferJob } from "../ipc/bindings/TransferJob";
import type { Tunnel } from "../ipc/bindings/Tunnel";
import type { TunnelStatus } from "../ipc/bindings/TunnelStatus";
import type { BrowserKind } from "../ipc/bindings/BrowserKind";
import type { BrowserWindow } from "../ipc/bindings/BrowserWindow";
import type { Destination } from "../ipc/bindings/Destination";
import type { DestinationStatus } from "../ipc/bindings/DestinationStatus";
import type { DestinationTest } from "../ipc/bindings/DestinationTest";
import type { VpnStatus } from "../ipc/bindings/VpnStatus";
import type { VpnView } from "../ipc/bindings/VpnView";
import type { WorkloadKey } from "../ipc/bindings/WorkloadKey";
import { DEFAULT_FONT } from "../lib/fonts";
import { groupPath } from "../lib/groups";
import type { ReleaseDraft } from "../lib/release";
import { NO_LOGS, type LogView } from "./logs";
import type { RoundDraft } from "./round";
import type { Review } from "../lib/release-file";
import type { OnConnectRun } from "../terminal/onConnect";

export type Screen =
  | "servers"
  | "logs"
  | "tabs"
  | "import"
  | "snippets"
  | "vpn"
  | "tunnels"
  | "sync"
  | "release"
  | "config"
  | "rancher"
  | "credentials"
  | "settings"
  | "look"
  | "notify"
  | "move"
  | "monitor";

export type PaneStatus =
  | "idle"
  | "connecting"
  | "unknownHost"
  | "changedHost"
  | "revokedHost"
  | "credential"
  | "prompt"
  | "failed"
  | "ready"
  | "closed";

/** One session: a terminal, or the files view of a files tab. */
export interface Pane {
  id: string;
  /** `null` is this computer, or a pod. */
  serverId: string | null;
  /** The container this terminal is in. */
  pod: PodTarget | null;
  /** The pod that took the place of this one, or an empty name while there is none yet. */
  replacedBy: string | null;
  /** The user has read that changed files don't last in a pod. */
  knowsPodFiles: boolean;
  kind: "terminal" | "files" | "edit";
  status: PaneStatus;
  attemptId: string | null;
  sessionId: string | null;
  /** The server being connected to: this one, or one on the way to it. */
  hop: string | null;
  /** Which of the five connection steps is current. */
  stage: number;
  stageStartedAt: number;
  stageTimes: number[];
  error: AppError | null;
  credential: CredentialKind | null;
  prompt: AuthPromptEvent | null;
  /** The remote folder: reported by the shell in a terminal, chosen by the user in a files view. */
  folder: string | null;
  exitCode: number | null;
  /** Whether this pane has been connected before. */
  hasConnected: boolean;
  /** The server's saved commands, while or after they are typed. */
  onConnect: OnConnectRun | null;
  /** The terminal at the server that goes on without a connection. */
  kept: string | null;
  /** How it was opened, for as long as that is worth telling. */
  keeping: Keeping | null;
  /** The connection dropped and the app is trying to come back. `at` is when it dropped. */
  away: { at: number; tries: number; nextAt: number | null } | null;
  /** What to tell after coming back: to the same work, from the list, or that it is gone. */
  returned: "same" | "here" | "gone" | null;
  /** It ended because its VPN did: the sign-in ran out, or the user turned it off. */
  vpnEnd: "expired" | "off" | null;
  /** What ran when the connection dropped, or when the user left it running. */
  work: string | null;
  /** The user disconnected and let the work go on. */
  isLeft: boolean;
}

/** Work on a server that no pane shows. */
export interface LeftItem {
  serverId: string;
  id: string;
  command: string | null;
  folder: string;
  isRunning: boolean;
  startedAt: number | null;
}

/** A file of a server that is open in a tab. */
export interface Edit {
  path: string;
  /** Missing until it has been read. */
  file: EditedFile | null;
  /** The text on the server, as far as is known. */
  base: string;
  text: string;
  mode: "edit" | "changes" | "versions";
  /** What the user still has to agree to. */
  asking: "save" | null;
  /** What somebody else wrote since the file was opened. */
  moved: { text: string; seen: string; hasWindowsLines: boolean } | null;
  isBusy: boolean;
  error: AppError | null;
  /** Only root may read it. */
  asRoot: boolean;
  nginx: { state: "saved" | "checking" | "fine" | "wrong" | "reloading"; check: NginxCheck | null; error: AppError | null } | null;
  /** The earlier version on screen. */
  version: { at: number; text: string | null } | null;
}

export interface Tab {
  id: string;
  title: string;
  panes: string[];
  focus: string;
}

/** What the sync page knows about a pair beyond its settings. */
export interface SyncWork {
  /** `started` once files are being sent, or were. Its run says how that goes. */
  status: "comparing" | "ready" | "signIn" | "failed" | "started";
  attemptId: string;
  comparison: SyncComparison | null;
  error: AppError | null;
  /** The ticks the user changed, by path. */
  picks: Record<string, boolean>;
  /** Whether files that are only at the destination may be deleted. */
  deletes: boolean;
}

export interface Question {
  title: string;
  detail: string;
  command?: string;
  /** `null` when there is nothing to choose, only something to know. */
  confirm: string | null;
  cancel?: string;
  /** Makes cancelling the prominent choice. */
  dangerous?: boolean;
  /** The dialog to return to after either answer. */
  back?: Dialog;
  onConfirm?: () => void;
  /** A third way out, between the other two. */
  other?: { label: string; run: () => void };
}

/** A change to a workload that the user is about to make. */
export interface WorkloadDialog {
  workload: WorkloadKey;
  action: "version" | "back" | "restart";
  /** Missing for the main one. */
  container: string | null;
  /** A tag to change to, or the whole image to go back to. */
  to: string;
}

/** A website in the app that opens in a browser. */
export interface WebPage {
  kind: "site" | "rancher";
  id: string;
  name: string;
  vpnId: string | null;
}

export type Dialog =
  | { kind: "server"; server: ServerView | null; command?: string }
  | { kind: "group"; group: ServerGroup | null; parentId: string | null; serverIds?: string[] }
  | { kind: "assignTags"; serverIds: string[] }
  | { kind: "manageTags" }
  | { kind: "snippet"; snippet: Snippet | null }
  | { kind: "onConnect"; serverId: string }
  | { kind: "needsTmux"; serverId: string; check: KeepCheck }
  | { kind: "tunnel"; tunnel: Tunnel | null; serverId?: string }
  /** Adding or changing a VPN. */
  | { kind: "vpn"; vpn: VpnView | null; kindTo?: "forti_ipsec" }
  /** Turning one on, for as long as that needs the user. */
  | { kind: "vpnSignIn"; vpnId: string }
  /** Adding or changing a place that other programs reach through a VPN. */
  | { kind: "destination"; destination: Destination | null }
  /** What to set in the program. `oldPort` when only that has changed. */
  /** Picking the browser for websites behind a VPN, and the one that waits for it. */
  | { kind: "browsers"; page: WebPage | null }
  | { kind: "destinationUse"; id: string; isNew?: boolean; oldPort?: number }
  | { kind: "syncPair"; pair: SyncPair | null }
  | { kind: "rancher"; rancher: RancherView | null }
  | { kind: "namespaces"; rancherId: string }
  | { kind: "workload"; change: WorkloadDialog }
  | { kind: "newRelease"; from: "templates" | "environments" }
  | { kind: "newStep" }
  | { kind: "logSources" }
  | { kind: "podShell"; target: Omit<PodTarget, "container">; containers: WorkloadContainer[]; paneId: string | null }
  | { kind: "name"; title: string; label: string; value: string; confirm: string; onSubmit: (name: string) => Promise<void> }
  | { kind: "chat"; service: ChatService; chat: ChatView | null }
  | { kind: "question"; question: Question };

export interface State {
  loaded: boolean;
  servers: ServerView[];
  groups: ServerGroup[];
  tags: ServerTag[];
  settings: AppSettings;
  snippets: Snippet[];
  activity: Activity[];
  hostKeys: HostTrustView[];
  vaultAvailable: boolean;
  transfers: Record<string, TransferJob>;
  /** By server. */
  onConnect: Record<string, OnConnect>;
  tunnels: Tunnel[];
  /** By tunnel. Those missing are off. */
  tunnelStatuses: Record<string, TunnelStatus>;
  /** Tunnels that are off because someone has to sign in first. */
  tunnelSignIns: ReadonlySet<string>;
  vpns: VpnView[];
  /** By VPN. Those missing are off. */
  vpnStatuses: Record<string, VpnStatus>;
  destinations: Destination[];
  /** By destination. Websites have none. */
  destinationStatuses: Record<string, DestinationStatus>;
  /** The last test of each, since the app started. */
  destinationTests: Record<string, DestinationTest | "running" | undefined>;
  /** VPNs with a browser window of their own that is open. */
  browserWindows: Record<string, BrowserWindow | undefined>;
  /** Those that can open such a window. */
  browsers: BrowserKind[];
  syncPairs: SyncPair[];
  /** The last run of each pair since the app started. */
  syncRuns: Record<string, SyncRun>;
  /** The pair on the sync page. */
  syncPair: string | null;
  syncWork: Record<string, SyncWork>;
  ranchers: RancherView[];
  /** By Rancher. */
  clusters: Record<string, Cluster[]>;
  /** What runs in a cluster, by `placeText`. */
  clusterContents: Record<string, ClusterContents>;
  /** Why the last read failed, by Rancher or by `placeText`. */
  rancherErrors: Record<string, AppError>;
  /** The cluster on the Rancher page, as `placeText`. */
  rancherPlace: string | null;
  /** The workload in the side panel, as `keyText`. */
  selectedWorkload: string | null;
  /** Changes on their way to the pods, by `keyText`. */
  rollouts: Record<string, Rollout>;
  releaseApps: ReleaseApp[];
  /** By track, which is one environment of a setup. */
  releaseRuns: Record<string, ReleaseRun>;
  releaseHistory: Record<string, Release[]>;
  /** The environment on the release page. */
  releaseTrack: string | null;
  /** Which two places the config page compares, by `placeId`. */
  configView: { appId: string; trackId: string; left: string; right: string; isRun: boolean } | null;
  /** Kept here so that going to another page doesn't lose it. */
  releaseDraft: ReleaseDraft | null;
  /** A setup from a file, before anything of it is saved. */
  releaseReview: Review | null;
  logs: LogView;
  logSets: LogSet[];
  round: Round | null;
  /** The release screen shows the round instead of one app. */
  isRoundOpen: boolean;
  roundDraft: RoundDraft;

  screen: Screen;
  /** What the monitor screen shows. */
  monitorServer: string | null;
  monitorView: "overview" | "docker";
  selectedServer: string | null;
  selectedSnippet: string | null;
  snippetValues: Record<string, string>;
  environment: Environment | "all";
  /** Servers must have all of these tags. */
  tagFilter: ReadonlySet<string>;
  /** Whether the server table shows groups. */
  grouped: boolean;
  collapsedGroups: ReadonlySet<string>;
  pickedServers: ReadonlySet<string>;
  tabs: Tab[];
  activeTab: string | null;
  panes: Record<string, Pane>;
  /** By pane. */
  edits: Record<string, Edit>;
  /** Work left on servers. */
  left: LeftItem[];
  /** What is known of each server's tmux. */
  keepChecks: Record<string, KeepCheck>;
  /** Panes where the strip about left work was closed. */
  leftHidden: ReadonlySet<string>;
  /** Files sessions opened by the side panel, by server. */
  panelSessions: Record<string, { sessionId: string; home: string }>;
  dock: "files" | "snippets" | null;
  followFolder: boolean;
  broadcasting: boolean;
  palette: boolean;
  dialog: Dialog | null;
  /** The Microsoft Store has a newer version. */
  hasUpdate: boolean;
  /** Newest first. */
  notes: Note[];
  chats: ChatView[];
  /** Whether the card under the bell is open, and what was new when it opened. */
  bell: boolean;
  bellNew: Set<string>;
  toast: { text: string; undo?: () => void } | null;
}

const initial: State = {
  loaded: false,
  servers: [],
  groups: [],
  tags: [],
  // Replaced by the stored settings before the first render.
  settings: {
    appearance: { theme: "system", accent: "teal", language: "th", density: "cozy", font: "developer" },
    terminal: {
      fontSize: 13,
      fontFamily: DEFAULT_FONT,
      cursorBlink: true,
      scrollback: 5000,
      colorCommands: true,
      suggestCommands: true,
      theme: "nex",
      promptStyle: "ribbon",
      showTimes: true,
      showBranch: true,
      commandResults: "local",
    },
    connection: { defaultPort: 22, connectTimeout: 15 },
    security: { verifyHostKey: true, rememberCredentials: true },
    history: { retentionDays: 30 },
    notify: { desktop: [], isAlways: false, diskLimit: 85 },
    vpnBrowser: null,
  },
  snippets: [],
  activity: [],
  hostKeys: [],
  vaultAvailable: true,
  transfers: {},
  onConnect: {},
  tunnels: [],
  tunnelStatuses: {},
  tunnelSignIns: new Set(),
  vpns: [],
  vpnStatuses: {},
  destinations: [],
  destinationStatuses: {},
  destinationTests: {},
  browserWindows: {},
  browsers: [],
  syncPairs: [],
  syncRuns: {},
  syncPair: null,
  syncWork: {},
  ranchers: [],
  clusters: {},
  clusterContents: {},
  rancherErrors: {},
  rancherPlace: null,
  selectedWorkload: null,
  rollouts: {},
  releaseApps: [],
  releaseRuns: {},
  releaseHistory: {},
  releaseTrack: null,
  configView: null,
  releaseDraft: null,
  releaseReview: null,
  logs: NO_LOGS,
  logSets: [],
  round: null,
  isRoundOpen: false,
  roundDraft: { ids: [], tags: {}, stopsOnFailure: true },
  screen: "servers",
  monitorServer: null,
  monitorView: "overview",
  selectedServer: null,
  selectedSnippet: null,
  snippetValues: {},
  environment: "all",
  tagFilter: new Set(),
  grouped: true,
  collapsedGroups: new Set(),
  pickedServers: new Set(),
  tabs: [],
  activeTab: null,
  panes: {},
  edits: {},
  left: [],
  keepChecks: {},
  leftHidden: new Set(),
  panelSessions: {},
  dock: null,
  followFolder: true,
  broadcasting: false,
  palette: false,
  dialog: null,
  hasUpdate: false,
  notes: [],
  chats: [],
  bell: false,
  bellNew: new Set(),
  toast: null,
};

export const useStore = create<State>()(() => initial);
export const get = useStore.getState;
export const set = useStore.setState;

export function patchPane(id: string, change: Partial<Pane>): void {
  set(({ panes }) => (panes[id] ? { panes: { ...panes, [id]: { ...panes[id], ...change } } } : {}));
}

/** Picks the text for the current language. */
export function tr(thai: string, english: string): string {
  return get().settings.appearance.language === "en" ? english : thai;
}

/** Like `tr`, and re-renders the component when the language changes. */
export function useText(): typeof tr {
  useStore((state) => state.settings.appearance.language);
  return tr;
}

let toastTimer: ReturnType<typeof setTimeout> | undefined;

/** Shows a short message, longer when there is something to undo. */
export function say(text: string, undo?: () => void): void {
  clearTimeout(toastTimer);
  set({ toast: { text, undo } });
  toastTimer = setTimeout(() => set({ toast: null }), undo ? 8000 : 4000);
}

export function ask(question: Question): void {
  set({ dialog: { kind: "question", question }, palette: false });
}

export function activeTab(state: State): Tab | undefined {
  return state.screen === "tabs" ? state.tabs.find((tab) => tab.id === state.activeTab) : undefined;
}

export function focusedPane(state: State): Pane | undefined {
  const tab = state.tabs.find((tab) => tab.id === state.activeTab);
  return tab && state.panes[tab.focus];
}

export function serverOf(state: State, serverId: string | null): ServerView | undefined {
  return serverId === null ? undefined : state.servers.find((server) => server.id === serverId);
}

export function environmentOf(state: State, serverId: string | null): Environment | "local" {
  if (serverId === null) return "local";
  return serverOf(state, serverId)?.environment ?? "development";
}

/** What typing in a filter or the palette finds a server by. */
export function searchText({ groups, tags }: State, server: ServerView): string {
  const names = tags.filter((tag) => server.tagIds.includes(tag.id)).map((tag) => tag.name);
  const login = `${server.username}@${server.hostname}`;
  return [server.name, server.hostname, login, groupPath(groups, server.groupId), ...names].join(" ");
}

export function isOpenTransfer(job: TransferJob): boolean {
  return job.status === "queued" || job.status === "running" || job.status === "paused";
}
