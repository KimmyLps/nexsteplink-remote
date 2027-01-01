import { Download, Folder, Plus, SquareTerminal, Tag, X } from "lucide-react";
import { useMemo, useState } from "react";
import type { Environment } from "../ipc/bindings/Environment";
import { summarise } from "../lib/activity";
import { ENVIRONMENTS } from "../lib/format";
import { moveServers, toggleTagFilter } from "../state/organise";
import { connect, openServer, openTogether, showTab } from "../state/sessions";
import { searchText, set, useStore, useText } from "../state/store";
import { Inspector } from "./Inspector";
import { LeftList } from "./KeptWork";
import { GroupOptions, IconButton, TagDot } from "./parts";
import { ServerTable } from "./ServerTable";

export function ServersPage() {
  const t = useText();
  const state = useStore();
  const { servers, groups, tags, environment, tagFilter, tabs, panes } = state;
  const [query, setQuery] = useState("");
  const activity = useMemo(() => summarise(state.activity), [state.activity]);
  const needle = query.trim().toLowerCase();
  const wanted = [...tagFilter];
  const rows = servers.filter(
    (server) =>
      (environment === "all" || server.environment === environment) &&
      wanted.every((id) => server.tagIds.includes(id)) &&
      (!needle || searchText(state, server).toLowerCase().includes(needle)),
  );
  const filtering = needle !== "" || environment !== "all" || wanted.length > 0;
  const grouped = state.grouped && groups.length > 0;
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
          <div className="row" style={{ flexWrap: "wrap" }}>
            <button className="btn pri" onClick={addServer}>
              <Plus size={15} />
              {t("เพิ่มเซิร์ฟเวอร์", "Add server")}
            </button>
            <button className="btn" onClick={() => set({ screen: "import" })}>
              <Download size={15} />
              {t("นำเข้าจาก ssh config หรือ MobaXterm", "Import from ssh config or MobaXterm")}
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
          <button className="btn" onClick={() => set({ dialog: { kind: "group", group: null, parentId: null } })}>
            <Folder size={15} />
            {t("สร้างกลุ่ม", "New group")}
          </button>
          <button className="btn" onClick={() => set({ screen: "import" })}>
            <Download size={15} />
            {t("นำเข้า", "Import")}
          </button>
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
        <LeftList />
        <div className="row" style={{ flexWrap: "wrap" }}>
          <input
            className="inp grow"
            style={{ minWidth: 200, maxWidth: 320 }}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder={t("กรองด้วยชื่อ กลุ่ม หรือแท็ก", "Name, group or tag")}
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
          <span className="grow" />
          {groups.length > 0 && (
            <button
              className={`chip ${grouped ? "on" : ""}`}
              aria-pressed={grouped}
              onClick={() => set({ grouped: !grouped })}
            >
              {t("จัดตามกลุ่ม", "Show groups")}
            </button>
          )}
        </div>
        <div
          className="row"
          style={{ flexWrap: "wrap", gap: 6, marginTop: -8 }}
          role="group"
          aria-label={t("กรองด้วยแท็ก", "Filter by tag")}
        >
          {tags.map((tag) => (
            <button
              key={tag.id}
              className={`chip tagc ${tagFilter.has(tag.id) ? "on" : ""}`}
              aria-pressed={tagFilter.has(tag.id)}
              onClick={() => toggleTagFilter(tag.id)}
            >
              <TagDot color={tag.color} />
              {tag.name}
              <span className="mut">{servers.filter((server) => server.tagIds.includes(tag.id)).length}</span>
            </button>
          ))}
          <button className="chip" onClick={() => set({ dialog: { kind: "manageTags" } })}>
            {t("จัดการแท็ก", "Manage tags")}
          </button>
        </div>
        <ServerTable
          servers={rows}
          filtering={filtering}
          activity={activity}
          selectedId={selected?.id ?? null}
          grouped={grouped}
        />
        {!rows.length && (
          <div className="col" style={{ alignItems: "flex-start", gap: 10, padding: "12px 10px" }}>
            <p>{t("ไม่มีเซิร์ฟเวอร์ที่ตรงกับตัวกรองนี้", "No server matches this filter")}</p>
            <button
              className="btn"
              onClick={() => {
                setQuery("");
                set({ environment: "all", tagFilter: new Set() });
              }}
            >
              {t("ล้างตัวกรอง", "Clear filter")}
            </button>
          </div>
        )}
        <PickedBar />
      </section>
      {selected && <Inspector server={selected} activity={activity.get(selected.id)} />}
    </>
  );
}

function PickedBar() {
  const t = useText();
  const servers = useStore((state) => state.servers);
  const pickedServers = useStore((state) => state.pickedServers);
  // In the order of the list, not the order they were ticked.
  const picked = servers.filter((server) => pickedServers.has(server.id)).map((server) => server.id);
  if (!picked.length) return null;
  const clear = () => set({ pickedServers: new Set() });
  const move = (value: string) => {
    if (value === "new") set({ dialog: { kind: "group", group: null, parentId: null, serverIds: picked } });
    else void moveServers(picked, value || null);
  };
  return (
    <div className="bulk" role="toolbar" aria-label={t("จัดการเครื่องที่เลือก", "Selected servers")}>
      <h2 className="grow" style={{ whiteSpace: "nowrap" }}>
        {t(`เลือก ${picked.length} เครื่อง`, `${picked.length} selected`)}
      </h2>
      <select
        className="inp"
        style={{ width: 190 }}
        value="choose"
        onChange={(event) => move(event.target.value)}
        aria-label={t("ย้ายไปกลุ่ม", "Move to group")}
      >
        <option value="choose" disabled hidden>
          {t("ย้ายไปกลุ่ม", "Move to group")}
        </option>
        <GroupOptions root={t("ไม่ได้จัดกลุ่ม", "Ungrouped")} />
        <option value="new">{t("สร้างกลุ่มใหม่…", "New group…")}</option>
      </select>
      <button className="btn" onClick={() => set({ dialog: { kind: "assignTags", serverIds: picked } })}>
        <Tag size={15} />
        {t("ติดแท็ก", "Tags")}
      </button>
      <button
        className="btn pri"
        onClick={() => {
          clear();
          openTogether(picked);
        }}
      >
        {t("เปิดพร้อมกัน", "Open together")}
      </button>
      <IconButton label={t("เลิกเลือก", "Clear selection")} onClick={clear}>
        <X size={16} />
      </IconButton>
    </div>
  );
}
