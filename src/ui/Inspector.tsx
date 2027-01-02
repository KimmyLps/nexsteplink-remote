import { FolderOpen, Pencil, Pin, SquareTerminal, Trash2 } from "lucide-react";
import type { ServerView } from "../ipc/bindings/ServerView";
import { ipc } from "../ipc/client";
import type { ServerActivity } from "../lib/activity";
import { formatDate } from "../lib/format";
import { NO_GROUP } from "../lib/groups";
import { jumpChoices } from "../lib/jumps";
import { entrance } from "../lib/tunnels";
import { vpnTo } from "../lib/vpns";
import { loadAutomation } from "../state/automation";
import { attempt } from "../state/errors";
import { connectThrough, goThroughVpn, moveServers, setPicked } from "../state/organise";
import { openServer } from "../state/sessions";
import { ask, get, say, set, tr, useStore, useText } from "../state/store";
import { KIND_CLASSES } from "../terminal/blocks";
import { splitCommand } from "../terminal/shell";
import { KeepSection } from "./KeptWork";
import { activityText, authName } from "./names";
import { GroupOptions, IconButton, ServerOptions, TagName, Tape } from "./parts";
import { toInput } from "./ServerDialog";
import { newTunnel, TunnelSwitch } from "./TunnelsPage";
import { ServerVpnField } from "./VpnSelect";

function LatencyLine({ latencies }: { latencies: number[] }) {
  const recent = latencies.slice(-30);
  const highest = Math.max(...recent, 1);
  const step = 270 / Math.max(recent.length - 1, 1);
  const points = recent.map((value, index) => `${(index * step).toFixed(1)} ${(60 - (value / highest) * 52).toFixed(1)}`);
  return (
    <svg width="100%" height="64" viewBox="0 0 270 64" preserveAspectRatio="none" aria-hidden="true">
      <path d="M0 63.500H270" stroke="var(--line)" />
      <path
        d={`M${points.join("L")}`}
        fill="none"
        stroke="var(--acc)"
        strokeWidth="2"
        vectorEffect="non-scaling-stroke"
        strokeLinejoin="round"
      />
    </svg>
  );
}

function deleteServer(server: ServerView): void {
  const behind = get().servers.filter((other) => other.jumpServerId === server.id).map((other) => other.name);
  if (behind.length > 0) {
    const names = behind.slice(0, 3).join(", ") + (behind.length > 3 ? ` +${behind.length - 3}` : "");
    say(
      tr(
        `ลบไม่ได้ เพราะ ${names} เชื่อมต่อผ่านเครื่องนี้ เปลี่ยนที่เครื่องนั้นก่อน`,
        `Not deleted, because ${names} connects through it. Change that first.`,
      ),
    );
    return;
  }
  ask({
    title: tr(`ลบ ${server.name}`, `Delete ${server.name}`),
    detail: tr(
      "รหัสที่บันทึกไว้จะถูกลบด้วย เซสชันที่เปิดอยู่จะยังใช้ได้จนกว่าคุณจะปิด",
      "Its saved password is deleted too. Open sessions keep working until you close them.",
    ),
    confirm: tr("ลบเซิร์ฟเวอร์", "Delete server"),
    dangerous: true,
    onConfirm: () =>
      void attempt(async () => {
        await ipc.deleteServer(server.id);
        setPicked([server.id], false);
        const servers = get().servers.filter((other) => other.id !== server.id);
        set({ servers, selectedServer: servers[0]?.id ?? null });
        await loadAutomation();
      }),
  });
}

async function togglePin(server: ServerView): Promise<void> {
  await attempt(async () => {
    const input = { ...toInput(server), isPinned: !server.isPinned };
    const saved = await ipc.updateServer(server.id, input, { action: "keep" });
    set(({ servers }) => ({ servers: servers.map((other) => (other.id === server.id ? saved.server : other)) }));
  });
}

