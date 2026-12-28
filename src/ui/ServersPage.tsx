import { FolderOpen, Pencil, Pin, Plus, SquareTerminal, Trash2 } from "lucide-react";
import { useMemo, useState } from "react";
import type { AuthMethod } from "../ipc/bindings/AuthMethod";
import type { Environment } from "../ipc/bindings/Environment";
import type { ServerView } from "../ipc/bindings/ServerView";
import { ipc } from "../ipc/client";
import { summarise, type ServerActivity } from "../lib/activity";
import { ENVIRONMENTS, formatDate } from "../lib/format";
import { attempt } from "../state/errors";
import { connect, openServer, showTab } from "../state/sessions";
import { ask, get, set, tr, useStore, useText } from "../state/store";
import { IconButton, Led, serverStatus, Tape } from "./parts";
import { toInput } from "./ServerDialog";

export function authName(method: AuthMethod): string {
  switch (method) {
    case "password":
      return tr("รหัสผ่าน", "Password");
    case "private_key":
      return tr("คีย์ SSH", "SSH key");
    case "agent":
      return "SSH agent";
    case "keyboard_interactive":
      return tr("ถามตอบ (OTP)", "Prompts (OTP)");
  }
}

function activityText(activity: ServerActivity | undefined): string {
  if (!activity) return tr("ยังไม่มีประวัติการเชื่อมต่อ", "No connections yet");
  const { connected, failed } = activity;
  return tr(`สำเร็จ ${connected} ครั้ง ไม่สำเร็จ ${failed} ครั้ง`, `${connected} connected, ${failed} failed`);
}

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

