import { create } from "zustand";
import type { Activity } from "../ipc/bindings/Activity";
import type { AppError } from "../ipc/bindings/AppError";
import type { AppSettings } from "../ipc/bindings/AppSettings";
import type { AuthPromptEvent } from "../ipc/bindings/AuthPromptEvent";
import type { CredentialKind } from "../ipc/bindings/CredentialKind";
import type { Environment } from "../ipc/bindings/Environment";
import type { HostTrustView } from "../ipc/bindings/HostTrustView";
import type { ServerView } from "../ipc/bindings/ServerView";
import type { Snippet } from "../ipc/bindings/Snippet";
import type { TransferJob } from "../ipc/bindings/TransferJob";

export type Screen = "servers" | "tabs" | "snippets" | "credentials" | "settings";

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
  /** `null` is this computer. */
  serverId: string | null;
  kind: "terminal" | "files";
  status: PaneStatus;
  attemptId: string | null;
  sessionId: string | null;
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
}

export interface Tab {
  id: string;
  title: string;
  panes: string[];
  focus: string;
}

export interface Question {
  title: string;
  detail: string;
  command?: string;
  confirm: string;
  cancel?: string;
  /** Makes cancelling the prominent choice. */
  dangerous?: boolean;
  onConfirm: () => void;
}

export type Dialog =
  | { kind: "server"; server: ServerView | null; command?: string }
  | { kind: "snippet"; snippet: Snippet | null }
  | { kind: "name"; title: string; label: string; value: string; confirm: string; onSubmit: (name: string) => Promise<void> }
  | { kind: "question"; question: Question };

export interface State {
  loaded: boolean;
  servers: ServerView[];
  settings: AppSettings;
  snippets: Snippet[];
  activity: Activity[];
  hostKeys: HostTrustView[];
  vaultAvailable: boolean;
  transfers: Record<string, TransferJob>;

  screen: Screen;
  selectedServer: string | null;
  selectedSnippet: string | null;
  snippetValues: Record<string, string>;
  environment: Environment | "all";
  tabs: Tab[];
  activeTab: string | null;
  panes: Record<string, Pane>;
  /** Files sessions opened by the side panel, by server. */
  panelSessions: Record<string, { sessionId: string; home: string }>;
  dock: "files" | "snippets" | null;
  followFolder: boolean;
  broadcasting: boolean;
  palette: boolean;
  dialog: Dialog | null;
  toast: string | null;
}

const initial: State = {
  loaded: false,
  servers: [],
  // Replaced by the stored settings before the first render.
  settings: {
    appearance: { theme: "system", accent: "teal", language: "th", density: "cozy" },
    terminal: { fontSize: 13, fontFamily: "JetBrains Mono", cursorBlink: true, scrollback: 5000 },
    connection: { defaultPort: 22, connectTimeout: 15 },
    security: { verifyHostKey: true, rememberCredentials: true },
    history: { retentionDays: 30 },
  },
  snippets: [],
  activity: [],
  hostKeys: [],
  vaultAvailable: true,
  transfers: {},
  screen: "servers",
  selectedServer: null,
  selectedSnippet: null,
  snippetValues: {},
  environment: "all",
  tabs: [],
  activeTab: null,
  panes: {},
  panelSessions: {},
  dock: null,
  followFolder: true,
  broadcasting: false,
  palette: false,
  dialog: null,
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

export function say(toast: string): void {
  clearTimeout(toastTimer);
  set({ toast });
  toastTimer = setTimeout(() => set({ toast: null }), 4000);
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

export function isOpenTransfer(job: TransferJob): boolean {
  return job.status === "queued" || job.status === "running" || job.status === "paused";
}
