// Programs outside the app that use its VPNs. Rust keeps the ports open and opens the browser windows; this
// mirrors what it reports, and calls the user when a program waits for a sign-in.
import type { BrowserKind } from "../ipc/bindings/BrowserKind";
import type { BrowserWindow } from "../ipc/bindings/BrowserWindow";
import type { Destination } from "../ipc/bindings/Destination";
import type { DestinationInput } from "../ipc/bindings/DestinationInput";
import type { DestinationStatus } from "../ipc/bindings/DestinationStatus";
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { asAppError, ipc } from "../ipc/client";
import { BROWSERS, isDatabase, LOCAL_HOST } from "../lib/destinations";
import { isVpnUp } from "../lib/vpns";
import { changeSettings } from "./data";
import { attempt, errorText } from "./errors";
import { get, say, set, tr, type State, type WebPage } from "./store";
import { startVpn, vpnLook, vpnName } from "./vpns";

/** What was asked for while a VPN was off. */
let next: { vpnId: string; run: () => void } | null = null;
/** VPNs the user was called for, until they are on or given up. */
const called = new Set<string>();

export async function loadDestinations(): Promise<void> {
  const [destinations, statuses, windows, browsers] = await Promise.all([
    ipc.listDestinations(),
    ipc.destinationStatuses(),
    ipc.browserWindows(),
    ipc.listBrowsers(),
  ]);
  set({
    destinations,
    destinationStatuses: Object.fromEntries(statuses.map((status) => [status.destinationId, status])),
    browserWindows: Object.fromEntries(windows.map((window) => [window.vpnId, window])),
    browsers,
  });
}

export function browserUpdated(window: BrowserWindow): void {
  const { vpnId, isSilent } = window;
  const wasSilent = get().browserWindows[vpnId]?.isSilent;
  set(({ browserWindows }) => ({ browserWindows: { ...browserWindows, [vpnId]: window } }));
  if (!isSilent || wasSilent) return;
  const browser = chosenBrowser(get());
  const name = browser ? BROWSERS[browser] : tr("เบราว์เซอร์", "The browser");
  say(
    tr(
      `${name} ยังไม่ได้ผ่าน VPN ${vpnName(vpnId)} ถ้าหน้าเว็บไม่ขึ้น ให้เลือกเบราว์เซอร์อื่นในหน้า VPN`,
      `${name} has not come through VPN ${vpnName(vpnId)} yet. If the page does not open, pick another browser on the VPN page.`,
    ),
  );
}

/** Calls the user once for each sign-in. The program and the VPN report in either order. */
export function callForSignIn(vpnId: string): void {
  const state = get();
  const [destination] = waitingFor(state, vpnId);
  if (!destination || called.has(vpnId) || vpnLook(state, vpnId) !== "asking") return;
  called.add(vpnId);
  const vpn = vpnName(vpnId);
  void ipc
    .callOver(tr(`VPN ${vpn} รอให้คุณเข้าระบบ`, `VPN ${vpn} is waiting for you to sign in`), tr(`${destination.name} ต้องใช้ VPN นี้`, `${destination.name} needs it`))
    .catch(() => {});
}

export function destinationUpdated(status: DestinationStatus): void {
  set(({ destinationStatuses }) => ({ destinationStatuses: { ...destinationStatuses, [status.destinationId]: status } }));
  const destination = get().destinations.find(({ id }) => id === status.destinationId);
  if (destination) callForSignIn(destination.vpnId);
}

/** The destinations whose programs were turned away because this VPN needs a sign-in. */
export function waitingFor(state: State, vpnId: string): Destination[] {
  return state.destinations.filter((one) => one.vpnId === vpnId && state.destinationStatuses[one.id]?.wantsSignIn);
}

/** Tells the user to try again in the program, which can't be told itself. `true` when it did. */
export function vpnTurnedOn(vpnId: string): boolean {
  const waiting = waitingFor(get(), vpnId);
  called.delete(vpnId);
  if (next?.vpnId === vpnId) {
    const { run } = next;
    next = null;
    run();
  }
  if (!waiting.length) return false;
  const isDb = waiting.every(({ kind }) => isDatabase(kind));
  const title = tr(`VPN ${vpnName(vpnId)} เปิดแล้ว`, `VPN ${vpnName(vpnId)} is on`);
  const advice = isDb
    ? tr("กลับไปกดต่อในโปรแกรม DB อีกครั้ง", "Connect again in your database program")
    : tr("กลับไปกดต่อในโปรแกรมนั้นอีกครั้ง", "Connect again in your program");
  say(tr(`${title} ${advice}`, `${title}. ${advice}.`));
  // Signing in may have ended in a browser.
  void ipc.callOver(title, advice).catch(() => {});
  return true;
}

export function vpnGivenUp(vpnId: string): void {
  called.delete(vpnId);
  if (next?.vpnId === vpnId) next = null;
}

/** Runs something once the VPN is on, and turns it on first when it isn't. */
export function withVpn(vpnId: string, run: () => void): void {
  const look = vpnLook(get(), vpnId);
  if (look === "on") return run();
  next = { vpnId, run };
  if (!isVpnUp(look)) startVpn(vpnId);
}

export function localAddress({ localPort }: Pick<Destination, "localPort">): string {
  return `${LOCAL_HOST}:${localPort}`;
}

