import { History, Lock, X } from "lucide-react";
import { useDeferredValue, useEffect, useMemo, useRef, useState, type KeyboardEvent, type UIEvent } from "react";
import { aroundChanges, colorLine, countChanges, diffLines, type DiffLine } from "../lib/diff";
import { ENVIRONMENTS } from "../lib/format";
import { baseName } from "../lib/paths";
import { attempt, errorText } from "../state/errors";
import {
  askReload,
  askSave,
  checkNginx,
  dismissNginx,
  dropChanges,
  isUnsaved,
  readEdit,
  saveEdit,
  setMode,
  setText,
  showVersion,
  stopAsking,
  takeTheirs,
  takeVersion,
} from "../state/edits";
import { connect } from "../state/sessions";
import { environmentOf, tr, useStore, useText, type Edit, type Pane } from "../state/store";
import { ipc } from "../ipc/client";
import { ConnectPanel } from "./ConnectPanel";
import { IconButton, Led, Segments, useServer } from "./parts";

const DROPPED = ["closed", "idle"];

/** One file of a server: what is being edited, what that changes, and what was there before. */
export function EditView({ pane, edit }: { pane: Pane; edit: Edit }) {
  const t = useText();
  const server = useServer(pane.serverId);
  const environment = useStore((state) => environmentOf(state, pane.serverId));
  const { tape, name } = ENVIRONMENTS[environment];
  const { file, mode } = edit;
  const isReady = pane.status === "ready";
  const isDirty = isUnsaved(edit);
  const deferred = useDeferredValue(edit.text);
  const changes = useMemo(() => diffLines(edit.base, deferred), [edit.base, deferred]);
  const { added, removed } = useMemo(() => countChanges(changes), [changes]);
  const changed = Math.max(added, removed);
  const save = (event: KeyboardEvent) => {
    if (!(event.ctrlKey || event.metaKey) || event.altKey || event.code !== "KeyS") return;
    event.preventDefault();
    askSave(pane.id);
  };
  const versions = file?.versions.length ?? 0;
  const isOnScreen = file !== null && (isReady || DROPPED.includes(pane.status));
  return (
    <section className="work edv" aria-label={edit.path} onKeyDown={save}>
      {edit.nginx && isReady && <NginxStrip pane={pane} edit={edit} nginx={edit.nginx} />}
      <div className={`pane foc fep ${tape}`}>
        <div className="ph">
          <div className="nm">
            <Led status={pane.status} />
            {server?.name}
            <span style={{ fontWeight: 500 }}>{name}</span>
          </div>
          <span className="mono grow cut" style={{ fontSize: 12.5 }} title={edit.path}>
            {edit.path}
          </span>
        </div>
        {!isOnScreen && !isReady && <ConnectPanel pane={pane} />}
        {!file && isReady && <Opening pane={pane} edit={edit} />}
        {isOnScreen && (
          <>
            <div className="fbar">
              <Segments
                label={t("มุมมอง", "View")}
                value={mode}
                options={[
                  ["edit", t("แก้ไข", "Edit")],
                  ["changes", t("ส่วนที่เปลี่ยน", "Changes")],
                  ["versions", `${t("เวอร์ชันเดิม", "Earlier versions")} ${versions || ""}`.trim()],
                ]}
                onChange={(next) => setMode(pane.id, next)}
              />
              <span className={`${isDirty ? "y" : "mut"} cut`}>
                {isDirty
                  ? t(`ยังไม่บันทึก แก้ไป ${changed} บรรทัด`, `Not saved, ${changed} ${changed === 1 ? "line" : "lines"} changed`)
                  : t("ตรงกับบนเซิร์ฟเวอร์", "Same as on the server")}
              </span>
              <span className="grow" />
              {file.needsRoot && (
                <span className="mut cut row hide-m">
                  <Lock size={13} />
                  {t("ไฟล์ของ root บันทึกด้วย sudo", "Owned by root, saved with sudo")}
                </span>
              )}
              {isDirty && (
                <button className="btn ghost" disabled={edit.isBusy} onClick={() => dropChanges(pane.id)}>
                  {t("ทิ้งที่แก้", "Drop changes")}
                </button>
              )}
              <button
                className="btn pri"
                title="Ctrl+S"
                disabled={!isDirty || !isReady || edit.isBusy || edit.asking !== null || edit.moved !== null}
                onClick={() => askSave(pane.id)}
              >
                {edit.isBusy && edit.asking === null ? t("กำลังบันทึก", "Saving") : t("บันทึก", "Save")}
              </button>
            </div>
            {mode === "edit" && <Editor pane={pane} edit={edit} changes={changes} />}
            {mode === "changes" && <Changes pane={pane} edit={edit} changes={changes} server={server?.name ?? ""} username={server?.username ?? ""} />}
            {mode === "versions" && <Versions pane={pane} edit={edit} username={server?.username ?? ""} />}
            {!isReady && (
              <div className="foot row" style={{ flexDirection: "row", flexWrap: "wrap" }}>
                <p className="grow" style={{ minWidth: 180 }}>
                  {t("การเชื่อมต่อหลุด สิ่งที่แก้ไว้ยังอยู่ครบ", "Connection lost. Your changes are still here.")}
                </p>
                <button className="btn pri" onClick={() => void connect(pane.id)}>
                  {t("เชื่อมต่อใหม่", "Reconnect")}
                </button>
              </div>
            )}
          </>
        )}
      </div>
    </section>
  );
}

