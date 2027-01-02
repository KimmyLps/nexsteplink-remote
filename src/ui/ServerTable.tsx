import { ChevronRight, FolderOpen, Pencil, Plus } from "lucide-react";
import { memo, useMemo } from "react";
import type { ServerTag } from "../ipc/bindings/ServerTag";
import type { ServerView } from "../ipc/bindings/ServerView";
import type { ServerActivity } from "../lib/activity";
import { groupRows, isWithin, NO_GROUP, type TableRow } from "../lib/groups";
import { passedNames } from "../lib/jumps";
import { vpnTo } from "../lib/vpns";
import { moveGroup, moveServers, serverCount, setCollapsed, setPicked } from "../state/organise";
import { openServer } from "../state/sessions";
import { get, set, useStore, useText, type Pane, type PaneStatus } from "../state/store";
import { vpnOf } from "../state/vpns";
import { activityText } from "./names";
import { ARIA_CHECKED, CheckMark, IconButton, Led, overallStatus, TagName, Tape, type CheckState } from "./parts";
import { useRowDrag, type Dragged } from "./row-drag";

const SHOWN_TAGS = 2;

/** One bar per day; a day with a failure is marked in red. */
function ActivityBars({ activity }: { activity: ServerActivity | undefined }) {
  const days = activity?.days ?? Array.from({ length: 30 }, () => ({ connected: 0, failed: 0 }));
  const paths = { quiet: "", connected: "", failed: "" };
  days.forEach(({ connected, failed }, index) => {
    const x = 2 + index * 4;
    if (failed) paths.failed += `M${x} 20v-17`;
    else if (connected) paths.connected += `M${x} 20v-${Math.min(17, 5 + connected * 2)}`;
    else paths.quiet += `M${x} 20v-2`;
  });
  return (
    <svg style={{ width: "100%", maxWidth: 128, display: "block" }} viewBox="0 0 120 22" role="img" aria-label={activityText(activity)}>
      <title>{activityText(activity)}</title>
      <path d={paths.quiet} stroke="var(--line)" strokeWidth="2.5" />
      <path d={paths.connected} stroke="var(--acc)" strokeWidth="2.5" />
      <path d={paths.failed} stroke="var(--err)" strokeWidth="2.5" />
    </svg>
  );
}

function statusesOf(panes: Record<string, Pane>): Map<string | null, PaneStatus> {
  const byServer = new Map<string | null, Pane[]>();
  for (const pane of Object.values(panes)) {
    byServer.set(pane.serverId, [...(byServer.get(pane.serverId) ?? []), pane]);
  }
  return new Map([...byServer].map(([serverId, panes]) => [serverId, overallStatus(panes)]));
}

function describe(row: HTMLElement): { what: Dragged; label: string } | null {
  const { servers, groups, pickedServers } = get();
  const { server: serverId, group: groupId } = row.dataset;
  if (serverId) {
    const serverIds = pickedServers.has(serverId) ? [...pickedServers] : [serverId];
    const name = servers.find((server) => server.id === serverId)?.name ?? "";
    return { what: { serverIds }, label: serverIds.length > 1 ? serverCount(serverIds.length) : name };
  }
  const group = groups.find((group) => group.id === groupId);
  return group ? { what: { groupId: group.id }, label: group.name } : null;
}

function canDrop(what: Dragged, groupId: string | null): boolean {
  return "serverIds" in what || !isWithin(get().groups, groupId, what.groupId);
}

function drop(what: Dragged, groupId: string | null): void {
  void ("serverIds" in what ? moveServers(what.serverIds, groupId) : moveGroup(what.groupId, groupId));
}

