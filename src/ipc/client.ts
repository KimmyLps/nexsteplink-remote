// Typed access to the commands in `docs/specs/06-IPC-Contract-Specification.md`.
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Activity } from "./bindings/Activity";
import type { AppError } from "./bindings/AppError";
import type { AppEvent } from "./bindings/AppEvent";
import type { AppSettings } from "./bindings/AppSettings";
import type { Catalog } from "./bindings/Catalog";
import type { ConflictChoice } from "./bindings/ConflictChoice";
import type { ContainerAction } from "./bindings/ContainerAction";
import type { ContainerStats } from "./bindings/ContainerStats";
import type { DeletedGroup } from "./bindings/DeletedGroup";
import type { DeletedTag } from "./bindings/DeletedTag";
import type { DockerDiskUse } from "./bindings/DockerDiskUse";
import type { DockerReport } from "./bindings/DockerReport";
import type { FilesOpened } from "./bindings/FilesOpened";
import type { FolderInfo } from "./bindings/FolderInfo";
import type { HostTrustView } from "./bindings/HostTrustView";
import type { ImportChoice } from "./bindings/ImportChoice";
import type { ImportFormat } from "./bindings/ImportFormat";
import type { ImportPreview } from "./bindings/ImportPreview";
import type { ImportSource } from "./bindings/ImportSource";
import type { LocalEntry } from "./bindings/LocalEntry";
import type { LocalFolder } from "./bindings/LocalFolder";
import type { LocalPlace } from "./bindings/LocalPlace";
import type { MonitoringPreference } from "./bindings/MonitoringPreference";
import type { MonitorSnapshot } from "./bindings/MonitorSnapshot";
import type { OnConnect } from "./bindings/OnConnect";
import type { OpenRequest } from "./bindings/OpenRequest";
import type { RemoteEntry } from "./bindings/RemoteEntry";
import type { SavedServer } from "./bindings/SavedServer";
import type { SecretUpdate } from "./bindings/SecretUpdate";
import type { ServerGroup } from "./bindings/ServerGroup";
import type { ServerInput } from "./bindings/ServerInput";
import type { ServerPlace } from "./bindings/ServerPlace";
import type { ServerTag } from "./bindings/ServerTag";
import type { SessionView } from "./bindings/SessionView";
import type { Snippet } from "./bindings/Snippet";
import type { SnippetInput } from "./bindings/SnippetInput";
import type { SyncChoice } from "./bindings/SyncChoice";
import type { SyncComparison } from "./bindings/SyncComparison";
import type { SyncPair } from "./bindings/SyncPair";
import type { SyncPairInput } from "./bindings/SyncPairInput";
import type { SyncRun } from "./bindings/SyncRun";
import type { SyncStart } from "./bindings/SyncStart";
import type { TerminalSize } from "./bindings/TerminalSize";
import type { TransferJob } from "./bindings/TransferJob";
import type { Tunnel } from "./bindings/Tunnel";
import type { TunnelInput } from "./bindings/TunnelInput";
import type { TunnelStart } from "./bindings/TunnelStart";
import type { TunnelStatus } from "./bindings/TunnelStatus";
import type { WorkspaceTab } from "./bindings/WorkspaceTab";

type Output = (data: Uint8Array) => void;

function outputChannel(receive: Output): Channel<ArrayBuffer | number[]> {
  // Tauri sends small binary messages as number arrays.
  return new Channel((data) => receive(new Uint8Array(data)));
}