function Opening({ pane, edit }: { pane: Pane; edit: Edit }) {
  const t = useText();
  const server = useServer(pane.serverId);
  const name = baseName(edit.path);
  if (edit.isBusy && !edit.asRoot) return <p className="mut" style={{ padding: 18 }}>{t(`กำลังเปิด ${name}`, `Opening ${name}`)}</p>;
  return (
    <div className="conn">
      <div className="connin" style={{ gap: 14 }}>
        <h2>{edit.asRoot ? t("ไฟล์นี้อ่านได้เฉพาะ root", "Only root may read this file") : t(`เปิด ${name} ไม่ได้`, `${name} couldn't be opened`)}</h2>
        {edit.asRoot ? (
          <PasswordForm
            username={server?.username ?? ""}
            isBusy={edit.isBusy}
            error={edit.error && errorText(edit.error)}
            action={t("เปิดด้วย sudo", "Open with sudo")}
            onSubmit={(password) => void readEdit(pane.id, password)}
          />
        ) : (
          <>
            <p className="err" role="alert">{edit.error && errorText(edit.error)}</p>
            <div>
              <button className="btn pri" onClick={() => void readEdit(pane.id)}>{t("ลองอีกครั้ง", "Try again")}</button>
            </div>
          </>
        )}
      </div>
    </div>
  );
}

function PasswordForm(props: {
  username: string;
  action: string;
  isBusy: boolean;
  error: string | null;
  /** Nothing is asked of an account that is root. */
  hasField?: boolean;
  /** For an answer that must not be given by a key pressed once too often. */
  isCareful?: boolean;
  onSubmit: (password: string | null) => void;
  onStop?: () => void;
}) {
  const t = useText();
  const [password, setPassword] = useState("");
  const { hasField = true } = props;
  return (
    <form
      className="col"
      style={{ gap: 12 }}
      onSubmit={(event) => {
        event.preventDefault();
        if (props.isBusy) return;
        props.onSubmit(password || null);
        setPassword("");
      }}
    >
      {hasField && (
        <label className="fld" style={{ maxWidth: 340 }}>
          <span>{t(`รหัสผ่านของ ${props.username} สำหรับ sudo`, `Password of ${props.username} for sudo`)}</span>
          <input
            className="inp mono"
            type="password"
            autoComplete="off"
            autoFocus={!props.isCareful}
            value={password}
            onChange={(event) => setPassword(event.target.value)}
          />
        </label>
      )}
      {props.error && <p className="err" role="alert">{props.error}</p>}
      <div className="row">
        <button className="btn pri" type="submit" autoFocus={!hasField && !props.isCareful} disabled={props.isBusy}>
          {props.isBusy ? t("รอเซิร์ฟเวอร์", "Waiting for the server") : props.action}
        </button>
        {props.onStop && (
          <button className="btn" type="button" disabled={props.isBusy} onClick={props.onStop}>
            {t("กลับไปแก้", "Back to editing")}
          </button>
        )}
      </div>
    </form>
  );
}

