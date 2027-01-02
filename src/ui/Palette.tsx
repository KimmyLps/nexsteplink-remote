import { getCurrentWindow } from "@tauri-apps/api/window";
import { Code, Search, Server, SquareTerminal } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import type { Environment } from "../ipc/bindings/Environment";
import { ENVIRONMENTS } from "../lib/format";
import { keyText } from "../lib/images";
import { trackLabel } from "../lib/release";
import { fillVariables, isMissingValues } from "../lib/snippets";
import { isVpnUp } from "../lib/vpns";
import { parseSshCommand } from "../lib/ssh-command";
import { isTunnelOn, openPair, toggleTunnel, tunnelLook } from "../state/automation";
import { insertCommand } from "../state/commands";
import { showPlaces } from "../state/logs";
import { openMonitor } from "../state/monitor";
import { showWorkload } from "../state/rancher";
import { canCompare, openConfig } from "../state/config";
import { openRelease } from "../state/release";
import { openBeside, openServer, showTab } from "../state/sessions";
import { toggleVpn, vpnLook } from "../state/vpns";
import { focusedPane, get, searchText, serverOf, set, useStore, useText, type State } from "../state/store";
import { closeOverlays, CloseButton, Modal, Tape } from "./parts";
import { switchTheme } from "./Shell";
import { newTunnel } from "./TunnelsPage";
import { newVpn } from "./VpnPage";

interface Item {
  key: string;
  icon: typeof Server;
  name: string;
  detail: string;
  environment?: Environment;
  verb: string;
  run: () => void;
  /** What Shift+Enter does, for servers. */
  beside?: () => void;
}

export function Palette({ light }: { light: boolean }) {
  const open = useStore((state) => state.palette);
  return open ? <OpenPalette light={light} /> : null;
}

/** Matches text that contains the query, or a name with its letters in order. */
function matches(text: string, query: string): boolean {
  const lower = text.toLowerCase();
  if (lower.includes(query)) return true;
  if (query.length < 2) return false;
  let found = 0;
  for (const letter of lower.split(" ")[0]!) if (letter === query[found]) found++;
  return found >= query.length;
}