export function ServerTable(props: {
  servers: ServerView[];
  filtering: boolean;
  grouped: boolean;
  activity: Map<string, ServerActivity>;
  selectedId: string | null;
}) {
  const t = useText();
  const { servers, filtering, grouped } = props;
  const groups = useStore((state) => state.groups);
  const tags = useStore((state) => state.tags);
  const collapsed = useStore((state) => state.collapsedGroups);
  const picked = useStore((state) => state.pickedServers);
  const panes = useStore((state) => state.panes);
  const statuses = useMemo(() => statusesOf(panes), [panes]);
  const { drag, over, ghost, onPointerDown } = useRowDrag(describe, canDrop, drop);

  const rows: TableRow[] = grouped
    ? groupRows(groups, servers, collapsed, { emptyGroups: !filtering, ungrouped: !filtering && drag !== null })
    : servers.map((server) => ({ kind: "server", server, depth: 0 }));
  return (
    <div className="scrollx">
      <table className={`tb srv ${drag ? "dragging" : ""}`}>
        <thead>
          <tr>
            <th scope="col" style={{ width: "35%" }}>{t("ชื่อ", "Name")}</th>
            <th scope="col" style={{ width: "15%" }}>{t("สภาพแวดล้อม", "Environment")}</th>
            <th scope="col" style={{ width: "12%" }}>{t("แท็ก", "Tags")}</th>
            <th scope="col" style={{ width: "15%" }}>{t("30 วันล่าสุด", "Last 30 days")}</th>
            <th scope="col" style={{ width: "23%" }} aria-label={t("คำสั่ง", "Actions")} />
          </tr>
        </thead>
        <tbody onPointerDown={grouped ? onPointerDown : undefined}>
          {rows.map((row) =>
            row.kind === "group" ? (
              <GroupRow
                key={row.group?.id ?? NO_GROUP}
                row={row}
                picked={picked}
                connected={row.servers.filter((server) => statuses.get(server.id) === "ready").length}
                target={over !== undefined && over === (row.group?.id ?? null)}
              />
            ) : (
              <ServerRow
                key={row.server.id}
                server={row.server}
                depth={row.depth}
                grouped={grouped}
                status={statuses.get(row.server.id) ?? "idle"}
                activity={props.activity.get(row.server.id)}
                tags={tags}
                picked={picked.has(row.server.id)}
                selected={row.server.id === props.selectedId}
                target={over !== undefined && over === row.server.groupId}
              />
            ),
          )}
        </tbody>
      </table>
      {drag && (
        <div ref={ghost} className="dragged">
          {drag.label}
        </div>
      )}
    </div>
  );
}

function CheckButton({ state, label, onClick }: { state: CheckState; label: string; onClick?: () => void }) {
  return (
    <button
      className="cbb"
      role="checkbox"
      aria-checked={ARIA_CHECKED[state]}
      aria-label={label}
      disabled={!onClick}
      onClick={onClick}
    >
      <CheckMark state={state} />
    </button>
  );
}

function GroupRow(props: {
  row: Extract<TableRow, { kind: "group" }>;
  picked: ReadonlySet<string>;
  connected: number;
  target: boolean;
}) {
  const t = useText();
  const { group, depth, open, servers } = props.row;
  const name = group?.name ?? t("ไม่ได้จัดกลุ่ม", "Ungrouped");
  const ids = servers.map((server) => server.id);
  const count = ids.filter((id) => props.picked.has(id)).length;
  const state = !count ? "none" : count === ids.length ? "all" : "some";
  const live = props.connected ? t(`, เชื่อมต่ออยู่ ${props.connected}`, `, ${props.connected} connected`) : "";
  return (
    <tr className={`gr ${props.target ? "ov1" : ""}`} data-group={group?.id ?? NO_GROUP}>
      <th scope="row">
        <div className="row" style={{ paddingLeft: depth * 20 }}>
          <CheckButton
            state={state}
            label={t(`เลือกทั้งกลุ่ม ${name}`, `Select all in ${name}`)}
            onClick={ids.length ? () => setPicked(ids, state !== "all") : undefined}
          />
          <button className="cellb" aria-expanded={open} onClick={() => setCollapsed(group?.id ?? NO_GROUP, open)}>
            <ChevronRight size={14} className={`chev ${open ? "open" : ""}`} />
            <span className="cut">{name}</span>
          </button>
        </div>
      </th>
      <td className="mut" colSpan={3}>
        {ids.length ? serverCount(ids.length) + live : t("ว่าง ลากเซิร์ฟเวอร์มาวางได้", "Empty. Drag servers here.")}
      </td>
      <td>
        {group && (
          <div className="row" style={{ justifyContent: "flex-end", gap: 2 }}>
            <IconButton
              label={t("สร้างกลุ่มย่อย", "New subgroup")}
              onClick={() => set({ dialog: { kind: "group", group: null, parentId: group.id } })}
            >
              <Plus size={16} />
            </IconButton>
            <IconButton
              label={t("แก้ไขกลุ่ม", "Edit group")}
              onClick={() => set({ dialog: { kind: "group", group, parentId: group.parentId } })}
            >
              <Pencil size={15} />
            </IconButton>
          </div>
        )}
      </td>
    </tr>
  );
}

