// Typed access to the commands in `docs/specs/06-IPC-Contract-Specification.md`.
import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type { Activity } from "./bindings/Activity";
import type { AppError } from "./bindings/AppError";
import type { AppEvent } from "./bindings/AppEvent";
import type { AppSettings } from "./bindings/AppSettings";
import type { BackPlan } from "./bindings/BackPlan";
import type { BackTo } from "./bindings/BackTo";
import type { ConfigComparison } from "./bindings/ConfigComparison";
import type { DeployTarget } from "./bindings/DeployTarget";
import type { EditedFile } from "./bindings/EditedFile";
import type { EditOutcome } from "./bindings/EditOutcome";
import type { EditSave } from "./bindings/EditSave";
import type { NginxCheck } from "./bindings/NginxCheck";
import type { Note } from "./bindings/Note";
import type { NoteInput } from "./bindings/NoteInput";
import type { Notices } from "./bindings/Notices";
import type { BackupChoice } from "./bindings/BackupChoice";
import type { BackupHolds } from "./bindings/BackupHolds";
import type { BackupPreview } from "./bindings/BackupPreview";
import type { BackupSection } from "./bindings/BackupSection";
import type { ChatInput } from "./bindings/ChatInput";
import type { ChatView } from "./bindings/ChatView";
import type { ChatPlaces } from "./bindings/ChatPlaces";
import type { Catalog } from "./bindings/Catalog";
import type { Cluster } from "./bindings/Cluster";
import type { ClusterContents } from "./bindings/ClusterContents";
import type { ConflictChoice } from "./bindings/ConflictChoice";
import type { ContainerAction } from "./bindings/ContainerAction";
import type { ContainerStats } from "./bindings/ContainerStats";
import type { DeletedGroup } from "./bindings/DeletedGroup";
import type { DeletedTag } from "./bindings/DeletedTag";
import type { DockerDiskUse } from "./bindings/DockerDiskUse";
import type { DockerReport } from "./bindings/DockerReport";
import type { Environment } from "./bindings/Environment";
import type { FilesOpened } from "./bindings/FilesOpened";
import type { FolderInfo } from "./bindings/FolderInfo";
import type { HostTrustView } from "./bindings/HostTrustView";
import type { ImportChoice } from "./bindings/ImportChoice";
import type { ImportFormat } from "./bindings/ImportFormat";
import type { ImportPreview } from "./bindings/ImportPreview";
import type { ImportSource } from "./bindings/ImportSource";
import type { LocalEntry } from "./bindings/LocalEntry";
import type { LocalFolder } from "./bindings/LocalFolder";
import type { LocalImage } from "./bindings/LocalImage";
import type { LocalPlace } from "./bindings/LocalPlace";
import type { MonitoringPreference } from "./bindings/MonitoringPreference";
import type { MonitorSnapshot } from "./bindings/MonitorSnapshot";
import type { OnConnect } from "./bindings/OnConnect";
import type { PodTarget } from "./bindings/PodTarget";
import type { OpenRequest } from "./bindings/OpenRequest";
import type { OutputPiece } from "./bindings/OutputPiece";
import type { RancherConnect } from "./bindings/RancherConnect";
import type { RancherView } from "./bindings/RancherView";
import type { LoginAnswer } from "./bindings/LoginAnswer";
import type { SavedLoginView } from "./bindings/SavedLoginView";
import type { Release } from "./bindings/Release";
import type { ReleaseApp } from "./bindings/ReleaseApp";
import type { ReleaseAppInput } from "./bindings/ReleaseAppInput";
import type { LogLine } from "./bindings/LogLine";
import type { LogPage } from "./bindings/LogPage";
import type { LogPlace } from "./bindings/LogPlace";
import type { LogQuery } from "./bindings/LogQuery";
import type { LogSet } from "./bindings/LogSet";
import type { ReleaseRun } from "./bindings/ReleaseRun";
import type { Round } from "./bindings/Round";
import type { RoundBack } from "./bindings/RoundBack";
import type { RoundInput } from "./bindings/RoundInput";
import type { RoundSeen } from "./bindings/RoundSeen";
import type { RemoteEntry } from "./bindings/RemoteEntry";
import type { RetryRequest } from "./bindings/RetryRequest";
import type { Rollout } from "./bindings/Rollout";
import type { SavedServer } from "./bindings/SavedServer";
import type { SecretUpdate } from "./bindings/SecretUpdate";
import type { ServerGroup } from "./bindings/ServerGroup";
import type { ServerInput } from "./bindings/ServerInput";
import type { ServerPlace } from "./bindings/ServerPlace";
import type { ServerTag } from "./bindings/ServerTag";
import type { SessionView } from "./bindings/SessionView";
import type { SharedApp } from "./bindings/SharedApp";
import type { Snippet } from "./bindings/Snippet";
import type { SnippetInput } from "./bindings/SnippetInput";
import type { SyncChoice } from "./bindings/SyncChoice";
import type { SyncComparison } from "./bindings/SyncComparison";
import type { SyncPair } from "./bindings/SyncPair";
import type { SyncPairInput } from "./bindings/SyncPairInput";
import type { SyncRun } from "./bindings/SyncRun";
import type { SyncStart } from "./bindings/SyncStart";
import type { Ending } from "./bindings/Ending";
import type { KeepCheck } from "./bindings/KeepCheck";
import type { KeepRequest } from "./bindings/KeepRequest";
import type { LeftWork } from "./bindings/LeftWork";
import type { Snapshot } from "./bindings/Snapshot";
import type { TerminalOpened } from "./bindings/TerminalOpened";
import type { TagIdea } from "./bindings/TagIdea";
import type { TerminalSize } from "./bindings/TerminalSize";
import type { TransferJob } from "./bindings/TransferJob";
import type { BrowserKind } from "./bindings/BrowserKind";
import type { BrowserWindow } from "./bindings/BrowserWindow";
import type { Destination } from "./bindings/Destination";
import type { DestinationInput } from "./bindings/DestinationInput";
import type { DestinationStatus } from "./bindings/DestinationStatus";
import type { DestinationTest } from "./bindings/DestinationTest";
import type { Tunnel } from "./bindings/Tunnel";
import type { TunnelInput } from "./bindings/TunnelInput";
import type { TunnelStart } from "./bindings/TunnelStart";
import type { TunnelStatus } from "./bindings/TunnelStatus";
import type { VpnAnswer } from "./bindings/VpnAnswer";
import type { VpnFile } from "./bindings/VpnFile";
import type { VpnKind } from "./bindings/VpnKind";
import type { VpnReading } from "./bindings/VpnReading";
import type { VpnSave } from "./bindings/VpnSave";
import type { VpnStatus } from "./bindings/VpnStatus";
import type { VpnView } from "./bindings/VpnView";
import type { WorkloadChange } from "./bindings/WorkloadChange";
import type { WorkloadDetail } from "./bindings/WorkloadDetail";
import type { WorkloadKey } from "./bindings/WorkloadKey";
import type { WorkspaceTab } from "./bindings/WorkspaceTab";