const EXTRA_LINES = 12;

/**
 * The text area is what the user types in, and scrolls by itself. Its own text is invisible: the coloured lines
 * below it show the same, and only those on screen are drawn, so that long files stay quick.
 */
function Editor({ pane, edit, changes }: { pane: Pane; edit: Edit; changes: DiffLine[] }) {
  const area = useRef<HTMLTextAreaElement>(null);
  const fontSize = useStore((state) => state.settings.terminal.fontSize);
  const lineHeight = Math.round(fontSize * 1.6);
  const [view, setView] = useState({ top: 0, left: 0, height: 800 });
  const lines = useMemo(() => edit.text.split("\n"), [edit.text]);
  const touched = useMemo(() => new Set(changes.flatMap(({ kind, now }) => (kind === "added" ? now! : []))), [changes]);
  const wrong = edit.nginx?.state === "wrong" && isSameFile(edit, edit.nginx.check?.file) ? (edit.nginx.check?.line ?? null) : null;
  useEffect(() => {
    const field = area.current!;
    field.focus({ preventScroll: true });
    const watch = new ResizeObserver(() => setView((now) => ({ ...now, height: field.clientHeight })));
    watch.observe(field);
    return () => watch.disconnect();
  }, []);
  useEffect(() => {
    if (wrong) area.current!.scrollTop = Math.max(0, (wrong - 4) * lineHeight);
  }, [wrong, lineHeight]);
  const first = Math.max(0, Math.floor(view.top / lineHeight) - EXTRA_LINES);
  const shown = lines.slice(first, first + Math.ceil(view.height / lineHeight) + 2 * EXTRA_LINES);
  const digits = String(lines.length).length;
  const indent = (event: KeyboardEvent<HTMLTextAreaElement>) => {
    const isTab = event.key === "Tab";
    // Enter also confirms what an input method is composing.
    if ((!isTab && event.key !== "Enter") || event.nativeEvent.isComposing) return;
    if (event.shiftKey || event.ctrlKey || event.altKey || event.metaKey) return;
    event.preventDefault();
    const { value, selectionStart } = event.currentTarget;
    const line = value.slice(value.lastIndexOf("\n", selectionStart - 1) + 1, selectionStart);
    const step = /\.(ya?ml|jsx?|tsx?|json)$/.test(edit.path) ? "  " : "    ";
    const spaces = isTab ? step : `\n${/^[ \t]*/.exec(line)![0]}`;
    // Keeps Ctrl+Z working, which setting the value would not.
    if (!document.execCommand("insertText", false, spaces)) {
      const field = event.currentTarget;
      field.setRangeText(spaces, field.selectionStart, field.selectionEnd, "end");
      setText(pane.id, field.value);
    }
  };
  const scrolled = (event: UIEvent<HTMLTextAreaElement>) => {
    const { scrollTop: top, scrollLeft: left, clientHeight: height } = event.currentTarget;
    setView({ top, left, height });
  };
  return (
    <div className="fed mono" style={{ fontSize, lineHeight: `${lineHeight}px` }}>
      <div className="fgu" aria-hidden="true" style={{ width: `calc(${digits}ch + 31px)` }}>
        <div style={{ transform: `translateY(${first * lineHeight - view.top}px)` }}>
          {shown.map((_, index) => {
            const number = first + index + 1;
            const mark = number === wrong ? " er" : touched.has(number) ? " ch" : "";
            return (
              <div key={number} className={`fgn${mark}`} style={{ height: lineHeight }}>
                {number}
              </div>
            );
          })}
        </div>
      </div>
      <div className="fin">
        <div className="fvw" aria-hidden="true" style={{ transform: `translate(${-view.left}px, ${first * lineHeight - view.top}px)` }}>
          {shown.map((line, index) => (
            <div key={first + index} style={{ height: lineHeight }}>
              <ColoredLine text={line} />
            </div>
          ))}
        </div>
        <textarea
          ref={area}
          className="fta mono"
          value={edit.text}
          wrap="off"
          spellCheck={false}
          autoCapitalize="off"
          autoCorrect="off"
          aria-label={edit.path}
          onChange={(event) => setText(pane.id, event.target.value)}
          onKeyDown={indent}
          onScroll={scrolled}
        />
      </div>
    </div>
  );
}

