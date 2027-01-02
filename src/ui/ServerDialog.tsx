import { useState, type FormEvent } from "react";
import type { AuthMethod } from "../ipc/bindings/AuthMethod";
import type { Environment } from "../ipc/bindings/Environment";
import type { ServerInput } from "../ipc/bindings/ServerInput";
import type { ServerView } from "../ipc/bindings/ServerView";
import { asAppError, ipc } from "../ipc/client";
import { NO_GROUP } from "../lib/groups";
import { jumpChoices, wayTo } from "../lib/jumps";
import { baseName } from "../lib/paths";
import { parseSshCommand, suggestName } from "../lib/ssh-command";
import { errorText } from "../state/errors";
import { openServer } from "../state/sessions";
import { get, say, set, tr, useStore, useText } from "../state/store";
import { authName } from "./names";
import { Hops } from "./Route";
import { ServerVpnField } from "./VpnSelect";
import { CloseButton, closeOverlays, GroupOptions, Modal, Segments, ServerOptions, TagDot } from "./parts";

export function toInput(server: ServerView): ServerInput {
  const { id, hasCredential, ...input } = server;
  return input;
}

export function blank(): ServerInput {
  const { defaultPort, connectTimeout } = get().settings.connection;
  return {
    groupId: null,
    name: "",
    environment: "development",
    isPinned: false,
    keepsWork: false,
    hostname: "",
    port: defaultPort,
    username: "",
    authMethod: "private_key",
    identityPath: null,
    jumpServerId: null,
    vpnId: null,
    connectTimeout,
    keepaliveInterval: 30,
    terminalType: "xterm-256color",
    notes: null,
    tagIds: [],
  };
}

function fromCommand(command: string, input: ServerInput): ServerInput {
  const target = parseSshCommand(command);
  if (!target) return input;
  return {
    ...input,
    hostname: target.host,
    name: suggestName(target.host),
    username: target.user ?? input.username,
    port: target.port ? Number(target.port) : input.port,
    authMethod: target.usesKey ? "private_key" : input.authMethod,
    jumpServerId: target.jump ? (savedAs(target.jump)?.id ?? null) : input.jumpServerId,
  };
}

function savedAs(host: string): ServerView | undefined {
  return get().servers.find(({ name, hostname }) => [name, hostname].some((text) => text.toLowerCase() === host.toLowerCase()));
}

function problem(input: ServerInput): string | null {
  if (!input.hostname.trim()) return tr("ใส่โฮสต์หรือ IP ของเซิร์ฟเวอร์", "Enter the server's host or IP address");
  if (!input.username.trim()) return tr("ใส่ชื่อผู้ใช้ที่ใช้เข้าสู่ระบบ", "Enter the user to sign in as");
  if (!(input.port >= 1 && input.port <= 65535))
    return tr("พอร์ตต้องอยู่ระหว่าง 1 ถึง 65535", "Port must be between 1 and 65535");
  if (input.authMethod === "private_key" && !input.identityPath)
    return tr("เลือกไฟล์คีย์ SSH ที่ใช้กับเซิร์ฟเวอร์นี้", "Choose the SSH key file for this server");
  return null;
}

