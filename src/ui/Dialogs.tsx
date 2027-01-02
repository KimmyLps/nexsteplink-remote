import { useState, type FormEvent } from "react";
import { asAppError } from "../ipc/client";
import { errorText } from "../state/errors";
import { useStore, useText, type Dialog, type Question } from "../state/store";
import { ChatDialog } from "./ChatDialog";
import { GroupDialog } from "./GroupDialog";
import { LogSourcesDialog } from "./LogSourcesDialog";
import { NeedsTmuxDialog } from "./KeptWork";
import { OnConnectDialog } from "./OnConnectDialog";
import { closeOverlays, Modal } from "./parts";
import { NamespacesDialog, RancherDialog, WorkloadChangeDialog } from "./RancherDialogs";
import { NewReleaseDialog, NewStepDialog } from "./ReleaseDialogs";
import { PodShellDialog } from "./PodPane";
import { ServerDialog } from "./ServerDialog";
import { SnippetDialog } from "./SnippetsPage";
import { SyncPairDialog } from "./SyncPairDialog";
import { AssignTagsDialog, ManageTagsDialog } from "./TagDialogs";
import { DestinationDialog, DestinationUse } from "./DestinationDialog";
import { BrowserDialog } from "./BrowserDialog";
import { TunnelDialog } from "./TunnelDialog";
import { VpnSignInDialog } from "./VpnAsk";
import { VpnDialog } from "./VpnDialog";

export function Dialogs() {
  const dialog = useStore((state) => state.dialog);
  switch (dialog?.kind) {
    case "server":
      return <ServerDialog server={dialog.server} command={dialog.command} />;
    case "group":
      return <GroupDialog dialog={dialog} />;
    case "assignTags":
      return <AssignTagsDialog serverIds={dialog.serverIds} />;
    case "manageTags":
      return <ManageTagsDialog />;
    case "snippet":
      return <SnippetDialog snippet={dialog.snippet} />;
    case "onConnect":
      return <OnConnectDialog serverId={dialog.serverId} />;
    case "needsTmux":
      return <NeedsTmuxDialog serverId={dialog.serverId} check={dialog.check} />;
    case "tunnel":
      return <TunnelDialog tunnel={dialog.tunnel} serverId={dialog.serverId} />;
    case "vpn":
      return <VpnDialog vpn={dialog.vpn} kindTo={dialog.kindTo} />;
    case "destination":
      return <DestinationDialog destination={dialog.destination} />;
    case "browsers":
      return <BrowserDialog page={dialog.page} />;
    case "destinationUse":
      return <DestinationUse key={dialog.id} id={dialog.id} isNew={dialog.isNew} oldPort={dialog.oldPort} />;
    case "vpnSignIn":
      return <VpnSignInDialog key={dialog.vpnId} vpnId={dialog.vpnId} />;
    case "syncPair":
      return <SyncPairDialog pair={dialog.pair} />;
    case "rancher":
      return <RancherDialog rancher={dialog.rancher} />;
    case "namespaces":
      return <NamespacesDialog rancherId={dialog.rancherId} />;
    case "workload":
      return <WorkloadChangeDialog change={dialog.change} />;
    case "newRelease":
      return <NewReleaseDialog from={dialog.from} />;
    case "newStep":
      return <NewStepDialog />;
    case "name":
      return <NameDialog dialog={dialog} />;
    case "podShell":
      return <PodShellDialog {...dialog} />;
    case "logSources":
      return <LogSourcesDialog />;
    case "chat":
      return <ChatDialog service={dialog.service} chat={dialog.chat} />;
    case "question":
      return <QuestionDialog question={dialog.question} />;
    default:
      return null;
  }
}

function QuestionDialog({ question }: { question: Question }) {
  const t = useText();
  const { title, detail, command, confirm, cancel, dangerous, onConfirm, other } = question;
  return (
    <Modal label={title} alert width={460} isLight>
      <div className="col" style={{ padding: "22px 24px", gap: 14 }}>
        <h1>{title}</h1>
        <p>{detail}</p>
        {command && (
          <div className="fp mono" style={{ whiteSpace: "pre-wrap", maxHeight: 200, overflow: "auto" }}>{command}</div>
        )}
        <div className="row" style={{ justifyContent: "flex-end", flexWrap: "wrap" }}>
          <button className={dangerous ? "btn pri" : "btn"} data-autofocus onClick={closeOverlays}>
            {cancel ?? (confirm === null ? t("ปิด", "Close") : t("ยกเลิก", "Cancel"))}
          </button>
          {other && (
            <button
              className="btn"
              onClick={() => {
                closeOverlays();
                other.run();
              }}
            >
              {other.label}
            </button>
          )}
          {confirm !== null && (
            <button
              className={dangerous ? "btn bad" : "btn pri"}
              onClick={() => {
                closeOverlays();
                onConfirm?.();
              }}
            >
              {confirm}
            </button>
          )}
        </div>
      </div>
    </Modal>
  );
}

function NameDialog({ dialog }: { dialog: Extract<Dialog, { kind: "name" }> }) {
  const t = useText();
  const [name, setName] = useState(dialog.value);
  const [error, setError] = useState<string | null>(null);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!name.trim()) return;
    dialog.onSubmit(name.trim()).then(closeOverlays, (reason: unknown) => setError(errorText(asAppError(reason))));
  };
  return (
    <Modal label={dialog.title} width={460}>
      <form className="col" style={{ padding: "22px 24px", gap: 14 }} onSubmit={submit}>
        <h1>{dialog.title}</h1>
        <label className="fld">
          <span>{dialog.label}</span>
          <input
            className="inp"
            data-autofocus
            spellCheck={false}
            value={name}
            onChange={(event) => {
              setName(event.target.value);
              setError(null);
            }}
          />
        </label>
        {error && (
          <p className="err" role="alert">
            {error}
          </p>
        )}
        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button type="button" className="btn" onClick={closeOverlays}>
            {t("ยกเลิก", "Cancel")}
          </button>
          <button className="btn pri" disabled={!name.trim()}>
            {dialog.confirm}
          </button>
        </div>
      </form>
    </Modal>
  );
}