function ColoredLine({ text }: { text: string }) {
  return colorLine(text).map(([color, part], index) => (
    <span key={index} className={color || undefined}>
      {part}
    </span>
  ));
}

/** nginx names the file it read, which may be a link to the one that is open. */
function isSameFile(edit: Edit, file: string | null | undefined): boolean {
  return file === edit.path || file === edit.file?.realPath || (!!file && baseName(file) === baseName(edit.path));
}

function countText({ added, removed }: { added: number; removed: number }): string {
  return tr(`เพิ่ม ${added} ลบ ${removed} บรรทัด`, `${added} added, ${removed} removed`);
}

/** More lines than anyone reads, and more than the page can draw at once. */
const MAX_DIFF = 2000;

function DiffBox({ lines }: { lines: DiffLine[] }) {
  const t = useText();
  const shown = useMemo(() => aroundChanges(lines), [lines]);
  const signs = { same: "", added: "+", removed: "-" };
  const looks = { same: "", added: " add", removed: " del" };
  return (
    <div className="fdl mono">
      {shown.slice(0, MAX_DIFF).map((line, index) =>
        typeof line === "number" ? (
          <div key={index} className="dfl gap">
            <span />
            <span />
            <span />
            <span className="d">{t(`อีก ${line} บรรทัดเหมือนเดิม`, `${line} unchanged ${line === 1 ? "line" : "lines"}`)}</span>
          </div>
        ) : (
          <div key={index} className={`dfl${looks[line.kind]}`}>
            <span className="dg">{line.old}</span>
            <span className="dg">{line.now}</span>
            <span className="ds">{signs[line.kind]}</span>
            <span className="dft">
              <ColoredLine text={line.text} />
            </span>
          </div>
        ),
      )}
      {shown.length > MAX_DIFF && (
        <p className="mut" style={{ padding: "6px 12px" }}>
          {t(`ยังมีอีก ${shown.length - MAX_DIFF} บรรทัดที่ไม่ได้แสดง`, `${shown.length - MAX_DIFF} more lines are not shown`)}
        </p>
      )}
    </div>
  );
}

