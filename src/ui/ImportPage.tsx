import { Cable, FileText, Folder, FolderOpen, Play, Server, SquareTerminal, Waypoints } from "lucide-react";
import { useEffect, useState } from "react";
import type { Environment } from "../ipc/bindings/Environment";
import type { ImportFormat } from "../ipc/bindings/ImportFormat";
import type { ImportPreview } from "../ipc/bindings/ImportPreview";
import type { ImportRow } from "../ipc/bindings/ImportRow";
import type { SkipReason } from "../ipc/bindings/SkipReason";
import { asAppError, ipc } from "../ipc/client";
import { ENVIRONMENTS } from "../lib/format";
import { namedEnvironment } from "../lib/import";
import { routeText } from "../lib/tunnels";
import { errorText } from "../state/errors";
import { importServers } from "../state/imports";
import { serverCount } from "../state/organise";
import { get, set, useStore, useText } from "../state/store";
import { authName } from "./names";
import { ARIA_CHECKED, CheckMark, type CheckState } from "./parts";
import { blank } from "./ServerDialog";

/** What the user changed about a row, by its place in the file. */
interface Change {
  ticked?: boolean;
  environment?: Environment | "";
  username?: string;
}

type Changes = Record<number, Change>;

interface Row extends ImportRow {
  index: number;
  /** The saved server that is the same one. */
  saved: string | undefined;
  /** Whether it can be added at all. */
  open: boolean;
  ticked: boolean;
  environment: Environment | "";
  /** What the user typed, for files that leave it out. */
  typedUser: string;
}

const CHOICES: Environment[] = ["production", "staging", "development"];

function rowsOf(preview: ImportPreview, changes: Changes, savedId: (row: ImportRow) => string | undefined): Row[] {
  const rows: Row[] = preview.servers.map((server, index) => {
    const change = changes[index] ?? {};
    const saved = savedId(server);
    const open = !server.obstacle && !saved;
    return {
      ...server,
      index,
      saved,
      open,
      // That user is usually for git only.
      ticked: open && (change.ticked ?? server.username !== "git"),
      environment: change.environment ?? namedEnvironment([server.name, ...server.folder]) ?? "",
      typedUser: change.username ?? "",
    };
  });
  // A server can only come along with the one it is reached through.
  const canReach = ({ jump }: Row): boolean => {
    const via = jump === null ? undefined : rows[jump];
    return !via || !!via.saved || (via.ticked && canReach(via));
  };
  return rows.map((row) => ({ ...row, ticked: row.ticked && canReach(row) }));
}

