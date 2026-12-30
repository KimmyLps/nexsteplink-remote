import { useEffect, useLayoutEffect, useState, type CSSProperties } from "react";
import { codeFont } from "../lib/fonts";
import { focusPane, showTab } from "../state/sessions";
import { get, set, useStore, useText } from "../state/store";
import { configureTerminals, terminals } from "../terminal/terminals";
import { CredentialsPage } from "./CredentialsPage";
import { Dialogs } from "./Dialogs";
import { ImportPage } from "./ImportPage";
import { LookPage } from "./LookPage";
import { LogsPage } from "./LogsPage";
import { MonitorPage } from "./MonitorPage";
import { MovePage } from "./MovePage";
import { NotifyPage } from "./NotifyPage";
import { Palette } from "./Palette";
import { RancherPage } from "./RancherPage";
import { ReleasePage } from "./ReleasePage";
import { ServersPage } from "./ServersPage";
import { SettingsPage } from "./SettingsPage";
import { Sidebar, StatusBar, TopBar } from "./Shell";
import { SnippetsPage } from "./SnippetsPage";
import { SyncPage } from "./SyncPage";
import { TunnelsPage } from "./TunnelsPage";
import { WINDOW_CLASS, WindowButtons } from "./WindowButtons";
import { Workspace } from "./Workspace";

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

export function App() {
  const t = useText();
  const loaded = useStore((state) => state.loaded);
  const screen = useStore((state) => state.screen);
  const toast = useStore((state) => state.toast);
  const { appearance, terminal } = useStore((state) => state.settings);
  const servers = useStore((state) => state.servers);
  const systemIsLight = useSystemIsLight();
  const light = appearance.theme === "light" || (appearance.theme === "system" && systemIsLight);

  useEffect(() => {
    configureTerminals({ onFocus: focusPane, onAppKey });
    const listener = (event: KeyboardEvent) => void onAppKey(event);
    window.addEventListener("keydown", listener);
    return () => window.removeEventListener("keydown", listener);
  }, []);
  // After the class changes, because terminals read their colours from the page. They also show the server's
  // environment and a few words.
  useLayoutEffect(() => {
    terminals.refresh();
  }, [light, terminal, appearance.language, servers]);
  useEffect(() => {
    document.documentElement.lang = appearance.language;
  }, [appearance.language]);

  return (
    <div
      className={`nx ${WINDOW_CLASS} ${light ? "light" : ""} ${appearance.density === "compact" ? "compact" : ""} ${appearance.font === "developer" ? "devfont" : ""}`}
      style={{ "--m": codeFont(terminal.fontFamily) } as CSSProperties}
    >
      <TopBar />
      <div className="body">
        <Sidebar />
        <main className="main">
          {loaded && screen === "servers" && <ServersPage />}
          {loaded && screen === "tabs" && <Workspace />}
          {loaded && screen === "snippets" && <SnippetsPage />}
          {loaded && screen === "import" && <ImportPage />}
          {loaded && screen === "tunnels" && <TunnelsPage />}
          {loaded && screen === "sync" && <SyncPage />}
          {loaded && screen === "release" && <ReleasePage />}
          {loaded && screen === "rancher" && <RancherPage />}
          {loaded && screen === "credentials" && <CredentialsPage />}
          {loaded && screen === "settings" && <SettingsPage />}
          {loaded && screen === "look" && <LookPage />}
          {loaded && screen === "notify" && <NotifyPage />}
          {loaded && screen === "logs" && <LogsPage />}
          {loaded && screen === "move" && <MovePage />}
          {loaded && screen === "monitor" && <MonitorPage />}
        </main>
      </div>
      <StatusBar light={light} />
      <Palette light={light} />
      <Dialogs />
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
