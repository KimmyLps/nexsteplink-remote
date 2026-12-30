// What a release asks for on the way: who does the work, and the questions that commands ask.
import { Trash2 } from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import type { LoginQuestion } from "../ipc/bindings/LoginQuestion";
import type { ReleaseRun } from "../ipc/bindings/ReleaseRun";
import type { RunAs } from "../ipc/bindings/RunAs";
import type { SavedLoginView } from "../ipc/bindings/SavedLoginView";
import type { SwitchWith } from "../ipc/bindings/SwitchWith";
import { ipc } from "../ipc/client";
import { attempt } from "../state/errors";
import { answerRelease } from "../state/release";
import { serverName } from "../state/sessions";
import { say, tr, useStore, useText } from "../state/store";
import { IconButton } from "./parts";

/* Questions during a run */

function loginTitle({ login, serverId }: LoginQuestion): string {
  const server = serverName(serverId);
  switch (login.kind) {
    case "account":
      return tr(`ใส่รหัสเพื่อทำงานเป็น ${login.user} บน ${server}`, `Enter the password to work as ${login.user} on ${server}`);
    case "registry":
      return tr(`เข้าสู่ระบบ ${login.registry}`, `Sign in to ${login.registry}`);
    case "code":
      return tr("git ขอให้เข้าสู่ระบบ", "git asks you to sign in");
    case "command":
      return tr("คำสั่งนี้รอคำตอบจากคุณ", "This command waits for your answer");
  }
}

export function LoginBox({ run, question }: { run: ReleaseRun; question: LoginQuestion }) {
  const t = useText();
  const vaultAvailable = useStore((state) => state.vaultAvailable);
  const [answer, setAnswer] = useState("");
  const [remember, setRemember] = useState(false);
  const { login, text, isSecret, isAgain } = question;
  const title = loginTitle(question);
  const box = useRef<HTMLFormElement>(null);
  useEffect(() => {
    box.current?.scrollIntoView({ block: "nearest" });
  }, []);
  const send = (event: FormEvent) => {
    event.preventDefault();
    void answerRelease(run, answer, remember && vaultAvailable);
  };
  return (
    <form ref={box} className="rask sign" aria-label={title} onSubmit={send}>
      <h2>{title}</h2>
      {isAgain && (
        <p className="err" role="alert">
          {t("คำตอบก่อนหน้านี้ไม่ผ่าน ลองอีกครั้ง", "The last answer was not accepted. Try again.")}
        </p>
      )}
      <label className="fld" style={{ maxWidth: 460 }}>
        <span className="mono" style={{ fontSize: 12.5, fontWeight: 400, overflowWrap: "anywhere" }}>{text}</span>
        <input
          className="inp mono"
          type={isSecret ? "password" : "text"}
          autoFocus
          autoComplete="off"
          spellCheck={false}
          value={answer}
          onChange={(event) => setAnswer(event.target.value)}
        />
      </label>
      {login.kind === "account" && (
        <p className="mut">{t("ใช้รหัสนี้ไปจนจบรอบนี้ ไม่ถามซ้ำทุกขั้น", "Used until this release ends, so you are not asked at every step.")}</p>
      )}
      {login.kind === "registry" && (
        <p className="mut">
          {t(
            "docker ในเครื่อง build จะจำการเข้าสู่ระบบนี้ไว้เอง เหมือนตอนพิมพ์ docker login",
            "Docker on the build machine remembers this sign-in by itself, as it does after docker login.",
          )}
        </p>
      )}
      {vaultAvailable && (
        <label className="row">
          <input type="checkbox" checked={remember} onChange={(event) => setRemember(event.target.checked)} />
          <span>{t("จำคำตอบนี้ไว้ในที่เก็บรหัสของระบบ รอบหน้าไม่ต้องถาม", "Save this answer in the system keychain and do not ask next time")}</span>
        </label>
      )}
      <div className="row">
        <button className="btn pri">{t("ตอบแล้วทำต่อ", "Answer and carry on")}</button>
        <button type="button" className="btn" onClick={() => void answerRelease(run, null)}>
          {t("ไม่ตอบ", "Do not answer")}
        </button>
      </div>
    </form>
  );
}

/** For a question that doesn't look like one. */
export function TypeAnswer({ run }: { run: ReleaseRun }) {
  const t = useText();
  const [isOpen, setOpen] = useState(false);
  const [isShown, setShown] = useState(false);
  const [answer, setAnswer] = useState("");
  if (!isOpen) {
    return (
      <div>
        <button className="lnk mut" onClick={() => setOpen(true)}>
          {t("คำสั่งรอให้พิมพ์อะไรอยู่ใช่ไหม", "Is the command waiting for you to type?")}
        </button>
      </div>
    );
  }
  const send = (event: FormEvent) => {
    event.preventDefault();
    setAnswer("");
    void answerRelease(run, answer);
  };
  return (
    <form className="row" style={{ paddingTop: 6, flexWrap: "wrap" }} onSubmit={send}>
      <input
        className="inp mono"
        style={{ width: 260 }}
        type={isShown ? "text" : "password"}
        autoFocus
        autoComplete="off"
        spellCheck={false}
        aria-label={t("ข้อความที่จะส่งให้คำสั่ง", "Text to send to the command")}
        value={answer}
        onChange={(event) => setAnswer(event.target.value)}
      />
      <label className="row">
        <input type="checkbox" checked={isShown} onChange={(event) => setShown(event.target.checked)} />
        <span>{t("แสดงที่พิมพ์", "Show what I type")}</span>
      </label>
      <button className="btn">{t("ส่ง", "Send")}</button>
      <button type="button" className="btn" onClick={() => setOpen(false)}>
        {t("ปิด", "Close")}
      </button>
    </form>
  );
}