export function ServerDialog({ server, command }: { server: ServerView | null; command?: string }) {
  const t = useText();
  const groups = useStore((state) => state.groups);
  const tags = useStore((state) => state.tags);
  const servers = useStore((state) => state.servers);
  const [pasted, setPasted] = useState(command ?? "");
  const [input, setInput] = useState(() => (server ? toInput(server) : fromCommand(command ?? "", blank())));
  const [forget, setForget] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const change = (part: Partial<ServerInput>) => {
    setInput((current) => ({ ...current, ...part }));
    setError(null);
  };
  const jumps = jumpChoices(servers, server?.id ?? null);
  const jumpHost = parseSshCommand(pasted)?.jump;
  const missingJump = jumpHost && !savedAs(jumpHost) && !input.jumpServerId ? jumpHost : null;
  const title = server ? t("แก้ไขเซิร์ฟเวอร์", "Edit server") : t("เพิ่มเซิร์ฟเวอร์", "Add server");

  const save = async (connect: boolean) => {
    const issue = problem(input);
    if (issue) return setError(issue);
    setSaving(true);
    const ready = { ...input, name: input.name.trim() || input.hostname.trim() };
    const secret = { action: forget ? "clear" : "keep" } as const;
    try {
      const saved = server ? await ipc.updateServer(server.id, ready, secret) : await ipc.createServer(ready, secret);
      const others = get().servers.filter((other) => other.id !== saved.server.id);
      const servers = [...others, saved.server].sort((a, b) => a.name.localeCompare(b.name));
      set({ servers, selectedServer: saved.server.id, dialog: null });
      if (saved.credentialError) say(errorText(saved.credentialError));
      if (connect) openServer(saved.server.id);
      else if (!saved.credentialError) say(t(`บันทึก ${saved.server.name} แล้ว`, `Saved ${saved.server.name}`));
    } catch (reason) {
      setError(errorText(asAppError(reason)));
      setSaving(false);
    }
  };
  const pickKey = async () => {
    try {
      const identityPath = await ipc.pickIdentity();
      if (identityPath) change({ identityPath });
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void save(!server);
  };
  const methods: AuthMethod[] = ["private_key", "password", "agent", "keyboard_interactive"];
  const environments: [Environment, string][] = [
    ["production", "Production"],
    ["staging", "Staging"],
    ["development", "Dev"],
  ];

  return (
    <Modal label={title}>
      <form className="col" style={{ overflow: "auto", padding: "22px 24px", gap: 16 }} onSubmit={submit}>
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        {!server && (
          <label className="fld">
            <span>
              {t(
                "วางคำสั่ง ssh ที่ใช้อยู่ แล้วช่องด้านล่างจะเติมให้เอง",
                "Paste the ssh command you use now and the form fills itself",
              )}
            </span>
            <input
              className="inp mono"
              data-autofocus
              spellCheck={false}
              placeholder="ssh deploy@10.20.0.31 -p 2222"
              value={pasted}
              onChange={(event) => {
                setPasted(event.target.value);
                setInput((current) => fromCommand(event.target.value, current));
                setError(null);
              }}
            />
          </label>
        )}
        <div className="two">
          <label className="fld">
            <span>{t("ชื่อ", "Name")}</span>
            <input
              className="inp"
              data-autofocus={server ? true : undefined}
              value={input.name}
              onChange={(event) => change({ name: event.target.value })}
            />
          </label>
          <label className="fld">
            <span>{t("ผู้ใช้", "User")}</span>
            <input
              className="inp"
              spellCheck={false}
              autoCapitalize="off"
              value={input.username}
              onChange={(event) => change({ username: event.target.value })}
            />
          </label>
          <label className="fld">
            <span>{t("โฮสต์", "Host")}</span>
            <input
              className="inp mono"
              spellCheck={false}
              autoCapitalize="off"
              value={input.hostname}
              onChange={(event) => change({ hostname: event.target.value })}
            />
          </label>
          <label className="fld">
            <span>{t("พอร์ต", "Port")}</span>
            <input
              className="inp"
              inputMode="numeric"
              value={input.port || ""}
              onChange={(event) => change({ port: Number(event.target.value.replace(/\D/g, "").slice(0, 5)) })}
            />
          </label>
        </div>
        {jumps.length > 0 && (
          <label className="fld">
            <span>{t("เชื่อมต่อผ่าน", "Connect through")}</span>
            <select
              className="inp"
              value={input.jumpServerId ?? ""}
              onChange={(event) => {
                const jumpServerId = event.target.value || null;
                change(jumpServerId ? { jumpServerId, vpnId: null } : { jumpServerId });
              }}
            >
              <option value="">{t("เชื่อมต่อโดยตรง", "Directly")}</option>
              <ServerOptions servers={jumps} />
            </select>
          </label>
        )}
        {input.jumpServerId && (
          <Hops
            hops={[
              ...wayTo(servers, input.jumpServerId).map(({ id, name, environment }) => ({
                id,
                name,
                environment,
                state: "planned" as const,
                text: t("เครื่องกลาง", "Jump server"),
              })),
              {
                id: server?.id ?? "new",
                name: input.name.trim() || input.hostname.trim() || t("เซิร์ฟเวอร์ใหม่", "New server"),
                environment: input.environment,
                state: "planned",
                text: t("ปลายทาง", "Destination"),
              },
            ]}
          />
        )}
        <ServerVpnField vpnId={input.vpnId} jumpServerId={input.jumpServerId} onChange={(vpnId) => change({ vpnId })} />
        {missingJump && (
          <p className="y">
            {t(
              `คำสั่งนี้ต่อผ่าน ${missingJump} ซึ่งยังไม่มีในโปรแกรม เพิ่มเครื่องนั้นก่อน แล้วเลือกที่ เชื่อมต่อผ่าน`,
              `This command goes through ${missingJump}, which is not in the app yet. Add it first, then choose it under Connect through.`,
            )}
          </p>
        )}
        {groups.length > 0 && (
          <label className="fld">
            <span>{t("กลุ่ม", "Group")}</span>
            <select
              className="inp"
              value={input.groupId ?? NO_GROUP}
              onChange={(event) => change({ groupId: event.target.value || null })}
            >
              <GroupOptions root={t("ไม่ได้จัดกลุ่ม", "Ungrouped")} />
            </select>
          </label>
        )}
        {tags.length > 0 && (
          <div className="fld">
            <span>{t("แท็ก", "Tags")}</span>
            <div className="row" style={{ flexWrap: "wrap", gap: 4 }} role="group" aria-label={t("แท็ก", "Tags")}>
              {tags.map(({ id, name, color }) => {
                const on = input.tagIds.includes(id);
                const tagIds = on ? input.tagIds.filter((other) => other !== id) : [...input.tagIds, id];
                return (
                  <button
                    key={id}
                    type="button"
                    className={`chip tagc ${on ? "on" : ""}`}
                    aria-pressed={on}
                    onClick={() => change({ tagIds })}
                  >
                    <TagDot color={color} />
                    {name}
                  </button>
                );
              })}
            </div>
          </div>
        )}
        <div className="fld">
          <span>{t("สภาพแวดล้อม", "Environment")}</span>
          <Segments
            className="wrap"
            label={t("สภาพแวดล้อม", "Environment")}
            value={input.environment}
            options={environments}
            onChange={(environment) => change({ environment })}
          />
        </div>
        <div className="fld">
          <span>{t("ยืนยันตัวตนด้วย", "Sign in with")}</span>
          <Segments
            className="wrap"
            label={t("ยืนยันตัวตนด้วย", "Sign in with")}
            value={input.authMethod}
            options={methods.map((method) => [method, authName(method)])}
            onChange={(authMethod) => change({ authMethod })}
          />
        </div>
        {input.authMethod === "private_key" && (
          <div className="row">
            <button type="button" className="btn" onClick={() => void pickKey()}>
              {t("เลือกไฟล์คีย์", "Choose key file")}
            </button>
            <span className="mono cut grow mut" title={input.identityPath ?? undefined}>
              {input.identityPath
                ? baseName(input.identityPath)
                : t("ยังไม่ได้เลือก เช่น id_ed25519", "None chosen, for example id_ed25519")}
            </span>
          </div>
        )}
        {input.authMethod === "password" && !server?.hasCredential && (
          <p className="mut">
            {t(
              "Nex Remote จะถามรหัสผ่านตอนเชื่อมต่อ หลังตรวจตัวตนของเซิร์ฟเวอร์แล้ว",
              "Nex Remote asks for the password when you connect, after checking the server's identity.",
            )}
          </p>
        )}
        <label className="fld">
          <span>{t("บันทึกช่วยจำ (ไม่บังคับ)", "Notes (optional)")}</span>
          <textarea rows={2} value={input.notes ?? ""} onChange={(event) => change({ notes: event.target.value })} />
        </label>
        <label className="row">
          <input
            type="checkbox"
            checked={input.isPinned}
            onChange={(event) => change({ isPinned: event.target.checked })}
          />
          <span>{t("ปักหมุดไว้ที่แถบด้านซ้าย", "Pin to the sidebar")}</span>
        </label>
        {server?.hasCredential && (
          <label className="row">
            <input type="checkbox" checked={forget} onChange={(event) => setForget(event.target.checked)} />
            <span>{t("ลบรหัสที่บันทึกไว้ของเซิร์ฟเวอร์นี้", "Delete the saved password for this server")}</span>
          </label>
        )}
        {error && (
          <p className="err" role="alert">
            {error}
          </p>
        )}
        <div className="row" style={{ justifyContent: "flex-end" }}>
          {server ? (
            <>
              <button type="button" className="btn" onClick={closeOverlays}>
                {t("ยกเลิก", "Cancel")}
              </button>
              <button className="btn pri" disabled={saving}>
                {t("บันทึก", "Save")}
              </button>
            </>
          ) : (
            <>
              <button type="button" className="btn" disabled={saving} onClick={() => void save(false)}>
                {t("บันทึก", "Save")}
              </button>
              <button className="btn pri" disabled={saving}>
                {t("บันทึกและเชื่อมต่อ", "Save and connect")}
              </button>
            </>
          )}
        </div>
      </form>
    </Modal>
  );
}