function useItems(query: string, light: boolean): Item[] {
  const t = useText();
  const state = useStore();
  const { servers, snippets, snippetValues, tabs } = state;
  const target = /\S@\S|^ssh\s+\S/.test(query) ? parseSshCommand(query) : null;
  const immediate: Item[] = [];
  if (target && !servers.some((server) => server.hostname === target.host && server.username === target.user)) {
    immediate.push({
      key: "new",
      icon: Server,
      name: query,
      detail: t("เพิ่มและเชื่อมต่อ", "Add and connect"),
      verb: t("เพิ่ม", "Add"),
      run: () => set({ palette: false, dialog: { kind: "server", server: null, command: query } }),
    });
  }
  const serverItems = servers
    .filter((server) => matches(`${searchText(state, server)} ${ENVIRONMENTS[server.environment].name}`, query))
    .map((server): Item => ({
      key: server.id,
      icon: Server,
      name: server.name,
      detail: `${server.username}@${server.hostname}`,
      environment: server.environment,
      verb: t("เชื่อมต่อ", "Connect"),
      run: () => openServer(server.id),
      beside: () => openBeside(server.id),
    }));
  const broadcast = () => {
    const tab = tabs.find(hasTerminal(get())) ?? tabs[0];
    if (tab) showTab(tab.id);
    set({ broadcasting: true, palette: false });
  };
  const focused = focusedPane(state)?.serverId;
  const machine = focused ? serverOf(state, focused) : undefined;
  const actions: [string, string, string, () => void, (() => void)?][] = [
    [
      "local",
      t("เปิดเทอร์มินัลบนเครื่องนี้", "Open terminal on this computer"),
      "local shell terminal เทอร์มินัล",
      () => openServer(null),
      () => openBeside(null),
    ],
    [
      "add",
      t("เพิ่มเซิร์ฟเวอร์", "Add server"),
      "add new server",
      () => set({ palette: false, dialog: { kind: "server", server: null } }),
    ],
    [
      "import",
      t("นำเข้าเซิร์ฟเวอร์จาก ssh config หรือ MobaXterm", "Import servers from ssh config or MobaXterm"),
      "import mobaxterm นำเข้า",
      () => set({ palette: false, screen: "import" }),
    ],
    [
      "logs",
      t("เพิ่มแหล่ง log", "Add log sources"),
      "log journal tail container pod",
      () => set({ palette: false, screen: "logs", dialog: { kind: "logSources" } }),
    ],
    ...state.logSets.map(({ id, name, places }): (typeof actions)[number] => [
      `logs ${id}`,
      t(`ดู log ชุด ${name}`, `Read the logs of ${name}`),
      "log",
      () => showPlaces(places, id),
    ]),
    ["vpn", t("เพิ่ม VPN", "Add VPN"), "vpn wireguard openvpn fortigate forticlient ipsec ssl", newVpn],
    ...state.vpns.map((vpn): (typeof actions)[number] => [
      `vpn ${vpn.id}`,
      isVpnUp(vpnLook(state, vpn.id)) ? t(`ปิด VPN ${vpn.name}`, `Turn off VPN ${vpn.name}`) : t(`เปิด VPN ${vpn.name}`, `Turn on VPN ${vpn.name}`),
      "vpn เปิด ปิด connect",
      () => {
        set({ palette: false, screen: "vpn" });
        toggleVpn(vpn);
      },
    ]),
    ["tunnel", t("สร้าง tunnel", "New tunnel"), "port forward tunnel socks", () => newTunnel()],
    ...state.tunnels.map(({ id, name }): (typeof actions)[number] => {
      const on = isTunnelOn(tunnelLook(state, id).look);
      return [
        `tunnel ${id}`,
        on ? t(`ปิด tunnel ${name}`, `Turn off tunnel ${name}`) : t(`เปิด tunnel ${name}`, `Turn on tunnel ${name}`),
        "tunnel port forward",
        () => {
          set({ palette: false, screen: "tunnels" });
          toggleTunnel(id);
        },
      ];
    }),
    ...state.syncPairs.map(({ id, name }): (typeof actions)[number] => [
      `sync ${id}`,
      t(`ซิงก์ ${name}`, `Sync ${name}`),
      "sync folder upload download",
      () => openPair(id),
    ]),
    ...state.releaseApps.flatMap((app) =>
      app.tracks.map((track): (typeof actions)[number] => {
        const label = trackLabel(app, track);
        return [
          `release ${track.id}`,
          t(`ออกเวอร์ชัน ${label}`, `Release ${label}`),
          "release deploy build push tag ออกเวอร์ชัน",
          () => openRelease(track.id),
        ];
      }),
    ),
    ...state.releaseApps.filter(canCompare).map((app): (typeof actions)[number] => [
      `config ${app.id}`,
      t(`เทียบ config ของ ${app.name}`, `Compare config of ${app.name}`),
      "config env configmap secret compare เทียบ",
      () => openConfig(app, app.tracks.at(-1)!.id),
    ]),
    ...Object.values(state.clusterContents)
      .flatMap(({ workloads }) => workloads)
      .filter(({ canChange }) => canChange)
      .map(({ key }): (typeof actions)[number] => [
        `workload ${keyText(key)}`,
        t(`เปลี่ยนเวอร์ชัน ${key.name} ใน ${key.namespace}`, `Change the version of ${key.name} in ${key.namespace}`),
        "rancher deploy tag",
        () => {
          showWorkload(key);
          set({ dialog: { kind: "workload", change: { workload: key, action: "version", container: null, to: "" } } });
        },
      ]),
    [
      "group",
      t("สร้างกลุ่มเซิร์ฟเวอร์", "New server group"),
      "group folder",
      () => set({ palette: false, screen: "servers", dialog: { kind: "group", group: null, parentId: null } }),
    ],
    [
      "tags",
      t("จัดการแท็ก", "Manage tags"),
      "tag label",
      () => set({ palette: false, screen: "servers", dialog: { kind: "manageTags" } }),
    ],
    [
      "theme",
      t("สลับธีมสว่างและมืด", "Switch light and dark"),
      "theme light dark",
      () => {
        switchTheme(light);
        closeOverlays();
      },
    ],
    ["broadcast", t("ส่งคำสั่งไปหลายเครื่อง", "Broadcast a command"), "broadcast", broadcast],
    [
      "quit",
      t("ปิด Nex Remote", "Close Nex Remote"),
      "quit exit close",
      () => {
        closeOverlays();
        void getCurrentWindow().close();
      },
    ],
  ];
  if (machine) {
    const { id, name } = machine;
    actions.unshift(
      [
        "monitor",
        t(`ดูสถานะ ${name}`, `Monitor ${name}`),
        "monitor cpu memory disk network ram สถานะ",
        () => openMonitor(id, "overview"),
      ],
      ["docker", t(`Docker บน ${name}`, `Docker on ${name}`), "docker container image volume", () => openMonitor(id, "docker")],
    );
  }
  const actionItems = actions
    .filter(([key, name, words]) => (tabs.length || key !== "broadcast") && (servers.length || key !== "tunnel") && matches(`${name} ${words}`, query))
    .map(([key, name, , run, beside]): Item => ({
      key,
      icon: SquareTerminal,
      name,
      detail: "",
      verb: t("เลือก", "Choose"),
      run,
      beside,
    }));
  const snippetItems = snippets
    .filter((snippet) => matches(`${snippet.name} ${snippet.commandText}`, query))
    .map((snippet): Item => {
      const command = fillVariables(snippet.commandText, snippetValues);
      return {
        key: snippet.id,
        icon: Code,
        name: snippet.name,
        detail: command,
        verb: t("ใส่ในเทอร์มินัล", "Insert"),
        run: () => {
          closeOverlays();
          if (isMissingValues(snippet.commandText, snippetValues)) {
            set({ selectedSnippet: snippet.id, screen: "snippets" });
          } else insertCommand(command);
        },
      };
    });
  if (!query) return [...serverItems, ...actionItems, ...snippetItems].slice(0, 60);
  const starts = (item: Item) => item.name.toLowerCase().startsWith(query);
  const found = [...serverItems, ...actionItems, ...snippetItems];
  return [...immediate, ...found.filter(starts), ...found.filter((item) => !starts(item))].slice(0, 30);
}