export function Inspector({ server, activity }: { server: ServerView; activity: ServerActivity | undefined }) {
  const t = useText();
  const language = useStore((state) => state.settings.appearance.language);
  const hostKeys = useStore((state) => state.hostKeys);
  const groups = useStore((state) => state.groups);
  const tags = useStore((state) => state.tags).filter((tag) => server.tagIds.includes(tag.id));
  const servers = useStore((state) => state.servers);
  const jumps = jumpChoices(servers, server.id);
  const sameAddress = hostKeys.filter((key) => key.hostname === server.hostname && key.port === server.port);
  // Behind another VPN the same address may be another machine.
  const vpnId = vpnTo(servers, server.id);
  const own = sameAddress.filter((key) => key.vpnId === vpnId);
  const keys = own.some(({ status }) => status === "trusted") ? own : sameAddress;
  const trusted = keys.filter((key) => key.status === "trusted");
  const behind = servers.filter((other) => other.jumpServerId === server.id);
  const latencies = activity?.latencies ?? [];
  const average = Math.round(latencies.reduce((sum, value) => sum + value, 0) / Math.max(latencies.length, 1));
  return (
    <aside className="insp" aria-label={t("รายละเอียดเซิร์ฟเวอร์", "Server details")}>
      <div className="col" style={{ gap: 8, alignItems: "flex-start" }}>
        <div className="row" style={{ width: "100%" }}>
          <Tape environment={server.environment} />
          <span className="grow" />
          <IconButton
            label={server.isPinned ? t("เลิกปักหมุด", "Unpin") : t("ปักหมุด", "Pin")}
            pressed={server.isPinned}
            onClick={() => void togglePin(server)}
          >
            <Pin size={16} />
          </IconButton>
          <IconButton label={t("แก้ไข", "Edit")} onClick={() => set({ dialog: { kind: "server", server } })}>
            <Pencil size={16} />
          </IconButton>
          <IconButton label={t("ลบ", "Delete")} onClick={() => deleteServer(server)}>
            <Trash2 size={16} />
          </IconButton>
        </div>
        <h2 style={{ fontSize: 18 }}>{server.name}</h2>
        {server.notes && <p className="mut">{server.notes}</p>}
      </div>
      <div className="row">
        <button className="btn pri grow" onClick={() => openServer(server.id)}>
          <SquareTerminal size={15} />
          {t("เทอร์มินัล", "Terminal")}
        </button>
        <button className="btn grow" onClick={() => openServer(server.id, "files")}>
          <FolderOpen size={15} />
          {t("ไฟล์", "Files")}
        </button>
      </div>
      <dl className="dl">
        <dt>{t("โฮสต์", "Host")}</dt>
        <dd className="mono" style={{ fontSize: 12.5 }}>{server.hostname}</dd>
        <dt>{t("พอร์ต", "Port")}</dt>
        <dd>{server.port}</dd>
        <dt>{t("ผู้ใช้", "User")}</dt>
        <dd>{server.username}</dd>
        <dt>{t("ยืนยันตัวตน", "Sign-in")}</dt>
        <dd>{authName(server.authMethod)}</dd>
        <dt>{t("ครั้งล่าสุด", "Last used")}</dt>
        <dd>{activity?.last ? formatDate(activity.last, language) : t("ยังไม่เคย", "Never")}</dd>
      </dl>
      {jumps.length > 0 && (
        <label className="fld">
          <span>{t("เชื่อมต่อผ่าน", "Connect through")}</span>
          <select
            className="inp"
            value={server.jumpServerId ?? ""}
            onChange={(event) => void connectThrough(server.id, event.target.value || null)}
          >
            <option value="">{t("เชื่อมต่อโดยตรง", "Directly")}</option>
            <ServerOptions servers={jumps} />
          </select>
        </label>
      )}
      <ServerVpnField vpnId={server.vpnId} jumpServerId={server.jumpServerId} onChange={(vpnId) => void goThroughVpn(server.id, vpnId)} />
      {behind.length > 0 && (
        <div className="col" style={{ gap: 5, alignItems: "flex-start" }}>
          <h2>{t("เครื่องที่เชื่อมต่อผ่านเครื่องนี้", "Servers that connect through this one")}</h2>
          {behind.map(({ id, name }) => (
            <button key={id} className="cut" style={{ textDecoration: "underline", textUnderlineOffset: 3, maxWidth: "100%" }} onClick={() => set({ selectedServer: id })}>
              {name}
            </button>
          ))}
        </div>
      )}
      {groups.length > 0 && (
        <label className="fld">
          <span>{t("กลุ่ม", "Group")}</span>
          <select
            className="inp"
            value={server.groupId ?? NO_GROUP}
            onChange={(event) => void moveServers([server.id], event.target.value || null)}
          >
            <GroupOptions root={t("ไม่ได้จัดกลุ่ม", "Ungrouped")} />
          </select>
        </label>
      )}
      <div className="col" style={{ gap: 8 }}>
        <div className="row">
          <h2 className="grow">{t("แท็ก", "Tags")}</h2>
          <button
            className="btn ghost"
            style={{ height: 28, padding: "0 8px" }}
            onClick={() => set({ dialog: { kind: "assignTags", serverIds: [server.id] } })}
          >
            {t("แก้ไข", "Edit")}
          </button>
        </div>
        <div className="row" style={{ flexWrap: "wrap", gap: "6px 14px" }}>
          {tags.map((tag) => (
            <TagName key={tag.id} tag={tag} />
          ))}
          {!tags.length && <span className="mut">{t("ยังไม่มีแท็ก", "No tags yet")}</span>}
        </div>
      </div>
      <KeepSection serverId={server.id} />
      <OnConnectSection serverId={server.id} />
      <TunnelSection serverId={server.id} />
      <div className="col" style={{ gap: 8 }}>
        <h2>{t("เวลาที่ใช้เชื่อมต่อ", "Time to connect")}</h2>
        {latencies.length > 1 && <LatencyLine latencies={latencies} />}
        <p className="mut">
          {latencies.length > 0 && t(`เฉลี่ย ${average} ms `, `${average} ms average, `)}
          {activityText(activity)}
        </p>
      </div>
      <div className="col" style={{ gap: 8 }}>
        <h2>{t("ตัวตนของเซิร์ฟเวอร์", "Server identity")}</h2>
        {trusted.length > 0 ? (
          <>
            <p className="ok">{t("เชื่อถือแล้ว ตรวจทุกครั้งที่เชื่อมต่อ", "Trusted, checked on every connection")}</p>
            {trusted.map((key) => (
              <div key={key.id} className="fp mono">{key.fingerprint}</div>
            ))}
          </>
        ) : keys.length > 0 ? (
          <p className="err">{t("คุณยกเลิกคีย์ของเซิร์ฟเวอร์นี้ไว้", "You revoked this server's key")}</p>
        ) : (
          <p className="mut">
            {t("ยังไม่ได้ยืนยัน จะถามเมื่อเชื่อมต่อ", "Not confirmed yet. You will be asked when you connect.")}
          </p>
        )}
      </div>
    </aside>
  );
}

