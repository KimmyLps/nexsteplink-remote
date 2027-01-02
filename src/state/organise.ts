// Groups and tags: the changes, their messages and how to undo them.
import type { ServerGroup } from "../ipc/bindings/ServerGroup";
import type { ServerPlace } from "../ipc/bindings/ServerPlace";
import type { ServerTag } from "../ipc/bindings/ServerTag";
import { ipc } from "../ipc/client";
import { groupPath, isWithin, NO_GROUP, sameName } from "../lib/groups";
import { nextTagColor } from "../lib/tags";
import { refreshCatalog } from "./data";
import { attempt } from "./errors";
import { ask, get, say, set, tr, type Dialog } from "./store";

export function serverCount(count: number): string {
  return tr(`${count} เครื่อง`, count === 1 ? "1 server" : `${count} servers`);
}

export function placeName(groupId: string | null): string {
  return groupPath(get().groups, groupId) || tr("ไม่ได้จัดกลุ่ม", "Ungrouped");
}

function toggled(items: ReadonlySet<string>, ids: string[], on: boolean): Set<string> {
  const next = new Set(items);
  for (const id of ids) {
    if (on) next.add(id);
    else next.delete(id);
  }
  return next;
}

export function setCollapsed(groupId: string, collapsed: boolean): void {
  set((state) => ({ collapsedGroups: toggled(state.collapsedGroups, [groupId], collapsed) }));
}

export function setPicked(serverIds: string[], on: boolean): void {
  set((state) => ({ pickedServers: toggled(state.pickedServers, serverIds, on) }));
}

export function toggleTagFilter(tagId: string): void {
  set(({ tagFilter }) => ({ tagFilter: toggled(tagFilter, [tagId], !tagFilter.has(tagId)) }));
}

async function place(places: ServerPlace[]): Promise<void> {
  await ipc.placeServers(places);
  const byId = new Map(places.map(({ serverId, groupId }) => [serverId, groupId]));
  set(({ servers }) => ({
    servers: servers.map((server) => {
      const groupId = byId.get(server.id);
      return groupId === undefined ? server : { ...server, groupId };
    }),
  }));
}

export async function moveServers(serverIds: string[], groupId: string | null): Promise<void> {
  const moving = get().servers.filter((server) => serverIds.includes(server.id));
  if (moving.every((server) => server.groupId === groupId)) return;
  const before = moving.map((server) => ({ serverId: server.id, groupId: server.groupId }));
  const what = moving.length === 1 ? moving[0]!.name : serverCount(moving.length);
  await attempt(async () => {
    await place(moving.map((server) => ({ serverId: server.id, groupId })));
    setCollapsed(groupId ?? NO_GROUP, false);
    say(
      tr(`ย้าย ${what} ไป ${placeName(groupId)} แล้ว`, `Moved ${what} to ${placeName(groupId)}`),
      () => void attempt(() => place(before)),
    );
  });
}

/** Why the group can't have this name or place, or nothing. */
export function groupProblem(id: string | null, name: string, parentId: string | null): string | null {
  const { groups } = get();
  if (!name.trim()) return tr("ตั้งชื่อกลุ่มก่อน", "Give the group a name");
  if (id && isWithin(groups, parentId, id)) {
    return tr("ย้ายกลุ่มเข้าไปในกลุ่มย่อยของตัวเองไม่ได้", "A group can't go inside its own subgroup");
  }
  if (groups.some((group) => group.id !== id && group.parentId === parentId && sameName(group.name, name))) {
    return tr("มีกลุ่มชื่อนี้ในที่เดียวกันแล้ว", "There is already a group with this name here");
  }
  return null;
}