const hasTerminal =
  (state: State) =>
  ({ panes }: { panes: string[] }) =>
    panes.some((id) => state.panes[id]?.kind === "terminal");

function OpenPalette({ light }: { light: boolean }) {
  const t = useText();
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const items = useItems(query.trim().toLowerCase(), light);
  const current = Math.min(index, Math.max(items.length - 1, 0));
  const list = useRef<HTMLDivElement>(null);
  useEffect(() => {
    list.current?.querySelector("[aria-selected=true]")?.scrollIntoView({ block: "nearest" });
  }, [current, query]);
  const choose = (item: Item | undefined, beside: boolean) => (beside && item?.beside ? item.beside() : item?.run());
  const title = t("ไปที่ หรือสั่งงาน", "Go to or run");
  return (
    <Modal label={title} isLight>
      <div className="row" style={{ padding: "6px 10px 6px 18px", borderBottom: "1px solid var(--line)" }}>
        <Search size={18} />
        <input
          className="pin"
          data-autofocus
          style={{ fontSize: 16, height: 44 }}
          role="combobox"
          aria-expanded="true"
          aria-controls="palette-list"
          aria-activedescendant={items.length ? `palette-${current}` : undefined}
          aria-label={t("ค้นหา", "Search")}
          placeholder={t("ชื่อเซิร์ฟเวอร์ คำสั่ง หรือ user@host", "Server, command or user@host")}
          spellCheck={false}
          autoComplete="off"
          value={query}
          onChange={(event) => {
            setQuery(event.target.value);
            setIndex(0);
          }}
          onKeyDown={(event) => {
            // Enter also ends a word typed through an input method.
            if (event.nativeEvent.isComposing) return;
            if (event.key === "ArrowDown" || event.key === "ArrowUp") {
              event.preventDefault();
              const step = event.key === "ArrowDown" ? 1 : items.length - 1;
              setIndex((current + step) % Math.max(items.length, 1));
            } else if (event.key === "Enter") {
              event.preventDefault();
              choose(items[current], event.shiftKey);
            }
          }}
        />
        <CloseButton />
      </div>
      <div ref={list} className="list" id="palette-list" role="listbox" style={{ maxHeight: 400, padding: 8 }}>
        {items.map((item, position) => (
          <button
            key={item.key}
            id={`palette-${position}`}
            className={`it ${position === current ? "on" : ""}`}
            role="option"
            aria-selected={position === current}
            tabIndex={-1}
            style={{ minHeight: 40, padding: "4px 12px" }}
            onClick={(event) => choose(item, event.shiftKey)}
          >
            <item.icon size={16} />
            <span className="cut">{item.name}</span>
            {item.environment && <Tape environment={item.environment} />}
            <span className="grow" />
            <span className="mut cut" style={{ fontSize: 12.5, maxWidth: "46%" }}>{item.detail}</span>
          </button>
        ))}
        {!items.length && (
          <p className="mut" style={{ padding: 12 }}>
            {t(
              "ไม่พบสิ่งที่ค้นหา ลองพิมพ์ user@host เพื่อเพิ่มเซิร์ฟเวอร์ใหม่",
              "Nothing found. Type user@host to add a new server.",
            )}
          </p>
        )}
      </div>
      <div
        className="row mut"
        style={{ padding: "9px 18px", borderTop: "1px solid var(--line)", fontSize: 12.5, gap: 16 }}
      >
        <span>
          <span className="kbd">↑↓</span> {t("เลือก", "Move")}
        </span>
        {items[current] && (
          <span>
            <span className="kbd">Enter</span> {items[current].verb}
          </span>
        )}
        {items[current]?.beside && (
          <span>
            <span className="kbd">Shift Enter</span> {t("เปิดข้างกัน", "Open beside")}
          </span>
        )}
        <span>
          <span className="kbd">Esc</span> {t("ปิด", "Close")}
        </span>
      </div>
    </Modal>
  );
}