export function farAddress({ host, port, kind }: Destination): string {
  return kind === "web" ? host : `${host}:${port}`;
}

export async function copyForProgram(value: string): Promise<boolean> {
  const isCopied = await writeText(value).then(
    () => true,
    () => false,
  );
  say(isCopied ? tr(`คัดลอก ${value} แล้ว`, `Copied ${value}`) : tr("คัดลอกไม่ได้", "Could not copy"));
  return isCopied;
}

/** Throws when it can't be saved, for the form to say why. */
export async function saveDestination(id: string | null, input: DestinationInput): Promise<Destination> {
  const saved = await ipc.saveDestination(id, input);
  set(({ destinations, destinationTests }) => ({
    destinations: destinations.some((one) => one.id === saved.id) ? destinations.map((one) => (one.id === saved.id ? saved : one)) : [...destinations, saved],
    destinationTests: { ...destinationTests, [saved.id]: undefined },
  }));
  return saved;
}

export async function deleteDestination(destination: Destination): Promise<void> {
  const { id, ...input } = destination;
  await attempt(async () => {
    await ipc.deleteDestination(id);
    set(({ destinations, destinationStatuses }) => ({
      destinations: destinations.filter((one) => one.id !== id),
      destinationStatuses: Object.fromEntries(Object.entries(destinationStatuses).filter(([key]) => key !== id)),
    }));
    say(tr(`ลบ ${input.name} แล้ว`, `Deleted ${input.name}`), () => void attempt(() => saveDestination(id, input)));
  });
}

export function retryPort(destination: Destination): void {
  void attempt(async () => {
    await ipc.retryDestination(destination.id);
    const port = destination.localPort;
    say(
      get().destinationStatuses[destination.id]?.isTaken
        ? tr(`โปรแกรมอื่นยังใช้พอร์ต ${port} อยู่`, `Another program still holds port ${port}`)
        : tr(`พอร์ต ${port} ว่างแล้ว ${destination.name} พร้อมใช้`, `Port ${port} is free again. ${destination.name} is ready.`),
    );
  });
}

/** Keeps the newest answer: a slow one from before may come after it. */
const tests = new Map<string, number>();

export async function testDestination(id: string): Promise<void> {
  const turn = (tests.get(id) ?? 0) + 1;
  tests.set(id, turn);
  const put = (result: State["destinationTests"][string]) => {
    if (tests.get(id) === turn) set(({ destinationTests }) => ({ destinationTests: { ...destinationTests, [id]: result } }));
  };
  put("running");
  try {
    put(await ipc.testDestination(id));
  } catch (reason) {
    put(undefined);
    say(errorText(asAppError(reason)));
  }
}

/** The user's pick, or the only one there is. */
export function chosenBrowser({ settings, browsers }: State): BrowserKind | null {
  const { vpnBrowser } = settings;
  if (vpnBrowser && browsers.includes(vpnBrowser)) return vpnBrowser;
  return browsers.length === 1 ? browsers[0]! : null;
}

export function pickBrowser(browser: BrowserKind, page: WebPage | null): void {
  changeSettings((settings) => ({ ...settings, vpnBrowser: browser }));
  if (page) void openPage(page);
}

/** Through a VPN in a window of its own, or where the user's other pages open. */
export async function openPage(page: WebPage): Promise<void> {
  const { id, name, vpnId } = page;
  const open = page.kind === "site" ? ipc.openDestination : ipc.openRancherPage;
  if (vpnId === null) {
    await attempt(async () => {
      await open(id, null);
      say(tr("เปิดในเบราว์เซอร์ปกติของเครื่องแล้ว", "Opened in your usual browser"));
    });
    return;
  }
  // One may have been installed or removed since.
  const browsers = await ipc.listBrowsers().catch(() => get().browsers);
  set({ browsers });
  const browser = chosenBrowser(get());
  if (!browser) return set({ dialog: { kind: "browsers", page } });
  const isUp = isVpnUp(vpnLook(get(), vpnId));
  if (!isUp) say(tr(`กำลังเปิด VPN ${vpnName(vpnId)}`, `Turning on VPN ${vpnName(vpnId)}`));
  try {
    await open(id, browser);
  } catch (reason) {
    const error = asAppError(reason);
    if (error.code !== "CANCELLED") say(errorText(error));
    return;
  }
  say(
    tr(
      `เปิด ${name} ใน ${BROWSERS[browser]} หน้าต่างแยกแล้ว ถ้าเป็นครั้งแรกให้เข้าระบบที่นั่น ครั้งต่อไปจะจำไว้ให้`,
      `${name} is open in a separate ${BROWSERS[browser]} window. Sign in there the first time. It remembers you after that.`,
    ),
  );
}

export function openSite({ id, name, vpnId }: Destination): void {
  void openPage({ kind: "site", id, name, vpnId });
}

/** The words of an error that came from saving, where Rust's own are about one field. */
export function destinationError(reason: unknown): string {
  const error = asAppError(reason);
  if (error.code === "CONFLICT") return tr("มีชื่อนี้แล้ว ใช้ชื่ออื่น", "That name is taken. Use another one.");
  if (error.code === "TUNNEL_PORT_IN_USE") return tr("พอร์ตนี้ใช้กับปลายทางหรือ tunnel อื่นอยู่แล้ว", "Another destination or tunnel already uses this port.");
  return error.code === "VALIDATION_FAILED" ? error.message : errorText(error);
}
