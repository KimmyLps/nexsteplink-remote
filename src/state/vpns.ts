// VPNs inside the app. Rust connects them and turns them on for what needs them; this mirrors what it reports
// and decides where the user is asked.
import type { VpnAnswer } from "../ipc/bindings/VpnAnswer";
import type { VpnSave } from "../ipc/bindings/VpnSave";
import type { VpnStatus } from "../ipc/bindings/VpnStatus";
import type { VpnView } from "../ipc/bindings/VpnView";
import { asAppError, ipc } from "../ipc/client";
import { isVpnUp, vpnTo, type VpnLook } from "../lib/vpns";
import { isTunnelOn, startTunnel, tunnelLook } from "./automation";
import { refreshCatalog } from "./data";
import { callForSignIn, vpnGivenUp, vpnTurnedOn } from "./destinations";
import { attempt, errorText } from "./errors";
import { workIn } from "./kept";
import { loadClusters, loadPlace } from "./rancher";
import { serverName } from "./sessions";
import { ask, get, patchPane, say, set, tr, useStore, type Pane, type State } from "./store";

/** Turned on by hand, so the user is there to read why it failed. */
const watched = new Set<string>();
/** A session and its VPN end together, and either may be told of first. */
const TOGETHER_MS = 4000;
const justEnded = new Map<string, number>();

export async function loadVpns(): Promise<void> {
  const [vpns, statuses] = await Promise.all([ipc.listVpns(), ipc.vpnStatuses()]);
  set({ vpns, vpnStatuses: byVpn(statuses) });
  useStore.subscribe((state, before) => {
    if (state.dialog !== before.dialog || state.palette !== before.palette) askNext();
  });
  askNext();
}

const byVpn = (statuses: VpnStatus[]) => Object.fromEntries(statuses.map((status) => [status.vpnId, status]));

/** Also brings how long ago each gateway answered, which no event tells. */
export async function readVpnStatuses(): Promise<void> {
  const statuses = await ipc.vpnStatuses().catch(() => null);
  if (statuses) set({ vpnStatuses: byVpn(statuses) });
}

export function vpnOf(state: State, id: string | null): VpnView | undefined {
  return id === null ? undefined : state.vpns.find((vpn) => vpn.id === id);
}

/** What the gateway said this time, or else what is known from before. */
export function vpnNetworks(state: State, { id, summary }: VpnView): string[] {
  const given = state.vpnStatuses[id]?.networks ?? [];
  return given.length ? given : summary.networks;
}

export function vpnName(id: string | null): string {
  return vpnOf(get(), id)?.name ?? tr("ที่ถูกลบ", "that was deleted");
}

export function vpnLook(state: State, id: string): VpnLook {
  return state.vpnStatuses[id]?.state.kind ?? "off";
}

/** The VPN a pane waits for while it connects. */
export function vpnAwaited(state: State, pane: Pane): string | null {
  if (pane.status !== "connecting" || pane.pod) return null;
  const id = vpnTo(state.servers, pane.serverId);
  return id !== null && ["starting", "asking"].includes(vpnLook(state, id)) ? id : null;
}

export function isAskedInPane(state: State, pane: Pane): boolean {
  const id = vpnAwaited(state, pane);
  return id !== null && vpnLook(state, id) === "asking";
}

/** Panes ask for themselves. Everything else that needs the user does it in a dialog, one at a time. */
function askNext(): void {
  const state = get();
  if (state.dialog || state.palette) return;
  const waiting = state.vpns.find(({ id }) => vpnLook(state, id) === "asking" && !paneFor(state, id));
  if (waiting) set({ dialog: { kind: "vpnSignIn", vpnId: waiting.id } });
}

function paneFor(state: State, id: string): Pane | undefined {
  return Object.values(state.panes).find((pane) => vpnAwaited(state, pane) === id);
}

/** To where it can be answered. */
export function goToVpnQuestion(id: string, show: (pane: Pane) => void): void {
  const pane = paneFor(get(), id);
  if (pane) show(pane);
  else set({ dialog: { kind: "vpnSignIn", vpnId: id } });
}

