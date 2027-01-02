// The logs of many servers as one, in order of time.
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { ArrowDown, Copy, Pause, Play, Plus, Search, SquareTerminal, X } from "lucide-react";
import { memo, useEffect, useLayoutEffect, useMemo, useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import type { LogLevel } from "../ipc/bindings/LogLevel";
import type { LogLine } from "../ipc/bindings/LogLine";
import type { LogPage } from "../ipc/bindings/LogPage";
import type { LogPlace } from "../ipc/bindings/LogPlace";
import type { LogSource } from "../ipc/bindings/LogSource";
import { asAppError } from "../ipc/client";
import { logParts, originText, placeKey, placeText, requestId, searchMarks, splitOrigin } from "../lib/logs";
import { errorText } from "../state/errors";
import {
  answerSource,
  changeMinutes,
  changeSearch,
  deleteSet,
  exportLogs,
  goLive,
  MOST_LINES,
  openLine,
  pauseLogs,
  removeSource,
  retrySource,
  saveSet,
  showEarlier,
  showPlaces,
  signInForSource,
  sourceName,
  toggleSource,
  watchLogs,
} from "../state/logs";
import { openServer, serverName } from "../state/sessions";
import { say, serverOf, set, tr, useStore, useText } from "../state/store";
import { IconButton, Segments } from "./parts";

const addSources = () => set({ dialog: { kind: "logSources" } });

const clock = (at: number) => new Date(at).toLocaleTimeString("en-GB");

export function LogsPage() {
  const t = useText();
  const logs = useStore((state) => state.logs);
  const sets = useStore((state) => state.logSets);
  const [name, setName] = useState<string | null>(null);
  const [error, setError] = useState("");
  useEffect(watchLogs, []);
  const { places, page, setId } = logs;
  const current = sets.find(({ id }) => id === setId);
  const save = async (event: FormEvent) => {
    event.preventDefault();
    try {
      await saveSet(name ?? "");
      setName(null);
      setError("");
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    }
  };
  return (
    <section className="lgp">
      <div className="lgh">
        <div className="row" style={{ flexWrap: "wrap", gap: 8 }}>
          <h1 style={{ marginRight: 10 }}>{t("Log หลายเครื่อง", "Logs")}</h1>
          {sets.map((one) => (
            <button key={one.id} className={`chip ${one.id === setId ? "on" : ""}`} aria-pressed={one.id === setId} onClick={() => showPlaces(one.places, one.id)}>
              {one.name}
            </button>
          ))}
          {places.length > 0 && !current && name === null && (
            <button className="btn ghost" onClick={() => setName("")}>
              {t("บันทึกชุดนี้", "Save this set")}
            </button>
          )}
          {current && (
            <button className="btn ghost" onClick={() => deleteSet(current)}>
              {t("ลบชุดนี้", "Delete this set")}
            </button>
          )}
          {name !== null && !current && (
            <form className="row" onSubmit={(event) => void save(event)}>
              <input
                className="inp"
                style={{ width: 170 }}
                autoFocus
                maxLength={60}
                placeholder={t("ตั้งชื่อชุด", "Name this set")}
                aria-label={t("ตั้งชื่อชุด", "Name this set")}
                value={name}
                onChange={(event) => setName(event.target.value)}
                onKeyDown={(event) => event.key === "Escape" && setName(null)}
              />
              <button className="btn" disabled={!name.trim()}>
                {t("บันทึก", "Save")}
              </button>
            </form>
          )}
        </div>
        {error && (
          <p className="err" role="alert">
            {error}
          </p>
        )}
        {places.length > 0 && (
          <>
            <Sources places={places} />
            {page?.sources.map((source) => (
              <Trouble key={source.id} source={source} from={page.from} />
            ))}
            <Tools page={page} />
          </>
        )}
      </div>
      {places.length === 0 ? (
        <div className="empt" style={{ padding: "26px 28px" }}>
          <h2>{t("ดู log ของหลายเครื่องเรียงตามเวลาในหน้าเดียว", "See the logs of many servers in one page, in order of time")}</h2>
          <p>
            {t(
              "เลือก service ไฟล์ container หรือ pod ที่อยากดู โปรแกรมอ่านอย่างเดียว ไม่แก้หรือลบ log",
              "Choose the services, files, containers or pods to read. The app only reads. It never changes or deletes logs.",
            )}
          </p>
          <div className="row">
            <button className="btn pri" onClick={addSources}>
              {t("เลือกแหล่งแรก", "Choose the first sources")}
            </button>
          </div>
        </div>
      ) : (
        page && <Lines page={page} />
      )}
    </section>
  );
}

function Sources({ places }: { places: LogPlace[] }) {
  const t = useText();
  const { hidden, colors } = useStore((state) => state.logs);
  return (
    <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
      {places.map((place) => {
        const key = placeKey(place);
        const isOff = hidden.includes(key);
        const label = `${sourceName(place)} ${placeText(place)}`;
        return (
          <span key={key} className={`lsc ${isOff ? "off" : ""}`} style={{ "--s": colors[key] } as React.CSSProperties}>
            <button
              className="row"
              style={{ gap: 7, minWidth: 0 }}
              aria-pressed={!isOff}
              title={`${label}\n${isOff ? t("ซ่อนอยู่ กดเพื่อแสดง", "Hidden. Press to show") : t("กดเพื่อซ่อน", "Press to hide")}`}
              onClick={() => toggleSource(place)}
            >
              <i />
              <b>{sourceName(place)}</b>
              <span className="mono mut full">{placeText(place)}</span>
            </button>
            <IconButton label={t(`เอา ${label} ออก`, `Remove ${label}`)} onClick={() => removeSource(place)}>
              <X size={12} />
            </IconButton>
          </span>
        );
      })}
      <button className="btn" style={{ height: 28 }} onClick={addSources}>
        <Plus size={14} />
        {t("เพิ่มแหล่ง", "Add sources")}
      </button>
    </div>
  );
}

/* A source that needs something */

function troubleText({ place, state, isRoot }: LogSource): string {
  const what = placeText(place);
  const where = place.kind === "pods" ? "Rancher" : serverName(place.serverId);
  const user = place.kind === "pods" ? "" : (serverOf(useStore.getState(), place.serverId)?.username ?? "");
  switch (state.kind) {
    case "denied":
      return isRoot
        ? tr(`${where} ไม่ยอมให้อ่าน ${what}`, `${where} does not allow reading ${what}`)
        : tr(`${where} อ่าน ${what} ไม่ได้ เพราะ ${user} ไม่มีสิทธิ์`, `${user} may not read ${what} on ${where}`);
    case "missing":
      return tr(`ไม่พบ ${what} บน ${where}`, `There is no ${what} on ${where}`);
    case "noProgram":
      return place.kind === "container"
        ? tr(`${where} ไม่มี docker`, `${where} has no Docker`)
        : tr(`${where} ไม่มี journalctl อ่านจากไฟล์ log แทนได้`, `${where} has no journalctl. Read a log file instead.`);
    case "noRoot":
      return tr(`อ่าน ${what} บน ${where} ด้วย sudo ไม่สำเร็จ`, `Reading ${what} on ${where} with sudo did not work`);
    case "signIn":
      return tr(`ต้องเข้าสู่ระบบ ${where} ก่อน`, `Sign in to ${where} first`);
    case "lost":
      return tr(`${where} หลุด กำลังต่อใหม่ บรรทัดช่วงนี้จะตามมาเมื่อต่อได้`, `${where} dropped. Reconnecting. Lines from this time follow once it is back.`);
    case "ended":
      return tr(`${what} บน ${where} หยุดทำงานอยู่ จะอ่านต่อเมื่อเริ่มใหม่`, `${what} on ${where} has stopped. Reading goes on when it starts again.`);
    case "failed":
      return `${where} ${what}: ${errorText(state.error)}`;
    default:
      return "";
  }
}

function Trouble({ source, from }: { source: LogSource; from: number }) {
  const t = useText();
  const { state, place, completeFrom } = source;
  if (state.kind === "asking") return <Password key={`${state.isAgain}`} source={source} question={state.question} isAgain={state.isAgain} />;
  const text = troubleText(source);
  if (!text) {
    if (completeFrom === null || completeFrom <= from) return null;
    const name = `${sourceName(place)} ${placeText(place)}`;
    return (
      <p className="mut">
        {t(`${name} มีบรรทัดมากกว่าที่อ่านมา แสดงครบตั้งแต่ ${clock(completeFrom)}`, `${name} has more lines than were read. It is complete from ${clock(completeFrom)}.`)}
      </p>
    );
  }
  const canBeRoot = place.kind !== "pods" && (state.kind === "denied" || state.kind === "noRoot");
  const canRetry = state.kind === "missing" || state.kind === "failed" || state.kind === "noProgram";
  return (
    <p className="row y" style={{ flexWrap: "wrap" }} role="status">
      {text}
      {canBeRoot && !(source.isRoot && state.kind === "denied") && (
        <button className="btn" style={{ height: 28, color: "var(--ink)" }} onClick={() => retrySource(source, true)}>
          {state.kind === "noRoot" ? t("ลองอีกครั้ง", "Try again") : t("อ่านด้วย sudo", "Read with sudo")}
        </button>
      )}
      {canRetry && (
        <button className="btn" style={{ height: 28, color: "var(--ink)" }} onClick={() => retrySource(source, source.isRoot)}>
          {t("ลองอีกครั้ง", "Try again")}
        </button>
      )}
      {state.kind === "signIn" && (
        <button className="btn" style={{ height: 28, color: "var(--ink)" }} onClick={() => signInForSource(source)}>
          {t("เข้าสู่ระบบ", "Sign in")}
        </button>
      )}
    </p>
  );
}

function Password({ source, question, isAgain }: { source: LogSource; question: string; isAgain: boolean }) {
  const t = useText();
  const [password, setPassword] = useState("");
  const where = source.place.kind === "pods" ? "" : serverName(source.place.serverId);
  const send = (event: FormEvent) => {
    event.preventDefault();
    void answerSource(source, password);
  };
  return (
    <form className="rask sign" onSubmit={send}>
      <h2>{t(`ใส่รหัสเพื่ออ่าน ${placeText(source.place)} ด้วย sudo บน ${where}`, `Enter the password to read ${placeText(source.place)} with sudo on ${where}`)}</h2>
      {isAgain && (
        <p className="err" role="alert">
          {t("รหัสก่อนหน้านี้ไม่ผ่าน ลองอีกครั้ง", "The last password was not accepted. Try again.")}
        </p>
      )}
      <label className="fld" style={{ maxWidth: 460 }}>
        <span className="mono" style={{ fontSize: 12.5, fontWeight: 400, overflowWrap: "anywhere" }}>{question}</span>
        <input className="inp mono" type="password" autoFocus autoComplete="off" value={password} onChange={(event) => setPassword(event.target.value)} />
      </label>
      <p className="mut">{t("ใช้รหัสนี้กับแหล่งอื่นบนเครื่องเดียวกันด้วย และลืมเมื่อออกจากหน้านี้", "Also used for other sources on this server, and forgotten when you leave this page.")}</p>
      <div className="row">
        <button className="btn pri" disabled={!password}>
          {t("อ่าน", "Read")}
        </button>
        <button type="button" className="btn" onClick={() => void answerSource(source, null)}>
          {t("ยกเลิก", "Cancel")}
        </button>
      </div>
    </form>
  );
}

/* Search and time */

function Tools({ page }: { page: LogPage | null }) {
  const t = useText();
  const { text, level, minutes, until } = useStore((state) => state.logs);
  const top = Math.max(1, ...(page?.bins.map(({ lines }) => lines) ?? []));
  const width = page ? (page.to - page.from) / page.bins.length : 0;
  return (
    <>
      <div className="row" style={{ flexWrap: "wrap" }}>
        <label className="lgq grow">
          <Search size={15} />
          <input
            className="inp"
            placeholder={t("ค้นทุกแหล่งพร้อมกัน เช่น checkout -429 หรือ /5\\d\\d/", "Search every source, such as checkout -429 or /5\\d\\d/")}
            aria-label={t("ค้นใน log", "Search the logs")}
            spellCheck={false}
            maxLength={500}
            value={text}
            onChange={(event) => changeSearch({ text: event.target.value })}
          />
          {text && (
            <IconButton label={t("ล้างคำค้น", "Clear search")} onClick={() => changeSearch({ text: "" })}>
              <X size={14} />
            </IconButton>
          )}
        </label>
        <Segments<LogLevel>
          label={t("ระดับ", "Level")}
          value={level}
          options={[
            ["normal", t("ทุกระดับ", "All")],
            ["warning", t("เตือนขึ้นไป", "Warnings up")],
            ["error", t("ผิดพลาด", "Errors")],
          ]}
          onChange={(level) => changeSearch({ level })}
        />
        <select className="inp" style={{ width: 150 }} aria-label={t("ย้อนไป", "Go back")} value={minutes} onChange={(event) => changeMinutes(Number(event.target.value))}>
          <option value={10}>{t("10 นาทีล่าสุด", "Last 10 minutes")}</option>
          <option value={60}>{t("1 ชั่วโมงล่าสุด", "Last hour")}</option>
          <option value={1440}>{t("24 ชั่วโมงล่าสุด", "Last 24 hours")}</option>
        </select>
        {until === null ? (
          <button className="btn" onClick={pauseLogs}>
            <Pause size={15} />
            {t("หยุดดู", "Pause")}
          </button>
        ) : (
          <button className="btn pri" onClick={goLive}>
            <Play size={15} />
            {t("ดูสดต่อ", "Go live")}
          </button>
        )}
      </div>
      {page?.isBadPattern && <p className="y">{t("รูปแบบระหว่าง / / ยังไม่สมบูรณ์ จึงแสดงทุกบรรทัด", "The pattern between / / is not complete, so every line is shown")}</p>}
      {page && (
        <div>
          <div className="lgb" role="group" aria-label={t("จำนวนบรรทัดตามเวลา กดเพื่อไปที่ช่วงนั้น", "Lines over time. Press a bar to go there")}>
            {page.bins.map(({ lines, errors, first }, index) => {
              const at = clock(page.from + index * width);
              const label = t(`${at} ${lines} บรรทัด ผิดพลาด ${errors}`, `${at}, ${lines} lines, ${errors} errors`);
              return (
                <button key={index} tabIndex={-1} title={label} aria-label={label} onClick={() => first !== null && openLine(first, true)}>
                  <i style={{ height: `${(lines / top) * 100}%` }}>
                    <u style={{ height: lines ? `${(errors / lines) * 100}%` : 0 }} />
                  </i>
                </button>
              );
            })}
          </div>
          <div className="row mut mono" style={{ fontSize: 12 }}>
            <span>{clock(page.from)}</span>
            <span className="grow" />
            <span>
              {t(
                `${page.total.toLocaleString()} บรรทัด ผิดพลาด ${page.errors.toLocaleString()}`,
                `${page.total.toLocaleString()} ${page.total === 1 ? "line" : "lines"}, ${page.errors.toLocaleString()} ${page.errors === 1 ? "error" : "errors"}`,
              )}
            </span>
            <span className="grow" />
            <span>{clock(page.to)}</span>
          </div>
        </div>
      )}
    </>
  );
}

/* The lines */

function Lines({ page }: { page: LogPage }) {
  const t = useText();
  const { text, until, open, around, colors, limit } = useStore((state) => state.logs);
  const list = useRef<HTMLDivElement>(null);
  const isLive = until === null;
  const marks = useMemo(() => searchMarks(text), [text]);
  const sources = new Map(page.sources.map((source) => [source.id, source]));
  // As wide as the longest name on screen, so that a line of a log takes one line here too.
  const widest = page.lines.reduce((most, { sourceId, origin }) => {
    const place = sources.get(sourceId)?.place;
    return place ? Math.max(most, `${sourceName(place)} ${originText(place, origin)}`.length) : most;
  }, 0);
  const last = page.lines.at(-1)?.id;
  useLayoutEffect(() => {
    const box = list.current;
    if (box && isLive) box.scrollTop = box.scrollHeight;
  }, [isLive, last, page.lines.length]);
  const first = page.lines[0]?.id;
  useLayoutEffect(() => {
    if (around !== null) list.current?.querySelector(`[data-line="${around}"]`)?.scrollIntoView({ block: "center" });
  }, [around, first]);
  const onKeyDown = ({ key }: KeyboardEvent) => {
    if (isLive && ["ArrowUp", "PageUp", "Home"].includes(key)) pauseLogs();
  };
  const isStarting = page.sources.some(({ state }) => state.kind === "connecting");
  return (
    <>
      <div
        ref={list}
        className="lgl mono"
        style={{ "--n": `${widest + 1}ch` } as React.CSSProperties}
        tabIndex={0}
        role="log"
        aria-live="off"
        aria-label="Log"
        onWheel={({ deltaY }) => deltaY < 0 && isLive && pauseLogs()}
        onTouchMove={() => isLive && pauseLogs()}
        onKeyDown={onKeyDown}
      >
        {page.earlier > 0 &&
          (limit < MOST_LINES ? (
            <button className="lnk" style={{ padding: "4px 0 8px" }} onClick={showEarlier}>
              {t(`แสดงก่อนหน้านี้ อีก ${page.earlier.toLocaleString()} บรรทัด`, `Show earlier, ${page.earlier.toLocaleString()} more`)}
            </button>
          ) : (
            <p className="mut" style={{ padding: "4px 0 8px" }}>
              {t(
                `มีอีก ${page.earlier.toLocaleString()} บรรทัดก่อนหน้า กดแท่งเวลาด้านบนเพื่อไปช่วงนั้น หรือค้นให้แคบลง`,
                `${page.earlier.toLocaleString()} more before these. Press a bar above to go there, or narrow the search.`,
              )}
            </p>
          ))}
        {page.lines.map((line) => {
          const source = sources.get(line.sourceId);
          return source && <Row key={line.id} line={line} place={source.place} color={colors[placeKey(source.place)] ?? ""} marks={marks} isOpen={open === line.id} />;
        })}
        {page.later > 0 && (
          <button className="lnk" style={{ padding: "8px 0 4px" }} onClick={goLive}>
            {t(`มีอีก ${page.later.toLocaleString()} บรรทัดหลังจากนี้ กดเพื่อไปท้ายสุด`, `${page.later.toLocaleString()} more after these. Press to go to the newest.`)}
          </button>
        )}
        {page.lines.length === 0 && (
          <p className="mut" style={{ padding: "14px 6px" }}>
            {isStarting ? t("กำลังอ่าน", "Reading") : t("ไม่มีบรรทัดที่ตรงกัน บรรทัดใหม่ที่ตรงจะขึ้นที่นี่เอง", "No line matches. New ones that do will show up here.")}
          </p>
        )}
      </div>
      <div className="lgf row">
        {isLive ? (
          <span className="row">
            <i className="led ready" />
            {t("กำลังดูสด เลื่อนขึ้นเพื่อหยุด", "Live. Scroll up to pause")}
          </span>
        ) : (
          <>
            <span className="row">
              <i className="led" />
              {t("หยุดอยู่", "Paused")}
            </span>
            {page.held > 0 && (
              <button className="lnk" onClick={goLive}>
                <b>{t(`มาใหม่ ${page.held.toLocaleString()} บรรทัด`, `${page.held.toLocaleString()} new ${page.held === 1 ? "line" : "lines"}`)}</b>
              </button>
            )}
          </>
        )}
        <span className="grow" />
        <button className="btn ghost" style={{ height: 28 }} disabled={!page.total} onClick={() => void exportLogs()}>
          <ArrowDown size={15} />
          {t("บันทึกที่เห็นเป็นไฟล์", "Save what is shown to a file")}
        </button>
      </div>
    </>
  );
}

const LOOKS: Record<LogLevel, string> = { normal: "", warning: "w", error: "e" };

const Row = memo(
  function Row({ line, place, color, marks, isOpen }: { line: LogLine; place: LogPlace; color: string; marks: RegExp | null; isOpen: boolean }) {
    const t = useText();
    const { id, at, level, origin, text } = line;
    const name = sourceName(place);
    const [start, end] = splitOrigin(originText(place, origin));
    return (
      <div className={`lgr ${LOOKS[level]} ${isOpen ? "on" : ""}`} data-line={id} style={{ "--s": color } as React.CSSProperties}>
        <button className="lgt" aria-expanded={isOpen} title={`${new Date(at).toLocaleString("en-GB")}\n${name} ${start}${end}`} onClick={() => openLine(isOpen ? null : id)}>
          <i />
          <span className="mut">{clock(at)}</span>
          <span className="lgn">
            <b>{name}</b>
            <span className="mut">{start}</span>
            <span className="mut">{end}</span>
          </span>
        </button>
        <span className="lgm">
          {logParts(text, marks).map((part, index) =>
            part.look === "request" ? (
              <button
                key={index}
                className="rq"
                title={t("ดูเฉพาะคำขอนี้จากทุกแหล่ง", "Show only this request, from every source")}
                onClick={() => changeSearch({ text: requestId(part.text) })}
              >
                {part.text}
              </button>
            ) : (
              <span key={index} className={part.look}>
                {part.text}
              </span>
            ),
          )}
        </span>
        {isOpen && <Near line={line} place={place} name={name} />}
      </div>
    );
  },
  (before, after) =>
    before.line.id === after.line.id && before.color === after.color && before.marks === after.marks && before.isOpen === after.isOpen,
);

function Near({ line, place, name }: { line: LogLine; place: LogPlace; name: string }) {
  const t = useText();
  const near = useStore((state) => state.logs.near);
  const lines = near.length ? near : [line];
  const copy = () =>
    void writeText(lines.map(({ at, text }) => `${clock(at)} ${text}`).join("\n")).then(
      () => say(tr("คัดลอกบรรทัดชุดนี้แล้ว", "Copied these lines")),
      () => say(tr("คัดลอกไม่ได้", "Could not copy")),
    );
  const where = `${name} ${line.origin ?? placeText(place)}`;
  return (
    <div className="lgc">
      <span className="mut">{t(`บรรทัดรอบๆ ใน ${where}`, `Lines around it in ${where}`)}</span>
      <div>
        {lines.map(({ id, at, text }) => (
          <div key={id} className={`ln ${id === line.id ? "me" : ""}`}>
            <span className="mut">{clock(at)}</span> {text}
          </div>
        ))}
      </div>
      <div className="row">
        <button className="btn" style={{ height: 28 }} onClick={copy}>
          <Copy size={14} />
          {t("คัดลอกช่วงนี้", "Copy these lines")}
        </button>
        {place.kind !== "pods" && (
          <button className="btn" style={{ height: 28 }} onClick={() => openServer(place.serverId)}>
            <SquareTerminal size={14} />
            {t(`เทอร์มินัลบน ${name}`, `Terminal on ${name}`)}
          </button>
        )}
      </div>
    </div>
  );
}