export function ImportPage() {
  const t = useText();
  const servers = useStore((state) => state.servers);
  const [previews, setPreviews] = useState<Partial<Record<ImportFormat, ImportPreview>>>({});
  const [failed, setFailed] = useState<Partial<Record<ImportFormat, string>>>({});
  const [searched, setSearched] = useState(false);
  const [chosen, setChosen] = useState<ImportFormat | null>(null);
  const [changes, setChanges] = useState<Changes>({});
  /** Which rows were ticked or left out along with the one clicked. */
  const [note, setNote] = useState("");
  const [makesGroups, setMakesGroups] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [adding, setAdding] = useState(false);

  useEffect(() => {
    let current = true;
    const look = async () => {
      const sources = await ipc.importSources().catch(() => []);
      for (const { format } of sources) {
        try {
          const preview = await ipc.readImport(format);
          if (current) setPreviews((previews) => ({ [format]: preview, ...previews }));
        } catch (reason) {
          const text = errorText(asAppError(reason));
          if (current) setFailed((failed) => ({ ...failed, [format]: text }));
        }
      }
      if (!current) return;
      setSearched(true);
      setChosen((chosen) => chosen ?? sources[0]?.format ?? null);
    };
    void look();
    return () => {
      current = false;
    };
  }, []);

  const show = (format: ImportFormat) => {
    setChosen(format);
    setChanges({});
    setNote("");
    setError(null);
  };
  const pick = async () => {
    setError(null);
    try {
      const preview = await ipc.pickImport();
      if (!preview) return;
      setPreviews((previews) => ({ ...previews, [preview.source.format]: preview }));
      show(preview.source.format);
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    }
  };
  const describe = (format: ImportFormat) => {
    const preview = previews[format];
    if (preview) return t(`พบแล้ว ${preview.servers.length} เครื่อง`, `Found, ${serverCount(preview.servers.length)}`);
    if (failed[format]) return t("อ่านไม่ได้", "Can't be read");
    return searched ? t("ไม่พบ เลือกไฟล์เองได้", "Not found. Choose the file yourself.") : t("กำลังค้นหา", "Looking");
  };
  const sources: [ImportFormat, string, typeof Server][] = [
    ["sshConfig", "~/.ssh/config", SquareTerminal],
    ["mobaxterm", "MobaXterm", FileText],
  ];
  const preview = chosen && previews[chosen];
  // Compared here too, so that servers just added are shown as such.
  const savedId = (row: ImportRow) =>
    servers.find(
      (server) =>
        server.hostname === row.hostname &&
        server.port === row.port &&
        server.username === row.username &&
        (server.jumpServerId === null) === (row.jump === null),
    )?.id;
  const rows = preview ? rowsOf(preview, changes, savedId) : [];

  const add = async () => {
    setAdding(true);
    setError(null);
    try {
      const { connection } = get().settings;
      const ticked = rows.filter((row) => row.ticked);
      const placeOf = (index: number | null) => {
        const place = ticked.findIndex((row) => row.index === index);
        return place < 0 ? null : place;
      };
      await importServers(
        ticked.map((row) => ({
            server: {
              ...blank(),
              name: row.name,
              hostname: row.hostname,
              port: row.port,
              username: row.username ?? row.typedUser.trim(),
              environment: row.environment || "development",
              authMethod: row.authMethod,
              identityPath: row.identityPath,
              jumpServerId: row.jump === null ? null : (rows[row.jump]?.saved ?? null),
              connectTimeout: connection.connectTimeout,
            },
            folder: makesGroups ? row.folder : [],
            commands: row.commands,
            tunnels: row.tunnels,
            jump: placeOf(row.jump),
          })),
      );
    } catch (reason) {
      setError(errorText(asAppError(reason)));
      setAdding(false);
    }
  };

  return (
    <section className="page">
      <div className="row" style={{ gap: 14 }}>
        <button className="btn" onClick={() => set({ screen: "servers" })}>
          <Server size={15} />
          {t("เซิร์ฟเวอร์", "Servers")}
        </button>
        <h1>{t("นำเข้าเซิร์ฟเวอร์", "Import servers")}</h1>
      </div>
      <div className="srcs" role="group" aria-label={t("นำเข้าจาก", "Import from")}>
        {sources.map(([format, name, Icon]) => (
          <button key={format} className={`srcb ${chosen === format ? "on" : ""}`} aria-pressed={chosen === format} onClick={() => show(format)}>
            <Icon size={20} />
            <span className="col" style={{ minWidth: 0 }}>
              <b>{name}</b>
              <span className="mut">{describe(format)}</span>
            </span>
          </button>
        ))}
      </div>
      {error && !preview && (
        <p className="err" role="alert">
          {error}
        </p>
      )}
      {searched && !preview && <Missing format={chosen} problem={chosen && failed[chosen]} onPick={() => void pick()} />}
      {preview && (
        <>
          <div className="row" style={{ margin: "-8px 0 -6px", flexWrap: "wrap" }}>
            <span className="mut">
              {t("อ่านจาก", "Read from")} <span className="mono">{preview.source.path}</span>
            </span>
            <button className="btn ghost" style={{ height: 28, padding: "0 8px" }} onClick={() => void pick()}>
              {t("เลือกไฟล์อื่น", "Choose another file")}
            </button>
          </div>
          <Preview
            rows={rows}
            onChange={(update, note) => {
              setChanges((changes) => ({ ...changes, ...update(changes) }));
              if (note !== undefined) setNote(note);
            }}
          />
          <Skipped preview={preview} />
          <AddBar
            rows={rows}
            note={note}
            error={error}
            adding={adding}
            groups={rows.some((row) => row.folder.length > 0) ? makesGroups : null}
            onGroups={setMakesGroups}
            onFill={(environment) =>
              setChanges((changes) => ({
                ...changes,
                ...Object.fromEntries(
                  rows.filter((row) => row.ticked && !row.environment).map(({ index }) => [index, { ...changes[index], environment }]),
                ),
              }))
            }
            onAdd={() => void add()}
          />
        </>
      )}
    </section>
  );
}