export function vpnUpdated(status: VpnStatus): void {
  const { vpnId: id, state } = status;
  const before = vpnLook(get(), id);
  set(({ vpnStatuses }) => ({ vpnStatuses: { ...vpnStatuses, [id]: status } }));
  const { dialog } = get();
  const isShown = dialog?.kind === "vpnSignIn" && dialog.vpnId === id;
  switch (state.kind) {
    case "asking":
      callForSignIn(id);
      return askNext();
    case "on":
      if (before === "on") return;
      if (isShown) set({ dialog: null });
      // Something that runs next may open a dialog of its own.
      if (!vpnTurnedOn(id) && isShown) {
        say(tr(`VPN ${vpnName(id)} เปิดแล้ว`, `VPN ${vpnName(id)} is on`));
      }
      watched.delete(id);
      // It tells what the gateway gave, and whether the password is kept now.
      void ipc.listVpns().then((vpns) => set({ vpns }), () => {});
      return carryOn(id);
    case "failed":
      vpnGivenUp(id);
      if (watched.delete(id) && !get().dialog) set({ dialog: { kind: "vpnSignIn", vpnId: id } });
      return;
    case "expired":
    case "off":
      vpnGivenUp(id);
      if (isShown) set({ dialog: null });
      watched.delete(id);
      for (const [paneId, at] of justEnded) {
        justEnded.delete(paneId);
        const pane = get().panes[paneId];
        if (pane && Date.now() - at < TOGETHER_MS) noteVpnEnd(pane);
      }
  }
}

/** Says why a session ended when its VPN did. */
export function noteVpnEnd(pane: Pane): void {
  const state = get();
  const id = pane.pod ? null : vpnTo(state.servers, pane.serverId);
  if (id === null) return;
  const look = vpnLook(state, id);
  if (look === "expired" || look === "off") patchPane(pane.id, { vpnEnd: look });
  else justEnded.set(pane.id, Date.now());
}

/** What stopped for want of this VPN. Terminals have a button instead, so nobody types into a new shell unaware. */
function carryOn(id: string): void {
  const state = get();
  for (const { id: tunnelId } of state.tunnels) {
    const { look, status } = tunnelLook(state, tunnelId);
    const code = status?.error?.code;
    const isCut = look === "failed" && status?.error?.vpnId === id && (code === "VPN_EXPIRED" || code === "VPN_SIGN_IN_NEEDED");
    if (isCut) void startTunnel(tunnelId);
  }
  for (const { id: rancherId, vpnId } of state.ranchers) {
    if (vpnId !== id) continue;
    void loadClusters(rancherId);
    if (state.rancherPlace?.startsWith(`${rancherId}/`) && state.clusters[rancherId]) void loadPlace(state.rancherPlace);
  }
}

export function startVpn(id: string): void {
  watched.add(id);
  void attempt(() => ipc.startVpn(id));
}

export function stopVpn(id: string): void {
  watched.delete(id);
  void attempt(() => ipc.stopVpn(id));
}

export function answerVpn(id: string, answer: VpnAnswer): void {
  void attempt(() => ipc.answerVpn(id, answer));
}

/** What goes through a VPN now. */
export function vpnUses(state: State, id: string) {
  const panes = Object.values(state.panes).filter((pane) => !pane.pod && pane.status === "ready" && vpnTo(state.servers, pane.serverId) === id);
  const tunnels = state.tunnels.filter((tunnel) => isTunnelOn(tunnelLook(state, tunnel.id).look) && vpnTo(state.servers, tunnel.serverId) === id);
  const destinations = state.destinations.filter((one) => one.vpnId === id);
  return { panes, tunnels, destinations, ranchers: state.ranchers.filter(({ vpnId }) => vpnId === id) };
}

export function toggleVpn(vpn: VpnView): void {
  const { id, name } = vpn;
  const state = get();
  const look = vpnLook(state, id);
  if (!isVpnUp(look)) return startVpn(id);
  const { panes, tunnels, ranchers, destinations } = vpnUses(state, id);
  const inUse = destinations.flatMap((one) => {
    const count = state.destinationStatuses[one.id]?.connections ?? 0;
    return count ? [tr(`${one.name} ${count} การเชื่อมต่อ`, `${one.name}, ${count} ${count === 1 ? "connection" : "connections"}`)] : [];
  });
  if (state.browserWindows[id]?.isOpen) inUse.push(tr("หน้าต่างเบราว์เซอร์ที่ผ่าน VPN นี้", "The browser window that goes through this VPN"));
  if (look === "starting" || look === "asking" || (!panes.length && !tunnels.length && !inUse.length)) return stopVpn(id);
  const work = panes.filter((pane) => workIn(pane) !== null);
  let detail = tr(
    "สิ่งที่เปิดอยู่ผ่าน VPN นี้จะถูกตัด ข้อความในเทอร์มินัลยังอยู่ครบ",
    "Everything open through this VPN will be cut off. What is on your terminal screens stays.",
  );
  if (work.some(({ kept }) => kept)) detail += tr(" งานที่ตั้งให้ทำต่อเมื่อสายหลุดจะไม่หยุด", " Work set to run through drops will not stop.");
  if (work.some(({ kept }) => !kept)) detail += tr(" งานที่กำลังรันอยู่จะหยุด", " Work running now will stop.");
  const uses = [
    ...panes.map(({ kind, serverId }) =>
      kind === "terminal" ? tr(`เทอร์มินัล ${serverName(serverId)}`, `Terminal ${serverName(serverId)}`) : tr(`ไฟล์ของ ${serverName(serverId)}`, `Files of ${serverName(serverId)}`),
    ),
    ...tunnels.map((tunnel) => `Tunnel ${tunnel.name}`),
    ...inUse,
    ...(ranchers.length ? ["Rancher"] : []),
  ];
  ask({
    title: tr(`ปิด VPN ${name}`, `Turn off VPN ${name}`),
    detail,
    command: uses.join("\n"),
    confirm: tr("ปิด VPN", "Turn off"),
    cancel: tr("เปิดไว้", "Keep it on"),
    dangerous: true,
    onConfirm: () => stopVpn(id),
  });
}