export function ServersPage() {
  const t = useText();
  const state = useStore();
  const { servers, environment, tabs, panes } = state;
  const [query, setQuery] = useState("");
  const activity = useMemo(() => summarise(state.activity), [state.activity]);
  const needle = query.trim().toLowerCase();
  const rows = servers.filter(
    (server) =>
      (environment === "all" || server.environment === environment) &&
      `${server.name} ${server.hostname} ${server.username}`.toLowerCase().includes(needle),
  );
  const selected = servers.find((server) => server.id === state.selectedServer);
  const resting = tabs.filter((tab) => tab.panes.some((id) => panes[id]?.status === "idle"));
  const restingPanes = resting.flatMap((tab) => tab.panes.filter((id) => panes[id]?.status === "idle"));
  const resume = () => {
    restingPanes.forEach((id) => void connect(id));
    showTab(resting[0]!.id);
  };
  const addServer = () => set({ dialog: { kind: "server", server: null } });
  const filters: (Environment | "all")[] = ["all", "production", "staging", "development"];

  if (!servers.length) {
    return (
      <section className="page">
        <h1>{t("เซิร์ฟเวอร์", "Servers")}</h1>
        <div className="empty">
          <h2>{t("เพิ่มเซิร์ฟเวอร์เครื่องแรกของคุณ", "Add your first server")}</h2>
          <p className="mut">
            {t(
              "วางคำสั่ง ssh ที่ใช้อยู่ทุกวันได้เลย Nex Remote จะเติมข้อมูลให้ หรือเปิดเทอร์มินัลของเครื่องนี้เพื่อลองใช้ก่อน",
              "Paste the ssh command you already use and Nex Remote fills in the details, or open a terminal on this computer to try it out.",
            )}
          </p>
          <div className="row">
            <button className="btn pri" onClick={addServer}>
              <Plus size={15} />
              {t("เพิ่มเซิร์ฟเวอร์", "Add server")}
            </button>
            <button className="btn" onClick={() => openServer(null)}>
              <SquareTerminal size={15} />
              {t("เทอร์มินัลเครื่องนี้", "This computer")}
            </button>
          </div>
        </div>
      </section>
    );
  }

  return (
    <>
      <section className="page">
        <div className="row" style={{ flexWrap: "wrap", gap: 12 }}>
          <h1 className="grow">{t("เซิร์ฟเวอร์", "Servers")}</h1>
          <button className="btn" onClick={addServer}>
            <Plus size={15} />
            {t("เพิ่มเซิร์ฟเวอร์", "Add server")}
          </button>
        </div>
        {restingPanes.length > 0 && (
          <div className="box row" style={{ gap: 14, flexWrap: "wrap", background: "var(--accSoft)", borderColor: "transparent" }}>
            <div className="grow" style={{ minWidth: 240 }}>
              <h2>{t("ทำต่อจากครั้งก่อน", "Pick up where you left off")}</h2>
              <p className="mut">
                {resting.map((tab) => tab.title).join(", ")}{" "}
                {t(
                  `รวม ${restingPanes.length} การเชื่อมต่อ เปิดแท็บเดิมไว้ให้แล้ว`,
                  `(connections: ${restingPanes.length}). Your tabs are already in place.`,
                )}
              </p>
            </div>
            <button className="btn pri" onClick={resume}>
              {t("เชื่อมต่อทั้งหมด", "Connect all")}
            </button>
          </div>
        )}
        <div className="row" style={{ flexWrap: "wrap" }}>
          <input
            className="inp grow"
            style={{ minWidth: 200, maxWidth: 320 }}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t("กรองด้วยชื่อ โฮสต์ หรือผู้ใช้", "Filter by name, host or user")}
            aria-label={t("กรองเซิร์ฟเวอร์", "Filter servers")}
          />
          {filters.map((filter) => (
            <button
              key={filter}
              className={`chip ${environment === filter ? "on" : ""}`}
              aria-pressed={environment === filter}
              onClick={() => set({ environment: filter })}
            >
              {filter === "all" ? t("ทั้งหมด", "All") : ENVIRONMENTS[filter].name}
              <span className="mut">
                {servers.filter((server) => filter === "all" || server.environment === filter).length}
              </span>
            </button>
          ))}
        </div>
        <div className="scrollx">
          <table className="tb">
            <thead>
              <tr>
                <th scope="col" style={{ width: "22%" }}>{t("ชื่อ", "Name")}</th>
                <th scope="col" style={{ width: "16%" }}>{t("สภาพแวดล้อม", "Environment")}</th>
                <th scope="col" style={{ width: "24%" }}>{t("โฮสต์", "Host")}</th>
                <th scope="col" style={{ width: "18%" }}>{t("การเชื่อมต่อ 30 วัน", "Last 30 days")}</th>
                <th scope="col" style={{ width: "20%" }} aria-label={t("คำสั่ง", "Actions")} />
              </tr>
            </thead>
            <tbody>
              {rows.map((server) => {
                const status = serverStatus(state, server.id);
                return (
                  <tr key={server.id} className={server.id === selected?.id ? "on" : ""}>
                    <th scope="row">
                      <button
                        className="cellb"
                        onClick={() => set({ selectedServer: server.id })}
                        onDoubleClick={() => openServer(server.id)}
                      >
                        <Led status={status} />
                        <span className="cut">{server.name}</span>
                      </button>
                    </th>
                    <td>
                      <Tape environment={server.environment} />
                    </td>
                    <td className="mono" style={{ fontSize: 12.5 }} title={server.hostname}>{server.hostname}</td>
                    <td>
                      <ActivityBars activity={activity.get(server.id)} />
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
              })}
            </tbody>
          </table>
        </div>
        {!rows.length && (
          <div className="col" style={{ alignItems: "flex-start", gap: 10, padding: "12px 10px" }}>
            <p>{t("ไม่มีเซิร์ฟเวอร์ที่ตรงกับตัวกรองนี้", "No server matches this filter")}</p>
            <button
              className="btn"
              onClick={() => {
                setQuery("");
                set({ environment: "all" });
              }}
            >
              {t("ล้างตัวกรอง", "Clear filter")}
            </button>
          </div>
        )}
      </section>
      {selected && <Inspector server={selected} activity={activity.get(selected.id)} />}
    </>
  );
}

function deleteServer(server: ServerView): void {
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
        const servers = get().servers.filter((other) => other.id !== server.id);
        set({ servers, selectedServer: servers[0]?.id ?? null });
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

function Inspector({ server, activity }: { server: ServerView; activity: ServerActivity | undefined }) {
  const t = useText();
  const language = useStore((state) => state.settings.appearance.language);
  const hostKeys = useStore((state) => state.hostKeys);
  const keys = hostKeys.filter((key) => key.hostname === server.hostname && key.port === server.port);
  const trusted = keys.filter((key) => key.status === "trusted");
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