function Missing({ format, problem, onPick }: { format: ImportFormat | null; problem: string | null | undefined; onPick: () => void }) {
  const t = useText();
  const isMoba = format === "mobaxterm";
  return (
    <div className="empt" style={{ padding: "10px 0" }}>
      <h2>
        {isMoba
          ? t("ส่งออกรายการจาก MobaXterm ก่อน", "Export your sessions from MobaXterm first")
          : t("ไม่พบไฟล์ตั้งค่า SSH บนเครื่องนี้", "No SSH config on this computer")}
      </h2>
      {problem && <p className="err">{problem}</p>}
      <p>
        {isMoba
          ? t(
              "ใน MobaXterm คลิกขวาที่ User sessions แล้วเลือกส่งออกเป็นไฟล์ จากนั้นเลือกไฟล์ .mxtsessions ที่นี่",
              "In MobaXterm, right-click User sessions and export them to a file. Then choose the .mxtsessions file here.",
            )
          : t("ถ้าเก็บไว้ที่อื่น เลือกไฟล์นั้นได้ที่นี่", "If you keep it somewhere else, choose the file here.")}
      </p>
      <div className="row">
        <button className="btn pri" onClick={onPick}>
          <FolderOpen size={15} />
          {t("เลือกไฟล์", "Choose file")}
        </button>
      </div>
    </div>
  );
}

/** The rows that a row is reached through. */
function passedBy(rows: Row[], { jump }: Row): Row[] {
  const passed: Row[] = [];
  for (let row = jump === null ? undefined : rows[jump]; row && !passed.includes(row); ) {
    passed.push(row);
    row = row.jump === null ? undefined : rows[row.jump];
  }
  return passed;
}

function tickState(rows: Row[]): CheckState {
  const open = rows.filter((row) => row.open);
  const ticked = open.filter((row) => row.ticked).length;
  if (!ticked) return "none";
  return ticked === open.length ? "all" : "some";
}

function Preview({ rows, onChange }: { rows: Row[]; onChange: (update: (changes: Changes) => Changes, note?: string) => void }) {
  const t = useText();
  const state = tickState(rows);
  const change = (index: number, part: Change) => onChange((changes) => ({ [index]: { ...changes[index], ...part } }));
  const tick = (row: Row) => {
    const ticked = !row.ticked;
    const along = ticked ? passedBy(rows, row) : rows.filter((other) => passedBy(rows, other).includes(row));
    const changed = along.filter((other) => other.open && other.ticked !== ticked).map((other) => other.name);
    const names = changed.join(", ");
    let note = "";
    if (names && ticked) note = t(`เลือก ${names} ด้วย เพราะ ${row.name} ต้องเชื่อมต่อผ่าน`, `Also selected ${names}, which ${row.name} goes through`);
    else if (names) note = t(`เอา ${names} ออกด้วย เพราะต้องผ่าน ${row.name}`, `Also left out ${names}, which ${changed.length === 1 ? "goes" : "go"} through ${row.name}`);
    onChange((changes) => Object.fromEntries([row, ...along].map(({ index }) => [index, { ...changes[index], ticked }])), note);
  };
  const tickAll = () =>
    onChange(
      (changes) => Object.fromEntries(rows.filter((row) => row.open).map(({ index }) => [index, { ...changes[index], ticked: state !== "all" }])),
      "",
    );
  return (
    <div className="scrollx">
      <table className="tb imp">
        <thead>
          <tr>
            <th scope="col" style={{ width: "40%" }}>
              <div className="row" style={{ gap: 11 }}>
                <button className="cbb" role="checkbox" aria-checked={ARIA_CHECKED[state]} aria-label={t("เลือกทั้งหมด", "Select all")} onClick={tickAll}>
                  <CheckMark state={state} />
                </button>
                <span>{t("เซิร์ฟเวอร์", "Server")}</span>
              </div>
            </th>
            <th scope="col" style={{ width: "40%" }}>{t("เข้าสู่ระบบและสิ่งที่มาด้วย", "Sign-in and what comes along")}</th>
            <th scope="col" style={{ width: "20%" }}>{t("สภาพแวดล้อม", "Environment")}</th>
          </tr>
        </thead>
        <tbody>
          {rows.map((row) => (
            <PreviewRow key={row.index} row={row} via={row.jump === null ? undefined : rows[row.jump]} onTick={() => tick(row)} onChange={(part) => change(row.index, part)} />
          ))}
        </tbody>
      </table>
    </div>
  );
}