function Changes({ pane, edit, changes, server, username }: { pane: Pane; edit: Edit; changes: DiffLine[]; server: string; username: string }) {
  const t = useText();
  const environment = useStore((state) => environmentOf(state, pane.serverId));
  const { moved, text } = edit;
  const theirs = moved?.text ?? null;
  const lines = useMemo(() => (theirs === null ? changes : diffLines(theirs, text)), [theirs, text, changes]);
  const isSame = lines.every(({ kind }) => kind === "same");
  const count = countText(countChanges(lines));
  const name = baseName(edit.path);
  const isProduction = environment === "production";
  const needsRoot = edit.file?.needsRoot ?? false;
  const form = (action: string) => (
    <PasswordForm
      username={username}
      hasField={needsRoot}
      isCareful={moved !== null}
      isBusy={edit.isBusy}
      error={edit.error && errorText(edit.error)}
      action={action}
      onSubmit={(password) => void saveEdit(pane.id, password)}
      onStop={moved ? undefined : () => stopAsking(pane.id)}
    />
  );
  return (
    <div className="fdf">
      {moved && (
        <div className="rask fmv" role="alert">
          <h2>{t("มีคนแก้ไฟล์นี้บนเซิร์ฟเวอร์ หลังจากที่คุณเปิดไว้", "Someone changed this file on the server after you opened it")}</h2>
          <p>
            {t(
              "ยังไม่ได้บันทึกอะไรลงไป ดูส่วนที่ต่างด้านล่างก่อน บรรทัดสีแดงที่มีเครื่องหมาย - คือของบนเซิร์ฟเวอร์ที่จะหายไปถ้าบันทึกทับ",
              "Nothing has been saved yet. Look at the difference below first. Lines with a minus are on the server now and go away if you save over them.",
            )}
          </p>
          <div>
            <button className="btn pri" disabled={edit.isBusy} onClick={() => takeTheirs(pane.id)}>
              {t("เปิดของที่อยู่บนเซิร์ฟเวอร์", "Open what is on the server")}
            </button>
          </div>
          {form(t("บันทึกทับด้วยของฉัน", "Save mine over it"))}
        </div>
      )}
      {edit.asking === "save" && !moved && (
        <div className={`rask ${isProduction ? "prod" : "sign"}`} role="alertdialog" aria-label={t("บันทึก", "Save")} style={{ maxWidth: "none" }}>
          <h2>
            {t(`บันทึกทับ ${name} บน ${server}`, `Save over ${name} on ${server}`)}
            {isProduction && t(" ซึ่งเป็น Production", ", a Production server")}
          </h2>
          <p>{t(`${count} ของเดิมจะเก็บไว้ให้ย้อนกลับได้`, `${count}. The old one is kept so you can go back.`)}</p>
          {form(t("บันทึก", "Save"))}
        </div>
      )}
      {isSame ? (
        <p className="mut">{t("ยังไม่ได้แก้อะไร", "Nothing changed yet")}</p>
      ) : (
        <>
          <div className="row">
            <h2 className="grow">
              {moved
                ? t("บนเซิร์ฟเวอร์ตอนนี้ เทียบกับของคุณ", "On the server now, against yours")
                : t("บนเซิร์ฟเวอร์ เทียบกับที่แก้", "On the server, against your edit")}
            </h2>
            <span className="mut">{count}</span>
          </div>
          <DiffBox lines={lines} />
        </>
      )}
    </div>
  );
}

function Versions({ pane, edit, username }: { pane: Pane; edit: Edit; username: string }) {
  const t = useText();
  const language = useStore((state) => state.settings.appearance.language);
  const { version } = edit;
  const old = version?.text ?? null;
  const lines = useMemo(() => (old === null ? [] : diffLines(old, edit.text)), [old, edit.text]);
  const time = (at: number) => new Date(at).toLocaleString(language === "th" ? "th-TH" : "en-GB", { dateStyle: "medium", timeStyle: "short" });
  const versions = edit.file?.versions ?? [];
  return (
    <div className="fdf">
      {!versions.length && (
        <p className="mut">
          {t("ยังไม่มีเวอร์ชันเดิม จะเริ่มเก็บตั้งแต่ครั้งแรกที่บันทึกจากโปรแกรมนี้", "No earlier versions yet. They are kept from the first time you save here.")}
        </p>
      )}
      {edit.error && <p className="err" role="alert">{errorText(edit.error)}</p>}
      <div className="col" style={{ gap: 2 }}>
        {versions.map((at) => (
          <button
            key={at}
            className={`it ${version?.at === at ? "on" : ""}`}
            style={{ padding: "9px 12px" }}
            aria-pressed={version?.at === at}
            disabled={pane.status !== "ready"}
            onClick={() => void showVersion(pane.id, at)}
          >
            <History size={15} />
            <b style={{ fontWeight: 600 }}>{time(at)}</b>
            <span className="mut">{t(`ถูกแทนที่โดย ${username}`, `replaced by ${username}`)}</span>
          </button>
        ))}
      </div>
      {version && old !== null && (
        <>
          <div className="row" style={{ flexWrap: "wrap" }}>
            <h2 className="grow">{t(`${time(version.at)} เทียบกับที่เปิดอยู่`, `${time(version.at)}, against what is open`)}</h2>
            <button className="btn pri" disabled={old === edit.text} onClick={() => takeVersion(pane.id, old)}>
              {t("เอาเวอร์ชันนี้กลับมา", "Bring this version back")}
            </button>
          </div>
          {old === edit.text ? <p className="mut">{t("เนื้อหาเหมือนกัน", "The contents are the same")}</p> : <DiffBox lines={lines} />}
        </>
      )}
    </div>
  );
}