export async function moveGroup(id: string, parentId: string | null): Promise<void> {
  const group = get().groups.find((group) => group.id === id);
  if (!group || group.parentId === parentId) return;
  const problem = groupProblem(id, group.name, parentId);
  if (problem) return say(problem);
  const nest = async (parentId: string | null) => {
    await ipc.updateGroup({ ...group, parentId });
    await refreshCatalog();
  };
  await attempt(async () => {
    await nest(parentId);
    if (parentId) setCollapsed(parentId, false);
    say(
      parentId
        ? tr(
            `ย้ายกลุ่ม ${group.name} ไปไว้ใน ${placeName(parentId)} แล้ว`,
            `Moved group ${group.name} into ${placeName(parentId)}`,
          )
        : tr(`ย้ายกลุ่ม ${group.name} ออกมาชั้นนอกสุดแล้ว`, `Moved group ${group.name} to the top level`),
      () => void attempt(() => nest(group.parentId)),
    );
  });
}

/** Creates a group, and moves `serverIds` into it. Rejects when the core refuses. */
export async function createGroup(name: string, parentId: string | null, serverIds: string[]): Promise<void> {
  const group = await ipc.createGroup(name, parentId);
  if (serverIds.length) await ipc.placeServers(serverIds.map((serverId) => ({ serverId, groupId: group.id })));
  await refreshCatalog();
  set({ grouped: true });
  if (parentId) setCollapsed(parentId, false);
  say(
    serverIds.length
      ? tr(
          `สร้างกลุ่ม ${group.name} พร้อม ${serverIds.length} เครื่องแล้ว`,
          `Created group ${group.name} with ${serverCount(serverIds.length)}`,
        )
      : tr(`สร้างกลุ่ม ${group.name} แล้ว`, `Created group ${group.name}`),
  );
}

export async function updateGroup(group: ServerGroup): Promise<void> {
  const saved = await ipc.updateGroup(group);
  await refreshCatalog();
  if (saved.parentId) setCollapsed(saved.parentId, false);
  say(tr(`บันทึกกลุ่ม ${saved.name} แล้ว`, `Saved group ${saved.name}`));
}

export function deleteGroup(group: ServerGroup, back: Dialog): void {
  const { servers, groups } = get();
  const inside = servers.filter((server) => server.groupId === group.id).length;
  const subgroups = groups.filter((other) => other.parentId === group.id).length;
  const contents = [
    inside && tr(`${inside} เซิร์ฟเวอร์`, serverCount(inside)),
    subgroups && tr(`${subgroups} กลุ่มย่อย`, subgroups === 1 ? "1 subgroup" : `${subgroups} subgroups`),
  ]
    .filter(Boolean)
    .join(tr(" และ ", " and "));
  const target = group.parentId
    ? tr(`จะย้ายไปอยู่ที่ ${placeName(group.parentId)}`, `will move to ${placeName(group.parentId)}`)
    : tr("จะย้ายออกมาอยู่ชั้นนอกสุด", "will move to the top level");
  ask({
    title: tr(`ลบกลุ่ม ${group.name}`, `Delete group ${group.name}`),
    detail: contents
      ? tr(
          `ไม่มีเซิร์ฟเวอร์ใดถูกลบ ${contents}ในกลุ่มนี้${target}`,
          `No server is deleted. The ${contents} in this group ${target}.`,
        )
      : tr("กลุ่มนี้ว่างอยู่", "This group is empty."),
    cancel: tr("เก็บไว้", "Keep it"),
    confirm: tr("ลบกลุ่ม", "Delete group"),
    dangerous: true,
    back,
    onConfirm: () => {
      set({ dialog: null });
      void attempt(async () => {
        const deleted = await ipc.deleteGroup(group.id);
        await refreshCatalog();
        say(tr(`ลบกลุ่ม ${group.name} แล้ว`, `Deleted group ${group.name}`), () =>
          void attempt(async () => {
            await ipc.restoreGroup(deleted);
            await refreshCatalog();
          }),
        );
      });
    },
  });
}

export async function assignTag(tagId: string, serverIds: string[], on: boolean): Promise<void> {
  await ipc.assignTag(tagId, serverIds, on);
  const changed = new Set(serverIds);
  set(({ servers }) => ({
    servers: servers.map((server) => {
      if (!changed.has(server.id) || server.tagIds.includes(tagId) === on) return server;
      const tagIds = on ? [...server.tagIds, tagId] : server.tagIds.filter((id) => id !== tagId);
      return { ...server, tagIds };
    }),
  }));
}