function PreviewRow(props: { row: Row; via: Row | undefined; onTick: () => void; onChange: (part: Change) => void }) {
  const t = useText();
  const { row, via, onTick, onChange } = props;
  const { name, open, ticked, username, environment } = row;
  const place = `${row.hostname}${row.port === 22 ? "" : `:${row.port}`}`;
  let note = "";
  if (row.obstacle === "jumpHost") {
    note = t("ต้องผ่านเครื่องกลางที่โปรแกรมใช้ไม่ได้", "Goes through a jump server that cannot be used");
  } else if (row.obstacle === "proxy") {
    note = t("ต้องผ่าน proxy ซึ่งโปรแกรมยังไม่รองรับ", "Goes through a proxy, which the app cannot do yet");
  } else if (row.obstacle === "invalidAddress") note = t("ที่อยู่หรือพอร์ตใช้ไม่ได้", "The address or port cannot be used");
  else if (!open) note = t("มีในโปรแกรมแล้ว", "Already in the app");
  else if (username === "git") {
    note = t(
      "ผู้ใช้ชื่อ git มักใช้กับ git อย่างเดียว จึงไม่ได้เลือกให้",
      "The user is git, usually for git only, so it is not selected",
    );
  }
  let signIn = authName(row.authMethod);
  if (row.identityPath) signIn = row.identityPath;
  else if (row.authMethod === "password") signIn = t("รหัสผ่าน ถามตอนเชื่อมต่อ", "Password, asked when connecting");
  return (
    <tr className={open ? "" : "offr"}>
      <th scope="row">
        <div className="row" style={{ gap: 11 }}>
          {open ? (
            <button
              className="cbb"
              role="checkbox"
              aria-checked={ticked}
              aria-label={t(`เลือก ${name}`, `Select ${name}`)}
              onClick={onTick}
            >
              <CheckMark state={ticked ? "all" : "none"} />
            </button>
          ) : (
            <span style={{ width: 18, flex: "none" }} />
          )}
          <span className="nmh">
            <b className="cut" title={name}>{name}</b>
            <span className="mut cut hst">{username ? `${username}@${place}` : place}</span>
            {row.folder.length > 0 && (
              <span className="mut row hst" style={{ gap: 5 }}>
                <Folder size={13} />
                <span className="cut">{row.folder.join(" / ")}</span>
              </span>
            )}
          </span>
        </div>
      </th>
      <td>
        <div className="nmh" style={{ fontSize: 12.5 }}>
          <span className={row.identityPath ? "mono cut" : "cut"} title={signIn}>{signIn}</span>
          {row.identityPath && !row.identityFound && (
            <span className="y">{t("ไม่พบไฟล์คีย์นี้ เลือกใหม่ได้หลังนำเข้า", "Key file not found. Choose it after importing.")}</span>
          )}
          {via && (
            <span className="row" style={{ gap: 6 }}>
              <Waypoints size={14} />
              <span className="cut">
                {via.saved ? t(`ผ่าน ${via.name} ที่มีอยู่แล้ว`, `Through ${via.name}, already in the app`) : t(`ผ่าน ${via.name}`, `Through ${via.name}`)}
              </span>
            </span>
          )}
          {row.commands.map((command) => (
            <span key={command} className="row" style={{ gap: 6 }}>
              <Play size={13} />
              <span className="mono cut" title={command}>{command}</span>
            </span>
          ))}
          {row.tunnels.map((route, index) => (
            <span key={index} className="row" style={{ gap: 6 }}>
              <Cable size={14} />
              <span className="mono cut">{routeText(route, name)}</span>
            </span>
          ))}
          {note && <span className="mut">{note}</span>}
        </div>
      </td>
      <td>
        {open && (
          <div className="col" style={{ gap: 6 }}>
            <select
              className={`inp ${ticked && !environment ? "need" : ""}`}
              value={environment}
              onChange={(event) => onChange({ environment: event.target.value as Environment | "" })}
              aria-label={t(`สภาพแวดล้อมของ ${name}`, `Environment of ${name}`)}
            >
              <option value="">{t("ยังไม่ระบุ", "Not set")}</option>
              {CHOICES.map((choice) => (
                <option key={choice} value={choice}>{ENVIRONMENTS[choice].name}</option>
              ))}
            </select>
            {username === null && (
              <input
                className={`inp ${ticked && !row.typedUser.trim() ? "need" : ""}`}
                spellCheck={false}
                placeholder={t("ชื่อผู้ใช้", "User")}
                aria-label={t(`ชื่อผู้ใช้ของ ${name}`, `User for ${name}`)}
                value={row.typedUser}
                onChange={(event) => onChange({ username: event.target.value })}
              />
            )}
          </div>
        )}
      </td>
    </tr>
  );
}