function NginxStrip({ pane, edit, nginx }: { pane: Pane; edit: Edit; nginx: NonNullable<Edit["nginx"]> }) {
  const t = useText();
  const server = useServer(pane.serverId);
  const { state, check, error } = nginx;
  const needsPassword = error?.code === "SUDO_PASSWORD_NEEDED" || error?.code === "SUDO_PASSWORD_WRONG";
  const leds = { saved: "ask", checking: "busy", fine: "ready", wrong: "fail", reloading: "busy" };
  const isHere = isSameFile(edit, check?.file);
  const place = check?.line ? (isHere ? t(`บรรทัด ${check.line}`, `Line ${check.line}`) : `${check.file}:${check.line}`) : "";
  const texts = {
    saved: t("บันทึกแล้ว แต่ nginx ยังใช้ค่าเดิมอยู่", "Saved, but nginx still uses the old settings"),
    checking: t("กำลังตรวจ nginx -t", "Checking with nginx -t"),
    fine: t("ตรวจแล้วไม่มีข้อผิดพลาด", "No mistakes found"),
    wrong: t(
      `${place} ผิดรูปแบบ nginx ยังทำงานด้วยค่าเดิม`.trim(),
      `${place || "The settings"}: not valid. nginx keeps running with the old settings.`,
    ),
    reloading: t("กำลัง reload nginx", "Reloading nginx"),
  };
  const last = edit.file?.versions[0];
  const sessionId = pane.sessionId;
  const bringBack = () =>
    void attempt(async () => {
      if (!sessionId || last === undefined) return;
      setText(pane.id, await ipc.readVersion(sessionId, edit.path, last));
      setMode(pane.id, "changes");
    });
  const act = (password: string | null) => (state === "fine" ? askReload(pane.id, password) : void checkNginx(pane.id, password));
  return (
    <div className="bstrip ngx" role="status">
      <i className={`led ${leds[state]}`} />
      <div className="grow col" style={{ gap: 2, minWidth: 220 }}>
        <span>{texts[state]}</span>
        {check?.problem && <span className="mono mut" style={{ fontSize: 12.5, overflowWrap: "anywhere" }}>{check.problem}</span>}
        {error && !needsPassword && <span className="err">{errorText(error)}</span>}
      </div>
      {needsPassword ? (
        <PasswordForm
          username={server?.username ?? ""}
          isBusy={false}
          error={error.code === "SUDO_PASSWORD_WRONG" ? t("รหัสไม่ถูกต้อง", "Wrong password") : null}
          action={state === "fine" ? t("reload nginx", "Reload nginx") : t("ตรวจด้วย nginx -t", "Check with nginx -t")}
          onSubmit={act}
        />
      ) : (
        <>
          {state === "saved" && (
            <button className="btn" onClick={() => act(null)}>{t("ตรวจด้วย nginx -t", "Check with nginx -t")}</button>
          )}
          {state === "fine" && (
            <button className="btn pri" onClick={() => act(null)}>{t("reload nginx", "Reload nginx")}</button>
          )}
          {state === "wrong" && last !== undefined && isHere && (
            <button className="btn" onClick={bringBack}>{t("เอาเวอร์ชันก่อนหน้ากลับมา", "Bring the earlier version back")}</button>
          )}
        </>
      )}
      <IconButton label={t("ปิดแถบนี้", "Dismiss")} onClick={() => dismissNginx(pane.id)}>
        <X size={14} />
      </IconButton>
    </div>
  );
}