/** Throws when it can't be saved, for the form to say why. */
export async function saveVpn(input: VpnSave, turnsOn: boolean): Promise<void> {
  const saved = await ipc.saveVpn(input);
  await refreshVpns();
  set({ dialog: null, screen: "vpn" });
  if (turnsOn && !isVpnUp(vpnLook(get(), saved.id))) startVpn(saved.id);
  else say(tr(`บันทึก VPN ${saved.name} แล้ว`, `Saved VPN ${saved.name}`));
}

async function refreshVpns(): Promise<void> {
  const [vpns] = await Promise.all([ipc.listVpns(), refreshCatalog()]);
  set({ vpns });
}

export function deleteVpn(vpn: VpnView): void {
  const { id, name } = vpn;
  const { servers, ranchers, destinations, dialog } = get();
  const own = servers.filter((server) => server.vpnId === id).map((server) => server.name);
  if (ranchers.some(({ vpnId }) => vpnId === id)) own.push("Rancher");
  own.push(...destinations.filter(({ vpnId }) => vpnId === id).map((one) => one.name));
  ask({
    title: tr(`ลบ VPN ${name}`, `Delete VPN ${name}`),
    detail: own.length
      ? tr(
          "รายการด้านล่างยังอยู่ครบ แต่จะเชื่อมต่อไม่ได้จนกว่าจะเลือก VPN ใหม่ โปรแกรมจะไม่เปลี่ยนไปต่อตรงให้เอง เพราะที่อยู่เดียวกันอาจเป็นคนละเครื่อง",
          "These stay, but cannot connect until you pick another VPN. The app never switches them to a direct connection by itself, because the same address may be a different machine.",
        )
      : tr("ไฟล์ คีย์ และรหัสผ่านของ VPN นี้จะถูกลบออกจากที่เก็บรหัสของระบบ", "Its file, keys and passwords are removed from the system keychain."),
    command: own.join("\n") || undefined,
    confirm: tr("ลบ VPN", "Delete VPN"),
    cancel: tr("เก็บไว้", "Keep it"),
    dangerous: true,
    back: dialog ?? undefined,
    onConfirm: () =>
      void attempt(async () => {
        await ipc.deleteVpn(id);
        set({ dialog: null });
        await refreshVpns();
        say(tr(`ลบ VPN ${name} แล้ว`, `Deleted VPN ${name}`), () =>
          void attempt(async () => {
            await ipc.restoreVpn();
            await refreshVpns();
          }),
        );
      }),
  });
}

export async function goThroughForRancher(rancherId: string, vpnId: string | null): Promise<void> {
  await attempt(async () => {
    const saved = await ipc.rancherGoThrough(rancherId, vpnId);
    set(({ ranchers }) => ({ ranchers: ranchers.map((one) => (one.id === rancherId ? saved : one)) }));
    await loadClusters(rancherId);
    const { rancherPlace } = get();
    if (rancherPlace?.startsWith(`${rancherId}/`)) await loadPlace(rancherPlace);
  });
}

/** The words of an error that came from saving, where Rust's own are about one field. */
export function saveError(reason: unknown): string {
  const error = asAppError(reason);
  if (error.code === "CONFLICT") return tr("มี VPN ชื่อนี้แล้ว ใช้ชื่ออื่น", "That name is taken. Use another one.");
  return error.code === "VALIDATION_FAILED" ? error.message : errorText(error);
}