function Skipped({ preview: { skipped, source } }: { preview: ImportPreview }) {
  const t = useText();
  if (!skipped.length) return null;
  const reasons: Record<SkipReason, string> = {
    pattern: t("เป็นรูปแบบชื่อ ไม่ใช่เครื่อง ค่าในนี้ใช้กับเครื่องที่ตรงแล้ว", "A name pattern, not a server. Its settings are applied to the servers it matches."),
    match: t("เป็นเงื่อนไข Match ซึ่งโปรแกรมไม่อ่าน", "A Match condition, which the app does not read"),
    otherKind: t("ไม่ใช่ SSH จึงยังไม่รองรับ", "Not SSH, so the app does not support it yet"),
    unreadable: t("อ่านบรรทัดนี้ไม่เข้าใจ", "This line could not be understood"),
    missingInclude: t("ไม่พบไฟล์ที่อ้างถึง", "The included file was not found"),
  };
  return (
    <div className="col" style={{ gap: 5 }}>
      <h2>{t(`ไม่ได้นำมา ${skipped.length} รายการ`, `${skipped.length} ${skipped.length === 1 ? "entry" : "entries"} left out`)}</h2>
      {skipped.map(({ name, reason }, index) => (
        <p key={`${source.path} ${index}`}>
          <span className="mono">{name}</span> <span className="mut">{reasons[reason]}</span>
        </p>
      ))}
    </div>
  );
}

function AddBar(props: {
  rows: Row[];
  note: string;
  error: string | null;
  adding: boolean;
  /** `null` when the file has no folders. */
  groups: boolean | null;
  onGroups: (on: boolean) => void;
  onFill: (environment: Environment) => void;
  onAdd: () => void;
}) {
  const t = useText();
  const ticked = props.rows.filter((row) => row.ticked);
  const unset = ticked.filter((row) => !row.environment).length;
  const nameless = ticked.filter((row) => row.username === null && !row.typedUser.trim()).length;
  return (
    <div className="bulk" style={{ padding: "14px 16px 14px 18px" }}>
      <div className="grow col" style={{ gap: 4, minWidth: 260 }}>
        {props.error && (
          <p className="err" role="alert">
            {props.error}
          </p>
        )}
        {props.note && <p role="status">{props.note}</p>}
        {unset > 0 && (
          <div className="row" style={{ flexWrap: "wrap", gap: "6px 10px" }}>
            <span>
              {t(
                `อีก ${unset} เครื่องยังไม่ระบุสภาพแวดล้อม ตั้งทั้งหมดเป็น`,
                `${serverCount(unset)} ${unset === 1 ? "has" : "have"} no environment yet. Set all to`,
              )}
            </span>
            {CHOICES.map((choice) => (
              <button key={choice} className={`tape ${ENVIRONMENTS[choice].tape}`} onClick={() => props.onFill(choice)}>
                {ENVIRONMENTS[choice].name}
              </button>
            ))}
          </div>
        )}
        {nameless > 0 && (
          <span>{t(`อีก ${nameless} เครื่องยังไม่มีชื่อผู้ใช้`, `${serverCount(nameless)} ${nameless === 1 ? "needs" : "need"} a user`)}</span>
        )}
        {props.groups !== null && (
          <label className="row">
            <input type="checkbox" checked={props.groups} onChange={(event) => props.onGroups(event.target.checked)} />
            <span>{t("สร้างกลุ่มตามโฟลเดอร์ใน MobaXterm", "Make groups from the MobaXterm folders")}</span>
          </label>
        )}
        <span className="mut">
          {t(
            "รหัสผ่านไม่ถูกนำเข้า โปรแกรมจะถามตอนเชื่อมต่อครั้งแรก",
            "Passwords are not imported. You are asked on the first connection.",
          )}
        </span>
      </div>
      <button className="btn pri" disabled={!ticked.length || unset > 0 || nameless > 0 || props.adding} onClick={props.onAdd}>
        {t(`นำเข้า ${ticked.length} เครื่อง`, `Import ${serverCount(ticked.length)}`)}
      </button>
    </div>
  );
}