type Output = (data: Uint8Array) => void;

function outputChannel(receive: Output): Channel<ArrayBuffer | number[]> {
  // Tauri sends small binary messages as number arrays.
  return new Channel((data) => receive(new Uint8Array(data)));
}

/** A snapshot comes in order with the output, for a screen that missed some. */
export type KeptOutput = (data: Uint8Array | Snapshot) => void;

function keptChannel(receive: KeptOutput): Channel<ArrayBuffer | number[] | Snapshot> {
  return new Channel((data) => receive(data instanceof ArrayBuffer || Array.isArray(data) ? new Uint8Array(data) : data));
}

/** What the pointer does over the maximize button, on Windows. */
export type MaximizeState = "idle" | "hover" | "down";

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

  /** With `keep`, it goes on at the server when the connection drops, if the server can do that. */
  openTerminal: (request: OpenRequest, keep: KeepRequest | null, size: TerminalSize, output: KeptOutput) =>
    invoke<TerminalOpened>("terminal_open", { request, keep, size, output: keptChannel(output) }),
  /** After a drop. It asks nothing, and fails where something would have to be asked. */
  openTerminalAgain: (request: OpenRequest, keep: KeepRequest, size: TerminalSize, output: KeptOutput) =>
    invoke<TerminalOpened>("terminal_open_again", { request, keep, size, output: keptChannel(output) }),
  /** With `reports`, the shell says how each command ended and which folder it is in. */
  openLocalTerminal: (size: TerminalSize, reports: boolean, output: Output) =>
    invoke<string>("local_terminal_open", { size, reports, output: outputChannel(output) }),
  openPodTerminal: (target: PodTarget, size: TerminalSize, output: Output) =>
    invoke<string>("pod_terminal_open", { target, size, output: outputChannel(output) }),
  writeTerminal: (sessionId: string, data: string) => invoke<void>("terminal_write", { sessionId, data }),
  acknowledge: (sessionId: string, bytes: number) => invoke<void>("terminal_ack", { sessionId, bytes }),
  resizeTerminal: (sessionId: string, size: TerminalSize) =>
    invoke<void>("terminal_resize", { sessionId, size }),
  describeFolder: (sessionId: string, folder: string) =>
    invoke<FolderInfo>("terminal_folder", { sessionId, folder }),
  closeTerminal: (sessionId: string) => invoke<void>("terminal_close", { sessionId }),
  /** Closes a kept terminal. `closeTerminal` ends it only when nothing runs in it. */
  endTerminal: (sessionId: string, ending: Ending) => invoke<void>("terminal_end", { sessionId, ending }),
  checkKeep: (serverId: string) => invoke<KeepCheck>("kept_check", { serverId }),
  listLeft: (serverId: string) => invoke<LeftWork[]>("kept_list", { serverId }),
  /** Servers that had work left on them when the app last looked. */
  leftServers: () => invoke<string[]>("kept_servers"),
  markLeft: (serverId: string) => invoke<void>("kept_mark", { serverId }),
  stopLeft: (serverId: string, id: string) => invoke<void>("kept_stop", { serverId, id }),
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
  /** `asRoot` is for a file that the account may not read. */
  openEdit: (sessionId: string, path: string, asRoot: boolean, password: string | null) =>
    invoke<EditedFile>("edit_open", { sessionId, path, asRoot, password }),
  saveEdit: (sessionId: string, path: string, save: EditSave) => invoke<EditOutcome>("edit_save", { sessionId, path, save }),
  readVersion: (sessionId: string, path: string, at: number) => invoke<string>("edit_version", { sessionId, path, at }),
  /** Closing the window asks first while there are any. */
  countUnsaved: (count: number) => invoke<void>("edit_unsaved", { count }),
  checkNginx: (sessionId: string, password: string | null) => invoke<NginxCheck>("nginx_check", { sessionId, password }),
  reloadNginx: (sessionId: string, password: string | null) => invoke<void>("nginx_reload", { sessionId, password }),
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

  listVpns: () => invoke<VpnView[]>("vpn_list"),
  /** What a file's text says. Without a text, the file that was picked last. */
  readVpn: (kind: VpnKind, text: string | null) => invoke<VpnReading>("vpn_read", { kind, text }),
  /** The text of the file stays in Rust. */
  pickVpn: (kind: VpnKind) => invoke<VpnFile | null>("vpn_pick", { kind }),
  saveVpn: (input: VpnSave) => invoke<VpnView>("vpn_save", { input }),
  deleteVpn: (id: string) => invoke<void>("vpn_delete", { id }),
  /** Brings back the one that was deleted last. */
  restoreVpn: () => invoke<void>("vpn_restore"),
  forgetVpnPassword: (id: string) => invoke<void>("vpn_password_forget", { id }),
  /** Returns at once. Events say how it goes. */
  startVpn: (id: string) => invoke<void>("vpn_start", { id }),
  stopVpn: (id: string) => invoke<void>("vpn_stop", { id }),
  vpnNotes: (id: string) => invoke<string[]>("vpn_notes", { id }),
  answerVpn: (id: string, answer: VpnAnswer) => invoke<void>("vpn_answer", { id, answer }),
  vpnStatuses: () => invoke<VpnStatus[]>("vpn_statuses"),

  listDestinations: () => invoke<Destination[]>("destination_list"),
  /** Those missing have no port. */
  destinationStatuses: () => invoke<DestinationStatus[]>("destination_statuses"),
  /** An id that was deleted brings that one back. */
  saveDestination: (id: string | null, input: DestinationInput) => invoke<Destination>("destination_save", { id, input }),
  deleteDestination: (id: string) => invoke<void>("destination_delete", { id }),
  retryDestination: (id: string) => invoke<void>("destination_retry", { id }),
  /** A free port on this computer to use instead of `port`. */
  suggestPort: (port: number, except: string | null) => invoke<number>("destination_port", { port, except }),
  testDestination: (id: string) => invoke<DestinationTest>("destination_test", { id }),
  /** Waits for the VPN, and for the user to sign in to it. */
  openDestination: (id: string, browser: BrowserKind | null) => invoke<void>("destination_open", { id, browser }),
  openRancherPage: (id: string, browser: BrowserKind | null) => invoke<void>("rancher_page_open", { id, browser }),
  /** Those on this computer that can open a window of their own through a VPN. */
  listBrowsers: () => invoke<BrowserKind[]>("browser_list"),
  browserWindows: () => invoke<BrowserWindow[]>("browser_windows"),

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

  listRanchers: () => invoke<RancherView[]>("rancher_list"),
  connectRancher: (request: RancherConnect) => invoke<RancherView>("rancher_connect", { request }),
  deleteRancher: (id: string) => invoke<void>("rancher_delete", { id }),
  rancherGoThrough: (id: string, vpnId: string | null) => invoke<RancherView>("rancher_go_through", { id, vpnId }),
  listClusters: (id: string) => invoke<Cluster[]>("rancher_clusters", { id }),
  loadCluster: (id: string, cluster: string) => invoke<ClusterContents>("rancher_load", { id, cluster }),
  markNamespaces: (id: string, cluster: string, namespaces: string[], environment: Environment) =>
    invoke<void>("rancher_mark", { id, cluster, namespaces, environment }),
  readWorkload: (workload: WorkloadKey) => invoke<WorkloadDetail>("workload_detail", { workload }),
  readPodLog: (workload: WorkloadKey, pod: string, container: string, lines: number, previous: boolean) =>
    invoke<string>("workload_log", { workload, pod, container, lines, previous }),
  changeWorkload: (request: WorkloadChange) => invoke<void>("workload_change", { request }),
  listRollouts: () => invoke<Rollout[]>("rollout_list"),
  dismissRollout: (workload: WorkloadKey) => invoke<void>("rollout_dismiss", { workload }),

  listReleaseApps: () => invoke<ReleaseApp[]>("release_list"),
  saveReleaseApp: (id: string | null, input: ReleaseAppInput) => invoke<ReleaseApp>("release_save", { id, input }),
  deleteReleaseApp: (id: string) => invoke<void>("release_delete", { id }),
  releaseHistory: (trackId: string) => invoke<Release[]>("release_history", { trackId }),
  /** `now` and `same` are versions that run now: here, and where this environment is compared with. */
  suggestTags: (trackId: string, now: string | null, same: string | null, day: string) =>
    invoke<TagIdea[]>("release_tags", { trackId, now, same, day }),
  /** The password is only needed when another account does the work and asks for one. */
  listLocalImages: (trackId: string, password: string | null) => invoke<LocalImage[]>("release_images", { trackId, password }),
  /** Signs in to a server that a release is about to need. */
  connectForRelease: (request: OpenRequest) => invoke<void>("release_connect", { request }),
  startRelease: (trackId: string, tag: string | null) => invoke<void>("release_start", { trackId, tag }),
  /** `seen` is what each workload of the step ran when the user said yes. */
  proceedRelease: (trackId: string, seen: string[]) => invoke<void>("release_proceed", { trackId, seen }),
  loadNotes: () => invoke<Notices>("notes_load"),
  addNote: (note: NoteInput) => invoke<Note>("note_add", { note }),
  markNotesSeen: () => invoke<void>("notes_seen"),
  clearNotes: () => invoke<void>("notes_clear"),
  /** Only shows when the user is looking at something else. */
  callOver: (title: string, detail: string) => invoke<void>("notice_call", { title, detail }),
  tryNotice: (title: string, detail: string) => invoke<void>("notice_try", { title, detail }),
  saveChat: (id: string | null, input: ChatInput) => invoke<ChatView>("chat_save", { id, input }),
  deleteChat: (id: string) => invoke<void>("chat_delete", { id }),
  tryChat: (id: string | null, input: ChatInput, title: string, detail: string) => invoke<void>("chat_try", { id, input, title, detail }),
  findChatPlaces: (id: string | null, token: string | null) => invoke<ChatPlaces>("chat_places", { id, token }),
  goOnRelease: (trackId: string) => invoke<void>("release_go_on", { trackId }),
  stopRelease: (trackId: string) => invoke<void>("release_stop", { trackId }),
  retryRelease: (request: RetryRequest) => invoke<void>("release_retry", { request }),
  answerRelease: (answer: LoginAnswer) => invoke<void>("release_answer", { answer }),
  listReleaseLogins: () => invoke<SavedLoginView[]>("release_logins"),
  forgetReleaseLogin: (id: string) => invoke<void>("release_login_forget", { id }),
  closeRelease: (trackId: string) => invoke<void>("release_close", { trackId }),
  /** Secrets stay in Rust: only whether they are there and the same comes back. */
  compareConfig: (appId: string, left: DeployTarget, right: DeployTarget) =>
    invoke<ConfigComparison>("config_compare", { appId, left, right }),
  /** Remembers that a difference is fine until its mark changes. Without a mark, forgets it. */
  keepConfig: (appId: string, left: DeployTarget, right: DeployTarget, row: string, mark: string | null) =>
    invoke<void>("config_keep", { appId, left, right, row, mark }),
  releaseRuns: () => invoke<ReleaseRun[]>("release_runs"),
  releaseOutput: (runId: string, step: number, from: number) =>
    invoke<OutputPiece>("release_output", { runId, step, from }),
  planGoingBack: (trackId: string, to: BackTo) => invoke<BackPlan>("release_plan_back", { trackId, to }),
  goBack: (trackId: string, to: BackTo, seen: string[]) => invoke<void>("release_go_back", { trackId, to, seen }),
  /** Resolves to false when no place was chosen. */
  exportReleaseApp: (id: string) => invoke<boolean>("release_export", { id }),
  importReleaseApp: () => invoke<SharedApp | null>("release_import"),

  listLogSets: () => invoke<LogSet[]>("logs_sets"),
  saveLogSet: (name: string, places: LogPlace[]) => invoke<LogSet>("logs_set_save", { name, places }),
  deleteLogSet: (id: string) => invoke<void>("logs_set_delete", { id }),
  /** Reads exactly these from now on. */
  showLogs: (places: LogPlace[], minutes: number) => invoke<void>("logs_show", { places, minutes }),
  closeLogs: () => invoke<void>("logs_close"),
  retryLog: (id: string, asRoot: boolean) => invoke<void>("logs_retry", { id, asRoot }),
  answerLog: (id: string, password: string | null) => invoke<void>("logs_answer", { id, password }),
  queryLogs: (query: LogQuery) => invoke<LogPage>("logs_query", { query }),
  logsAround: (id: number) => invoke<LogLine[]>("logs_around", { id }),
  /** Resolves to the number of lines, or nothing when no place was chosen. */
  exportLogs: (query: LogQuery) => invoke<number | null>("logs_export", { query }),

  getRound: () => invoke<Round | null>("round_get"),
  startRound: (input: RoundInput) => invoke<string>("round_start", { input }),
  proceedRound: (id: string, seen: RoundSeen[]) => invoke<void>("round_proceed", { id, seen }),
  haltRound: (id: string) => invoke<void>("round_halt", { id }),
  carryOnRound: (id: string) => invoke<void>("round_carry_on", { id }),
  closeRound: (id: string) => invoke<void>("round_close", { id }),
  planRoundBack: (id: string) => invoke<RoundBack[]>("round_plan_back", { id }),
  takeRoundBack: (id: string, seen: RoundSeen[]) => invoke<void>("round_go_back", { id, seen }),

  loadWorkspace: () => invoke<WorkspaceTab[]>("workspace_load"),
  saveWorkspace: (tabs: WorkspaceTab[]) => invoke<void>("workspace_save", { tabs }),
  loadSettings: () => invoke<AppSettings>("settings_load"),
  listFonts: () => invoke<string[]>("font_list"),
  saveSettings: (settings: AppSettings) => invoke<AppSettings>("settings_save", { settings }),
  loadActivity: () => invoke<Activity[]>("history_activity"),
  clearHistory: () => invoke<void>("history_clear"),
  createBackup: () => invoke<boolean>("backup_create"),
  /* Moving to another computer */
  moveHolds: () => invoke<BackupHolds[]>("move_holds"),
  /** Resolves to where the file is, or nothing when no place was chosen. */
  exportMove: (sections: BackupSection[], withSecrets: boolean, passphrase: string, name: string) =>
    invoke<string | null>("move_export", { sections, withSecrets, passphrase, name }),
  chooseMove: () => invoke<string | null>("move_choose"),
  openMove: (passphrase: string) => invoke<BackupPreview>("move_open", { passphrase }),
  previewMove: (choices: Record<string, BackupChoice>) => invoke<BackupPreview>("move_preview", { choices }),
  importMove: (choices: Record<string, BackupChoice>) => invoke<void>("move_import", { choices }),
  undoMove: () => invoke<void>("move_undo"),
  closeMove: () => invoke<void>("move_close"),
  acceptRelease: (id: string) => invoke<ReleaseApp>("release_accept", { id }),

  restoreBackup: () => invoke<boolean>("backup_restore"),
  hasUpdate: () => invoke<boolean>("update_check"),
  openUpdate: () => invoke<void>("update_open"),
  restart: () => invoke<void>("app_restart"),

  /** In device pixels. */
  placeMaximizeButton: (area: { x: number; y: number; width: number; height: number }) => invoke<void>("title_button_area", { area }),
  onMaximizeButton: (handle: (state: MaximizeState) => void) =>
    listen<MaximizeState>("maximize-button", ({ payload }) => handle(payload)),

  onEvent: (handle: (event: AppEvent) => void) => listen<AppEvent>("app-event", (event) => handle(event.payload)),
};

/** Commands reject with an `AppError`, or with text when Tauri itself refuses a call. */
export function asAppError(error: unknown): AppError {
  if (typeof error === "object" && error !== null && "code" in error) return error as AppError;
  return { code: "INTERNAL", message: String(error), retryable: false, details: null, jumpServerId: null, vpnId: null };
}