/** Asks for the password of the account that does the work, outside a run. */
export function PasswordForm({ label, onPassword }: { label: string; onPassword: (password: string) => void }) {
  const t = useText();
  const [password, setPassword] = useState("");
  const send = (event: FormEvent) => {
    event.preventDefault();
    onPassword(password);
  };
  return (
    <form className="row" style={{ alignItems: "flex-end", flexWrap: "wrap" }} onSubmit={send}>
      <label className="fld">
        {label}
        <input className="inp mono" type="password" autoFocus autoComplete="off" value={password} onChange={(event) => setPassword(event.target.value)} />
      </label>
      <button className="btn pri" disabled={!password}>
        {t("ใช้รหัสนี้", "Use this password")}
      </button>
    </form>
  );
}

/* Setup */

const WAYS: SwitchWith[] = ["sudoSu", "sudo", "su"];
const COMMANDS: Record<SwitchWith, string> = { sudoSu: "sudo su", sudo: "sudo", su: "su" };

/** How the setup reads as a command. */
export function runAsText({ with: way, user }: RunAs): string {
  if (way === "sudo") return `sudo -u ${user}`;
  return user === "root" ? COMMANDS[way] : `${COMMANDS[way]} ${user}`;
}

export function RunAsFields({ runAs, onChange }: { runAs: RunAs | null; onChange: (runAs: RunAs | null) => void }) {
  const t = useText();
  return (
    <>
      <label className="fld">
        {t("ทำงานบนเครื่อง build ด้วย", "Work on the build machine as")}
        <select
          className="inp"
          value={runAs?.with ?? ""}
          onChange={({ target }) => {
            const way = WAYS.find((one) => one === target.value);
            onChange(way ? { with: way, user: runAs?.user ?? "root" } : null);
          }}
        >
          <option value="">{t("user ที่ใช้เชื่อมต่อ", "The user that connects")}</option>
          {WAYS.map((way) => (
            <option key={way} value={way}>
              {t(`user อื่น ผ่าน ${COMMANDS[way]}`, `Another user, through ${COMMANDS[way]}`)}
            </option>
          ))}
        </select>
      </label>
      {runAs && (
        <label className="fld">
          {t("ทำงานเป็น user", "User that does the work")}
          <input
            className="inp mono"
            placeholder="root"
            maxLength={32}
            spellCheck={false}
            value={runAs.user}
            onChange={(event) => onChange({ ...runAs, user: event.target.value })}
          />
        </label>
      )}
    </>
  );
}

/** The answers in the keychain for one server, so that they can be taken out again. */
/** Rust writes `sudoSu root` for a change of account, `login HOST` for a registry, and otherwise the command. */
function askerName(asker: string): string {
  const [first, rest] = asker.split(" ", 2);
  if (first === "login") return `docker login ${rest}`;
  if (first === "sudoSu") return `sudo su ${rest}`;
  return asker;
}

export function SavedLogins({ serverId }: { serverId: string }) {
  const t = useText();
  const [logins, setLogins] = useState<SavedLoginView[]>([]);
  useEffect(() => {
    let isCurrent = true;
    ipc.listReleaseLogins().then(
      (all) => isCurrent && setLogins(all),
      () => {},
    );
    return () => {
      isCurrent = false;
    };
  }, []);
  const own = logins.filter((login) => login.serverId === serverId);
  if (!own.length) return null;
  const forget = (id: string) =>
    void attempt(async () => {
      await ipc.forgetReleaseLogin(id);
      setLogins((all) => all.filter((login) => login.id !== id));
      say(tr("ลืมคำตอบนี้แล้ว รอบหน้าจะถามใหม่", "Forgotten. You will be asked next time."));
    });
  return (
    <div className="col" style={{ gap: 4 }}>
      <h2>{t(`คำตอบที่จำไว้ของ ${serverName(serverId)}`, `Saved answers for ${serverName(serverId)}`)}</h2>
      {own.map(({ id, asker, question }) => (
        <div key={id} className="row">
          <span className="mono cut" style={{ fontSize: 12.5 }}>{askerName(asker)}</span>
          <span className="mono cut mut" style={{ fontSize: 12.5 }}>{question}</span>
          <IconButton label={t(`ลืมคำตอบของ ${question}`, `Forget the answer to ${question}`)} onClick={() => forget(id)}>
            <Trash2 size={15} />
          </IconButton>
        </div>
      ))}
    </div>
  );
}