function OnConnectSection({ serverId }: { serverId: string }) {
  const t = useText();
  const commands = useStore((state) => state.onConnect[serverId]?.commands) ?? [];
  return (
    <div className="col" style={{ gap: 8 }}>
      <div className="row">
        <h2 className="grow">{t("เมื่อเชื่อมต่อ", "On connect")}</h2>
        <button className="btn ghost" style={{ height: 28, padding: "0 8px" }} onClick={() => set({ dialog: { kind: "onConnect", serverId } })}>
          {t("แก้ไข", "Edit")}
        </button>
      </div>
      {commands.length > 0 ? (
        <div className="fp mono">
          {commands.map((command, index) => (
            <div key={index}>
              {splitCommand(command).map(({ kind, text }, place) => (
                <span key={place} className={KIND_CLASSES[kind]}>{text}</span>
              ))}
            </div>
          ))}
        </div>
      ) : (
        <p className="mut">{t("ยังไม่รันคำสั่งใดเอง", "Runs nothing by itself")}</p>
      )}
    </div>
  );
}

function TunnelSection({ serverId }: { serverId: string }) {
  const t = useText();
  const tunnels = useStore((state) => state.tunnels).filter((tunnel) => tunnel.serverId === serverId);
  return (
    <div className="col" style={{ gap: 8 }}>
      <div className="row">
        <h2 className="grow">Tunnel</h2>
        <button className="btn ghost" style={{ height: 28, padding: "0 8px" }} onClick={() => newTunnel(serverId)}>
          {t("สร้าง", "New")}
        </button>
      </div>
      {!tunnels.length && <p className="mut">{t("ยังไม่มี tunnel ผ่านเครื่องนี้", "No tunnels through this server")}</p>}
      {tunnels.map((tunnel) => (
        <div key={tunnel.id} className="row" style={{ gap: 11 }}>
          <TunnelSwitch tunnel={tunnel} />
          <button className="col grow" style={{ minWidth: 0, lineHeight: 1.4 }} onClick={() => set({ screen: "tunnels" })}>
            <span className="cut">{tunnel.name}</span>
            <span className="mono mut" style={{ fontSize: 12 }}>{entrance(tunnel)}</span>
          </button>
        </div>
      ))}
    </div>
  );
}
