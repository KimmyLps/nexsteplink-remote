import { useState } from "react";
import { asAppError } from "../ipc/client";
import { saveOnConnect } from "../state/automation";
import { attempt, errorText } from "../state/errors";
import { serverName } from "../state/sessions";
import { environmentOf, get, say, useStore, useText } from "../state/store";
import { fillVariables } from "../lib/snippets";
import { splitCommand } from "../terminal/shell";
import { CloseButton, closeOverlays, Modal, Tape } from "./parts";

const PASSWORD = /pass(word|wd)?\s*=|sshpass|--password|-p['"]?\S+@/i;

function commandsIn(text: string): string[] {
  return text
    .split("\n")
    .map((line) => line.trim())
    .filter(Boolean);
}

export function OnConnectDialog({ serverId }: { serverId: string }) {
  const t = useText();
  const environment = useStore((state) => environmentOf(state, serverId));
  const snippets = useStore((state) => state.snippets);
  const [before] = useState(() => get().onConnect[serverId] ?? { serverId, commands: [], afterReconnect: true, inSplits: true });
  const [text, setText] = useState(before.commands.join("\n"));
  const [afterReconnect, setAfterReconnect] = useState(before.commands.length ? before.afterReconnect : true);
  const [inSplits, setInSplits] = useState(before.commands.length ? before.inSplits : true);
  const [error, setError] = useState<string | null>(null);
  const commands = commandsIn(text);
  const name = serverName(serverId);
  const risky = commands.filter((command) => splitCommand(command).some(({ kind }) => kind === "danger")).join(", ");
  const title = t(`เมื่อเชื่อมต่อ ${name}`, `When connecting to ${name}`);

  const change = (text: string) => {
    setText(text);
    setError(null);
  };
  const add = (id: string) => {
    const snippet = snippets.find((snippet) => snippet.id === id);
    if (!snippet) return;
    const command = fillVariables(snippet.commandText, get().snippetValues);
    change(text.trim() ? `${text.trimEnd()}\n${command}` : command);
  };
  const save = async () => {
    try {
      await saveOnConnect({ serverId, commands, afterReconnect, inSplits });
      closeOverlays();
      say(
        commands.length
          ? t(`บันทึกแล้ว จะรันครั้งถัดไปที่เชื่อมต่อ ${name}`, `Saved. Runs next time you connect to ${name}`)
          : t(`${name} จะไม่รันคำสั่งเองแล้ว`, `${name} no longer runs commands by itself`),
        () => void attempt(() => saveOnConnect(before)),
      );
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    }
  };
  return (
    <Modal label={title}>
      <div className="col" style={{ overflow: "auto", padding: "22px 24px", gap: 15 }}>
        <div className="row">
          <h1 className="cut">{title}</h1>
          <Tape environment={environment} />
          <span className="grow" />
          <CloseButton />
        </div>
        <label className="fld">
          <span>{t("คำสั่งที่ให้รันเอง บรรทัดละหนึ่งคำสั่ง", "Commands to run by themselves, one per line")}</span>
          <textarea
            className="mono"
            style={{ lineHeight: 1.6 }}
            data-autofocus
            spellCheck={false}
            placeholder="cd /var/www/shop"
            rows={Math.max(4, Math.min(9, text.split("\n").length + 1))}
            value={text}
            onChange={(event) => change(event.target.value)}
          />
        </label>
        {snippets.length > 0 && (
          <select
            className="inp"
            style={{ width: 260 }}
            value=""
            onChange={(event) => add(event.target.value)}
            aria-label={t("เพิ่มจากคำสั่งที่บันทึก", "Add from snippets")}
          >
            <option value="">{t("เพิ่มจากคำสั่งที่บันทึก", "Add from snippets")}</option>
            {snippets.map((snippet) => (
              <option key={snippet.id} value={snippet.id}>{snippet.name}</option>
            ))}
          </select>
        )}
        {risky && (
          <div className="warn" role="alert">
            <span className="grow">
              {environment === "production"
                ? t(
                    `${risky} จะรันบน Production ทุกครั้งที่เชื่อมต่อ โดยไม่ถามก่อน`,
                    `${risky} will run on Production on every connection, without asking`,
                  )
                : t(`${risky} จะรันทุกครั้งที่เชื่อมต่อ โดยไม่ถามก่อน`, `${risky} will run on every connection, without asking`)}
            </span>
          </div>
        )}
        {commands.some((command) => PASSWORD.test(command)) && (
          <p className="err" role="alert">
            {t(
              "ดูเหมือนมีรหัสผ่านในคำสั่ง คำสั่งเหล่านี้ไม่ได้เก็บแบบเข้ารหัส และจะเห็นในเทอร์มินัล",
              "This looks like it contains a password. These commands are not stored encrypted and show in the terminal.",
            )}
          </p>
        )}
        <div className="col" style={{ gap: 7 }}>
          <label className="row">
            <input type="checkbox" checked={afterReconnect} onChange={(event) => setAfterReconnect(event.target.checked)} />
            <span>{t("รันอีกครั้งเมื่อเชื่อมต่อใหม่หลังสายหลุด", "Run again after reconnecting")}</span>
          </label>
          <label className="row">
            <input type="checkbox" checked={inSplits} onChange={(event) => setInSplits(event.target.checked)} />
            <span>{t("รันในทุกช่องเมื่อแบ่งจอ", "Run in every pane when splitting")}</span>
          </label>
        </div>
        <p className="mut">
          {t(
            "โปรแกรมรอให้คำสั่งก่อนหน้าจบก่อน คุณเห็นทุกคำสั่งในเทอร์มินัลและกดหยุดได้",
            "Each command waits for the one before it. You see them all in the terminal and can stop them.",
          )}
        </p>
        {error && (
          <p className="err" role="alert">
            {error}
          </p>
        )}
        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button className="btn" onClick={closeOverlays}>
            {t("ยกเลิก", "Cancel")}
          </button>
          <button className="btn pri" onClick={() => void save()}>
            {t("บันทึก", "Save")}
          </button>
        </div>
      </div>
    </Modal>
  );
}