export const ipc = {
  loadCatalog: () => invoke<Catalog>("catalog_load"),
  createServer: (input: ServerInput, secret: SecretUpdate) =>
    invoke<SavedServer>("server_create", { input, secret }),
  updateServer: (id: string, input: ServerInput, secret: SecretUpdate) =>
    invoke<SavedServer>("server_update", { id, input, secret }),
  deleteServer: (id: string) => invoke<void>("server_delete", { id }),
  placeServers: (places: ServerPlace[]) => invoke<void>("server_place", { places }),
  createGroup: (name: string, parentId: string | null) =>
    invoke<ServerGroup>("group_create", { name, parentId, sortOrder: 0 }),
  updateGroup: ({ id, name, parentId, sortOrder }: ServerGroup) =>
    invoke<ServerGroup>("group_update", { id, name, parentId, sortOrder }),
  /** Moves what is inside up to the parent. */
  deleteGroup: (id: string) => invoke<DeletedGroup>("group_delete", { id }),
  restoreGroup: (deleted: DeletedGroup) => invoke<void>("group_restore", { deleted }),
  createTag: (name: string, color: string) => invoke<ServerTag>("tag_create", { name, color }),
  updateTag: ({ id, name, color }: ServerTag) => invoke<ServerTag>("tag_update", { id, name, color }),
  deleteTag: (id: string) => invoke<DeletedTag>("tag_delete", { id }),
  restoreTag: (deleted: DeletedTag) => invoke<void>("tag_restore", { deleted }),
  assignTag: (id: string, serverIds: string[], assigned: boolean) =>
    invoke<void>("tag_assign", { id, serverIds, assigned }),
  pickIdentity: () => invoke<string | null>("identity_pick"),
  checkVault: () => invoke<void>("vault_check"),

  cancelConnection: (attemptId: string) => invoke<void>("connection_cancel", { attemptId }),
  answerPrompt: (promptId: string, answers: string[]) =>
    invoke<void>("auth_prompt_respond", { promptId, answers }),
  trustHostKey: (pendingId: string) => invoke<void>("host_key_trust", { pendingId }),
  listHostKeys: () => invoke<HostTrustView[]>("host_key_list"),
  revokeHostKey: (id: string) => invoke<void>("host_key_revoke", { id }),
  deleteHostKey: (id: string) => invoke<void>("host_key_delete", { id }),

  openTerminal: (request: OpenRequest, size: TerminalSize, output: Output) =>
    invoke<string>("terminal_open", { request, size, output: outputChannel(output) }),
  /** With `reports`, the shell says how each command ended and which folder it is in. */
  openLocalTerminal: (size: TerminalSize, reports: boolean, output: Output) =>
    invoke<string>("local_terminal_open", { size, reports, output: outputChannel(output) }),
  writeTerminal: (sessionId: string, data: string) => invoke<void>("terminal_write", { sessionId, data }),
  acknowledge: (sessionId: string, bytes: number) => invoke<void>("terminal_ack", { sessionId, bytes }),
  resizeTerminal: (sessionId: string, size: TerminalSize) =>
    invoke<void>("terminal_resize", { sessionId, size }),
  describeFolder: (sessionId: string, folder: string) =>
    invoke<FolderInfo>("terminal_folder", { sessionId, folder }),
  closeTerminal: (sessionId: string) => invoke<void>("terminal_close", { sessionId }),
  listSessions: () => invoke<SessionView[]>("session_list"),

  openFiles: (request: OpenRequest) => invoke<FilesOpened>("files_open", { request }),
  closeFiles: (sessionId: string) => invoke<void>("files_close", { sessionId }),
  listFiles: (sessionId: string, path: string) => invoke<RemoteEntry[]>("files_list", { sessionId, path }),
  createFolder: (sessionId: string, parent: string, name: string) =>
    invoke<void>("files_mkdir", { sessionId, parent, name }),
  renameFile: (sessionId: string, path: string, name: string) =>
    invoke<void>("files_rename", { sessionId, path, name }),
  deleteFile: (sessionId: string, path: string, isDirectory: boolean) =>
    invoke<void>("files_delete", { sessionId, path, isDirectory }),
  pickLocalFolder: () => invoke<LocalFolder | null>("local_folder_pick"),
  listLocalFolder: (place: LocalPlace) => invoke<LocalEntry[]>("local_folder_list", { place }),

  /** Without `from`, a native dialog asks for the files. */
  upload: (sessionId: string, remoteDir: string, from: LocalPlace | null = null, names: string[] = []) =>
    invoke<boolean>("transfer_upload", { sessionId, remoteDir, from, names }),
  /** Without `to`, a native dialog asks for the folder. */
  download: (sessionId: string, paths: string[], to: LocalPlace | null = null) =>
    invoke<boolean>("transfer_download", { sessionId, paths, to }),
  resolveTransfer: (id: string, choice: ConflictChoice) => invoke<void>("transfer_resolve", { id, choice }),
  pauseTransfer: (id: string, paused: boolean) => invoke<void>("transfer_pause", { id, paused }),
  cancelTransfer: (id: string) => invoke<void>("transfer_cancel", { id }),
  listTransfers: () => invoke<TransferJob[]>("transfer_list"),
  clearTransfers: () => invoke<void>("transfer_clear"),

  loadMonitoring: () => invoke<MonitoringPreference[]>("monitoring_load"),
  saveMonitoring: (preference: MonitoringPreference) => invoke<void>("monitoring_save", { preference }),
  openMonitor: (request: OpenRequest) => invoke<string>("monitor_open", { request }),
  readMonitor: (sessionId: string) => invoke<MonitorSnapshot>("monitor_read", { sessionId }),
  closeMonitor: (sessionId: string) => invoke<void>("monitor_close", { sessionId }),
  readDocker: (sessionId: string) => invoke<DockerReport>("docker_read", { sessionId }),
  readDockerStats: (sessionId: string) => invoke<ContainerStats[]>("docker_stats", { sessionId }),
  readDockerDiskUse: (sessionId: string) => invoke<DockerDiskUse>("docker_disk_use", { sessionId }),
  readDockerLogs: (sessionId: string, containerId: string, lines: number) =>
    invoke<string>("docker_logs", { sessionId, containerId, lines }),
  controlContainer: (sessionId: string, containerId: string, action: ContainerAction) =>
    invoke<void>("docker_control", { sessionId, containerId, action }),

  listSnippets: () => invoke<Snippet[]>("snippet_list"),
  createSnippet: (input: SnippetInput) => invoke<Snippet>("snippet_create", { input }),
  updateSnippet: (id: string, input: SnippetInput) => invoke<Snippet>("snippet_update", { id, input }),
  deleteSnippet: (id: string) => invoke<void>("snippet_delete", { id }),
  listOnConnect: () => invoke<OnConnect[]>("on_connect_list"),
  saveOnConnect: (value: OnConnect) => invoke<OnConnect>("on_connect_save", { value }),

  importSources: () => invoke<ImportSource[]>("import_sources"),
  readImport: (format: ImportFormat) => invoke<ImportPreview>("import_read", { format }),
  pickImport: () => invoke<ImportPreview | null>("import_pick"),
  addImport: (choices: ImportChoice[]) => invoke<string[]>("import_add", { choices }),

  listTunnels: () => invoke<Tunnel[]>("tunnel_list"),
  saveTunnel: (id: string | null, input: TunnelInput) => invoke<Tunnel>("tunnel_save", { id, input }),
  deleteTunnel: (id: string) => invoke<void>("tunnel_delete", { id }),
  startTunnel: (request: TunnelStart) => invoke<void>("tunnel_start", { request }),
  stopTunnel: (id: string) => invoke<void>("tunnel_stop", { id }),
  tunnelStatuses: () => invoke<TunnelStatus[]>("tunnel_statuses"),

  listSyncPairs: () => invoke<SyncPair[]>("sync_list"),
  /** `folderId` is a folder just picked. Without it the pair keeps its own. */
  saveSyncPair: (id: string | null, input: SyncPairInput, folderId: string | null) =>
    invoke<SyncPair>("sync_save", { id, input, folderId }),
  deleteSyncPair: (id: string) => invoke<void>("sync_delete", { id }),
  compareFolders: (request: SyncStart) => invoke<SyncComparison>("sync_compare", { request }),
  runSync: (id: string, choice: SyncChoice) => invoke<void>("sync_run", { id, choice }),
  cancelSync: (id: string) => invoke<void>("sync_cancel", { id }),
  /** Forgets the comparison and lets go of the connection. */
  closeSync: (id: string) => invoke<void>("sync_close", { id }),
  syncRuns: () => invoke<SyncRun[]>("sync_runs"),

  loadWorkspace: () => invoke<WorkspaceTab[]>("workspace_load"),
  saveWorkspace: (tabs: WorkspaceTab[]) => invoke<void>("workspace_save", { tabs }),
  loadSettings: () => invoke<AppSettings>("settings_load"),
  listFonts: () => invoke<string[]>("font_list"),
  saveSettings: (settings: AppSettings) => invoke<AppSettings>("settings_save", { settings }),
  loadActivity: () => invoke<Activity[]>("history_activity"),
  clearHistory: () => invoke<void>("history_clear"),
  createBackup: () => invoke<boolean>("backup_create"),
  restoreBackup: () => invoke<boolean>("backup_restore"),
  hasUpdate: () => invoke<boolean>("update_check"),
  openUpdate: () => invoke<void>("update_open"),
  restart: () => invoke<void>("app_restart"),

  onEvent: (handle: (event: AppEvent) => void) => listen<AppEvent>("app-event", (event) => handle(event.payload)),
};

/** Commands reject with an `AppError`, or with text when Tauri itself refuses a call. */
export function asAppError(error: unknown): AppError {
  if (typeof error === "object" && error !== null && "code" in error) return error as AppError;
  return { code: "INTERNAL", message: String(error), retryable: false, details: null, jumpServerId: null };
}