export async function createTag(name: string): Promise<ServerTag> {
  const tag = await ipc.createTag(name, nextTagColor(get().tags));
  await refreshCatalog();
  return tag;
}

export async function updateTag(tag: ServerTag): Promise<void> {
  await ipc.updateTag(tag);
  await refreshCatalog();
}

export function deleteTag(tag: ServerTag): void {
  const used = get().servers.filter((server) => server.tagIds.includes(tag.id)).length;
  const remove = () =>
    void attempt(async () => {
      const deleted = await ipc.deleteTag(tag.id);
      set((state) => ({ tagFilter: toggled(state.tagFilter, [tag.id], false) }));
      await refreshCatalog();
      say(tr(`ลบแท็ก ${tag.name} แล้ว`, `Deleted tag ${tag.name}`), () =>
        void attempt(async () => {
          await ipc.restoreTag(deleted);
          await refreshCatalog();
        }),
      );
    });
  if (!used) return remove();
  ask({
    title: tr(`ลบแท็ก ${tag.name}`, `Delete tag ${tag.name}`),
    detail: tr(
      `แท็กนี้จะหายไปจาก ${used} เซิร์ฟเวอร์ ตัวเซิร์ฟเวอร์ยังอยู่ครบ`,
      `It will be removed from ${serverCount(used)}. The servers stay.`,
    ),
    cancel: tr("เก็บไว้", "Keep it"),
    confirm: tr("ลบแท็ก", "Delete tag"),
    dangerous: true,
    back: { kind: "manageTags" },
    onConfirm: remove,
  });
}

/** From the next connection on. Only for a server that is reached directly. */
export async function goThroughVpn(serverId: string, vpnId: string | null): Promise<void> {
  const server = get().servers.find((server) => server.id === serverId);
  if (!server) return;
  const save = async (vpnId: string | null) => {
    const { id, hasCredential, ...input } = get().servers.find((server) => server.id === serverId) ?? server;
    const saved = await ipc.updateServer(id, { ...input, vpnId }, { action: "keep" });
    set(({ servers }) => ({ servers: servers.map((other) => (other.id === id ? saved.server : other)) }));
  };
  const before = server.vpnId;
  await attempt(async () => {
    await save(vpnId);
    const vpn = get().vpns.find((vpn) => vpn.id === vpnId);
    say(
      vpn
        ? tr(`${server.name} จะผ่าน VPN ${vpn.name} ตั้งแต่การเชื่อมต่อครั้งถัดไป`, `${server.name} goes through VPN ${vpn.name} from the next connection`)
        : tr(`${server.name} จะไม่ผ่าน VPN`, `${server.name} no longer uses a VPN`),
      () => void attempt(() => save(before)),
    );
  });
}

/** Changes which server another one is reached through. */
export async function connectThrough(serverId: string, jumpServerId: string | null): Promise<void> {
  const server = get().servers.find((server) => server.id === serverId);
  if (!server) return;
  const save = async (jumpServerId: string | null) => {
    const { id, hasCredential, ...input } = get().servers.find((server) => server.id === serverId) ?? server;
    const saved = await ipc.updateServer(id, { ...input, jumpServerId }, { action: "keep" });
    set(({ servers }) => ({ servers: servers.map((other) => (other.id === id ? saved.server : other)) }));
  };
  const before = server.jumpServerId;
  await attempt(async () => {
    await save(jumpServerId);
    const jump = get().servers.find((other) => other.id === jumpServerId);
    say(
      jump
        ? tr(`${server.name} เชื่อมต่อผ่าน ${jump.name} แล้ว`, `${server.name} now connects through ${jump.name}`)
        : tr(`${server.name} เชื่อมต่อโดยตรงแล้ว`, `${server.name} now connects directly`),
      () => void attempt(() => save(before)),
    );
  });
}
