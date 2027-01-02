import { lazy, Suspense, useEffect, useLayoutEffect, useState, type ComponentType, type CSSProperties } from "react";
import { codeFont } from "../lib/fonts";
import { focusPane, showTab } from "../state/sessions";
import { get, set, useStore, useText, type Screen } from "../state/store";
import { hooks, openTerminals } from "../terminal/open";
import { Palette } from "./Palette";
import { Sidebar, StatusBar, TopBar } from "./Shell";
import { WINDOW_CLASS, WindowButtons } from "./WindowButtons";

/** Each page is loaded when it is first opened, so the ones nobody opens take no memory. */
const PAGES: Record<Screen, ComponentType> = {
  servers: lazy(() => import("./ServersPage").then(({ ServersPage }) => ({ default: ServersPage }))),
  tabs: lazy(() => import("./Workspace").then(({ Workspace }) => ({ default: Workspace }))),
  snippets: lazy(() => import("./SnippetsPage").then(({ SnippetsPage }) => ({ default: SnippetsPage }))),
  import: lazy(() => import("./ImportPage").then(({ ImportPage }) => ({ default: ImportPage }))),
  vpn: lazy(() => import("./VpnPage").then(({ VpnPage }) => ({ default: VpnPage }))),
  tunnels: lazy(() => import("./TunnelsPage").then(({ TunnelsPage }) => ({ default: TunnelsPage }))),
  sync: lazy(() => import("./SyncPage").then(({ SyncPage }) => ({ default: SyncPage }))),
  release: lazy(() => import("./ReleasePage").then(({ ReleasePage }) => ({ default: ReleasePage }))),
  config: lazy(() => import("./ConfigPage").then(({ ConfigPage }) => ({ default: ConfigPage }))),
  rancher: lazy(() => import("./RancherPage").then(({ RancherPage }) => ({ default: RancherPage }))),
  credentials: lazy(() => import("./CredentialsPage").then(({ CredentialsPage }) => ({ default: CredentialsPage }))),
  settings: lazy(() => import("./SettingsPage").then(({ SettingsPage }) => ({ default: SettingsPage }))),
  look: lazy(() => import("./LookPage").then(({ LookPage }) => ({ default: LookPage }))),
  notify: lazy(() => import("./NotifyPage").then(({ NotifyPage }) => ({ default: NotifyPage }))),
  logs: lazy(() => import("./LogsPage").then(({ LogsPage }) => ({ default: LogsPage }))),
  move: lazy(() => import("./MovePage").then(({ MovePage }) => ({ default: MovePage }))),
  monitor: lazy(() => import("./MonitorPage").then(({ MonitorPage }) => ({ default: MonitorPage }))),
};
const Dialogs = lazy(() => import("./Dialogs").then(({ Dialogs }) => ({ default: Dialogs })));

/** Handles the shortcuts that work everywhere, terminals included. */
function onAppKey(event: KeyboardEvent): boolean {
  const palette = event.code === "KeyK" && (event.metaKey || (event.ctrlKey && event.shiftKey));
  const digit = event.altKey && !event.ctrlKey && !event.metaKey && /^Digit([1-9])$/.exec(event.code);
  if (!palette && !digit) return false;
  if (event.type !== "keydown" || event.defaultPrevented) return true;
  event.preventDefault();
  if (palette) {
    set((state) => ({ palette: !state.palette, dialog: null }));
  } else if (digit) {
    const tab = get().tabs[Number(digit[1]) - 1];
    if (tab) showTab(tab.id);
  }
  return true;
}

function useSystemIsLight(): boolean {
  const [light, setLight] = useState(() => matchMedia("(prefers-color-scheme: light)").matches);
  useEffect(() => {
    const query = matchMedia("(prefers-color-scheme: light)");
    const update = () => setLight(query.matches);
    query.addEventListener("change", update);
    return () => query.removeEventListener("change", update);
  }, []);
  return light;
}

/** Shortened text tells its whole self on hover, in every list. */
function tellWhole({ target }: { target: EventTarget }): void {
  const text = target instanceof Element ? target.closest<HTMLElement>(".cut") : null;
  if (!text || (text.title && text.title !== text.dataset.whole)) return;
  const whole = text.scrollWidth > text.clientWidth ? text.innerText : "";
  text.title = text.dataset.whole = whole;
}

export function App() {
  const t = useText();
  const loaded = useStore((state) => state.loaded);
  const Page = PAGES[useStore((state) => state.screen)];
  const hasDialog = useStore((state) => state.dialog !== null);
  const toast = useStore((state) => state.toast);
  const { appearance, terminal } = useStore((state) => state.settings);
  const servers = useStore((state) => state.servers);
  const systemIsLight = useSystemIsLight();
  const light = appearance.theme === "light" || (appearance.theme === "system" && systemIsLight);

  useEffect(() => {
    Object.assign(hooks, { onFocus: focusPane, onAppKey });
    const listener = (event: KeyboardEvent) => void onAppKey(event);
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, []);
  // After the class changes, because terminals read their colours from the page. They also show the server's
  // environment and a few words.
  useLayoutEffect(() => {
    openTerminals()?.refresh();
  }, [light, terminal, appearance.language, servers]);
  useEffect(() => {
    document.documentElement.lang = appearance.language;
  }, [appearance.language]);

  return (
    <div
      className={`nx ${WINDOW_CLASS} ${light ? "light" : ""} ${appearance.density === "compact" ? "compact" : ""} ${appearance.font === "developer" ? "devfont" : ""}`}
      style={{ "--m": codeFont(terminal.fontFamily) } as CSSProperties}
      onMouseOver={tellWhole}
    >
      <TopBar />
      <div className="body">
        <Sidebar />
        <main className="main">
          <Suspense>{loaded && <Page />}</Suspense>
        </main>
      </div>
      <StatusBar light={light} />
      <Palette light={light} />
      <Suspense>{hasDialog && <Dialogs />}</Suspense>
      <WindowButtons />
      {toast && (
        <div className="toast row" role="status">
          <span>{toast.text}</span>
          {toast.undo && (
            <button
              className="undo"
              onClick={() => {
                set({ toast: null });
                toast.undo?.();
              }}
            >
              {t("เลิกทำ", "Undo")}
            </button>
          )}
        </div>
      )}
    </div>
  );
}