/** Drawn again only when its own server changes, so long lists stay quick. */
const ServerRow = memo(function ServerRow(props: {
  server: ServerView;
  depth: number;
  grouped: boolean;
  status: PaneStatus;
  activity: ServerActivity | undefined;
  tags: ServerTag[];
  picked: boolean;
  selected: boolean;
  target: boolean;
}) {
  const t = useText();
  const { server, status, picked } = props;
  const passed = useStore((state) => passedNames(state.servers, server.id));
  const vpnId = useStore((state) => vpnTo(state.servers, server.id));
  const vpn = useStore((state) => vpnOf(state, vpnId))?.name;
  let way = passed && t(` ผ่าน ${passed}`, ` through ${passed}`);
  if (vpn) way = t(` ผ่าน VPN ${vpn}`, ` through VPN ${vpn}`) + (passed && `, ${passed}`);
  else if (vpnId) way = t(" VPN ที่ใช้ถูกลบไปแล้ว", ", its VPN was deleted");
  const tags = props.tags.filter((tag) => server.tagIds.includes(tag.id));
  return (
    <tr
      className={`${props.selected ? "on" : ""} ${props.target ? "ov1" : ""}`}
      data-server={server.id}
      data-group={props.grouped ? (server.groupId ?? NO_GROUP) : undefined}
    >
      <th scope="row">
        <div className="row" style={{ paddingLeft: props.depth * 20 }}>
          <CheckButton
            state={picked ? "all" : "none"}
            label={t(`เลือก ${server.name}`, `Select ${server.name}`)}
            onClick={() => setPicked([server.id], !picked)}
          />
          <button
            className="cellb"
            onClick={() => set({ selectedServer: server.id })}
            onDoubleClick={() => openServer(server.id)}
          >
            <Led status={status} />
            <span className="nmh">
              <span className="cut">{server.name}</span>
              <span className="mut cut hst" title={server.hostname + way}>
                <span className="mono">{server.hostname}</span>
                {way}
              </span>
            </span>
          </button>
        </div>
      </th>
      <td>
        <Tape environment={server.environment} />
      </td>
      <td title={tags.map((tag) => tag.name).join(", ")}>
        <div className="row tgs">
          {tags.slice(0, SHOWN_TAGS).map((tag) => (
            <TagName key={tag.id} tag={tag} />
          ))}
          {tags.length > SHOWN_TAGS && <span className="mut">+{tags.length - SHOWN_TAGS}</span>}
        </div>
      </td>
      <td>
        <ActivityBars activity={props.activity} />
      </td>
      <td>
        <div className="row" style={{ justifyContent: "flex-end", gap: 4 }}>
          <IconButton label={t("เปิดไฟล์", "Open files")} onClick={() => openServer(server.id, "files")}>
            <FolderOpen size={17} />
          </IconButton>
          <button className="btn" onClick={() => openServer(server.id)}>
            {status === "ready" ? t("ไปที่แท็บ", "Go to tab") : t("เชื่อมต่อ", "Connect")}
          </button>
        </div>
      </td>
    </tr>
  );
});
