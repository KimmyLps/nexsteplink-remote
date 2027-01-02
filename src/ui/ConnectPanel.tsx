import { useId, useMemo, useState, type FormEvent } from "react";
import type { ErrorDetails } from "../ipc/bindings/ErrorDetails";
import { ENVIRONMENTS } from "../lib/format";
import { errorText } from "../state/errors";
import { answerPrompt, cancelConnect, closePane, connect, trustAndConnect } from "../state/sessions";
import { get, set, tr, useStore, useText, type Pane } from "../state/store";
import { wayTo } from "../lib/jumps";
import { vpnTo } from "../lib/vpns";
import { isAskedInPane, vpnAwaited, vpnLook, vpnOf } from "../state/vpns";
import { baseName } from "../lib/paths";
import { Hops, type HopState } from "./Route";
import { VpnAsk } from "./VpnAsk";

/** `name` is given when there is more than one machine it could be about. */
function heading(pane: Pane, name?: string, next?: string): string {
  switch (pane.status) {
    case "connecting":
      return name ? tr(`กำลังเชื่อมต่อ ${name}`, `Connecting to ${name}`) : tr("กำลังเชื่อมต่อ", "Connecting");
    case "unknownHost":
      return name
        ? tr(`ยังไม่รู้จัก ${name}`, `You have not met ${name} yet`)
        : tr("ยังไม่รู้จักเซิร์ฟเวอร์นี้", "You have not met this server yet");
    case "changedHost":
      return name
        ? tr(`หยุดเชื่อมต่อ เพราะตัวตนของ ${name} เปลี่ยนไป`, `Stopped. The identity of ${name} has changed`)
        : tr("หยุดเชื่อมต่อ เพราะตัวตนของเซิร์ฟเวอร์เปลี่ยนไป", "Stopped. This server's identity has changed");
    case "revokedHost":
      return name
        ? tr(`คุณยกเลิกคีย์ของ ${name} ไว้`, `You revoked the key of ${name}`)
        : tr("คุณยกเลิกคีย์ของเซิร์ฟเวอร์นี้ไว้", "You revoked this server's key");
    case "credential":
      if (pane.credential === "passphrase") {
        return name ? tr(`ปลดล็อกคีย์ SSH สำหรับ ${name}`, `Unlock your SSH key for ${name}`) : tr("ปลดล็อกคีย์ SSH", "Unlock your SSH key");
      }
      return name ? tr(`ใส่รหัสผ่านของ ${name}`, `Enter the password for ${name}`) : tr("ใส่รหัสผ่าน", "Enter your password");
    case "prompt":
      if (name) return tr(`${name} ขอข้อมูลเพิ่ม`, `${name} is asking for more`);
      return pane.prompt?.title || tr("เซิร์ฟเวอร์ขอข้อมูลเพิ่ม", "The server is asking for more");
    case "failed":
      if (name && next) return tr(`${name} ไม่ยอมส่งต่อไปที่ ${next}`, `${name} refused to pass the connection on to ${next}`);
      if (name && pane.error?.code === "SSH_TIMEOUT") return tr(`${name} ไม่ตอบภายในเวลาที่กำหนด`, `${name} did not answer in time`);
      if (name && pane.error?.code === "SSH_UNREACHABLE") return tr(`ไปไม่ถึง ${name}`, `Couldn't reach ${name}`);
      return pane.error ? errorText(pane.error) : tr("เชื่อมต่อไม่สำเร็จ", "Couldn't connect");
    default:
      return tr("ยังไม่ได้เชื่อมต่อ", "Not connected");
  }
}

/** The steps of a connection, with how long each took. */
function Track({ pane }: { pane: Pane }) {
  const t = useText();
  const stages = [
    t("หาเครื่อง", "Find host"),
    t("เชื่อมต่อ", "Connect"),
    t("ตรวจตัวตน", "Verify"),
    t("เข้าสู่ระบบ", "Sign in"),
    t("พร้อมใช้", "Ready"),
  ];
  const waiting = ["unknownHost", "credential", "prompt"].includes(pane.status);
  const failed = ["changedHost", "revokedHost", "failed"].includes(pane.status);
  const current = waiting ? "st" : failed ? "bd" : "nw";
  return (
    <ol className="trk">
      {stages.map((name, index) => {
        const time = pane.stageTimes[index];
        const isCurrent = index === pane.stage && pane.status !== "idle";
        return (
          <li
            key={name}
            className={time !== undefined ? "dn" : isCurrent ? current : ""}
            aria-current={isCurrent ? "step" : undefined}
          >
            {name}
            <br />
            {time === undefined ? "\u00a0" : `${time} ms`}
          </li>
        );
      })}
    </ol>
  );
}

/** The machines from this computer to the server, and which of them the connection is about now. */
function useWay(pane: Pane) {
  const servers = useStore((state) => state.servers);
  const way = useMemo(() => wayTo(servers, pane.serverId), [servers, pane.serverId]);
  const reached = Math.max(0, way.findIndex((server) => server.id === pane.hop));
  const refused = pane.error?.code === "SSH_JUMP_REFUSED" && reached > 0;
  const isIdle = pane.status === "idle";
  // The one that refused to pass the connection on has the problem, not the one behind it.
  const at = isIdle ? way.length - 1 : refused ? reached - 1 : reached;
  return { way, at, server: way[at], via: way[at - 1], next: refused ? way[reached] : undefined, isLong: way.length > 1 };
}

function hopState(pane: Pane, index: number, at: number): HopState {
  if (pane.status === "idle" || index > at) return "waiting";
  if (index < at) return "done";
  if (["unknownHost", "credential", "prompt"].includes(pane.status)) return "asking";
  return ["changedHost", "revokedHost", "failed"].includes(pane.status) ? "failed" : "working";
}

/** The VPN between this computer and the first machine, and whether the connection is still there. */
function useVpn(pane: Pane) {
  const vpn = useStore((state) => vpnOf(state, vpnTo(state.servers, pane.serverId)));
  const awaited = useStore((state) => vpnAwaited(state, pane));
  const isAsking = useStore((state) => isAskedInPane(state, pane));
  const isOn = useStore((state) => vpn !== undefined && vpnLook(state, vpn.id) === "on");
  const stopped = pane.status === "failed" && vpn && pane.error?.vpnId === vpn.id ? pane.error : null;
  let state: HopState = "done";
  if (stopped) state = "failed";
  else if (isAsking) state = "asking";
  else if (awaited) state = "working";
  else if (pane.status === "idle" && !isOn) state = "waiting";
  return { vpn, state, stopped, isHere: awaited !== null || stopped !== null };
}

function Way({ pane }: { pane: Pane }) {
  const t = useText();
  const { way, at, next, isLong } = useWay(pane);
  const { vpn, state: vpnState, isHere } = useVpn(pane);
  if (!isLong && !vpn) return null;
  const texts: Record<HopState, string> = {
    planned: "",
    waiting: t("รอ", "Waiting"),
    working: t("กำลังเชื่อมต่อ", "Connecting"),
    asking: t("รอคุณ", "Needs you"),
    done: t("ผ่านแล้ว", "Passed"),
    failed: next ? t("ไม่ส่งต่อ", "Refused") : t("ไม่ผ่าน", "Stopped"),
  };
  const hops = way.map(({ id, name, environment }, index) => {
    const state = isHere ? "waiting" : hopState(pane, index, at);
    // A machine that refuses was reached; the cable that fails is the one out of it.
    let cable = state;
    if (next && index === at) cable = "done";
    else if (next && index === at + 1) cable = "failed";
    return { id, name, environment, state, text: texts[state], cable };
  });
  return <Hops hops={hops} vpn={vpn && { name: vpn.name, state: vpnState }} />;
}

export function ConnectPanel({ pane }: { pane: Pane }) {
  const t = useText();
  const { server, via, next, isLong } = useWay(pane);
  const details = pane.error?.details;
  const hostKey = details?.kind === "hostKey" ? details : null;
  const cancel = () => cancelConnect(pane.id);
  const { vpn, stopped, isHere } = useVpn(pane);
  const isDrawn = isLong || vpn !== undefined;
  if (vpn && isHere) {
    return (
      <div className="conn">
        <div className="connin">
          <Way pane={pane} />
          <VpnAsk vpnId={vpn.id} error={stopped} onCancel={cancel} onRetry={() => void connect(pane.id)} onEdit={cancel} />
        </div>
      </div>
    );
  }
  if (pane.status === "failed" && pane.error?.code === "VPN_GONE") return <VpnGone pane={pane} />;
  return (
    <div className="conn">
      <div className="connin">
        <Way pane={pane} />
        <div className={isDrawn && server && pane.status !== "idle" ? `cbox ${ENVIRONMENTS[server.environment].tape}` : "cplain"}>
          <div className="col" style={{ gap: 3 }}>
            <h2 style={{ fontSize: 18 }}>{heading(pane, isLong ? server?.name : undefined, next?.name)}</h2>
            <p className="mut">
              {server ? `${server.username}@${server.hostname}` : t("shell ของเครื่องคุณ", "your own shell")}
            </p>
          </div>
          {server && !next && <Track pane={pane} />}
          {pane.status === "idle" && (
            <div className="row">
              <button className="btn pri" onClick={() => void connect(pane.id)}>
                {t("เชื่อมต่อ", "Connect")}
              </button>
            </div>
          )}
          {pane.status === "connecting" && (
            <div className="row">
              <button className="btn" onClick={cancel}>
                {t("ยกเลิก", "Cancel")}
              </button>
            </div>
          )}
          {pane.status === "unknownHost" && hostKey && <UnknownHost pane={pane} hostKey={hostKey} />}
          {pane.status === "changedHost" && hostKey && (
            <div className="col" style={{ gap: 14 }}>
              <div className="two">
                <div className="col" style={{ gap: 6 }}>
                  <p className="mut">{t("ที่เคยเชื่อถือ", "Trusted before")}</p>
                  {hostKey.trustedFingerprints.map((fingerprint) => (
                    <div key={fingerprint} className="fp mono">{fingerprint}</div>
                  ))}
                </div>
                <div className="col" style={{ gap: 6 }}>
                  <p className="err">{t("ที่ได้รับตอนนี้", "Received now")}</p>
                  <div className="fp mono" style={{ borderColor: "var(--err)" }}>
                    <b>{hostKey.fingerprint}</b>
                  </div>
                </div>
              </div>
              <p>
                {t(
                  "อาจเป็นเพราะเซิร์ฟเวอร์ถูกติดตั้งใหม่ หรือมีคนดักกลางทาง ยังไม่มีการส่งรหัสผ่านหรือคีย์ของคุณออกไป ถามผู้ดูแลก่อน แล้วค่อยยกเลิกคีย์เดิม",
                  "The server may have been reinstalled, or someone may be intercepting the connection. Your password and keys have not been sent. Check with the admin before you revoke the old key.",
                )}
              </p>
              <Stopped pane={pane} />
            </div>
          )}
          {pane.status === "revokedHost" && (
            <div className="col" style={{ gap: 14 }}>
              <p>
                {t(
                  "ยังไม่มีการส่งรหัสผ่านหรือคีย์ของคุณออกไป ถ้าผู้ดูแลเปลี่ยนคีย์ของเซิร์ฟเวอร์แล้ว ให้ลองเชื่อมต่ออีกครั้ง ถ้ายกเลิกผิดเครื่อง ให้ลบออกจากรายการคีย์ก่อน",
                  "Your password and keys have not been sent. If the admin has replaced the server's key, try again. If you revoked it by mistake, remove it from the key list first.",
                )}
              </p>
              <Stopped pane={pane} />
            </div>
          )}
          {pane.status === "credential" && <CredentialForm key={`${pane.hop} ${pane.error?.message}`} pane={pane} />}
          {pane.status === "prompt" && pane.prompt && <PromptForm key={pane.prompt.promptId} pane={pane} />}
          {pane.status === "failed" && <Failed pane={pane} />}
          {via && ["unknownHost", "credential", "prompt"].includes(pane.status) && (
            <p className="mut">
              {t(
                `${via.name} แค่ส่งต่อข้อมูลที่เข้ารหัสแล้ว จึงอ่านรหัสหรือคำสั่งของคุณไม่ได้`,
                `${via.name} only passes on encrypted data, so it cannot read your password or commands.`,
              )}
            </p>
          )}
        </div>
      </div>
    </div>
  );
}

/** Its address may be a different machine without the VPN, so the app never goes there directly by itself. */
function VpnGone({ pane }: { pane: Pane }) {
  const t = useText();
  const { way } = useWay(pane);
  const first = way[0];
  return (
    <div className="conn">
      <div className="connin">
        <div className="cplain">
          <h2 style={{ fontSize: 18 }}>{t("VPN ที่เครื่องนี้ใช้ถูกลบไปแล้ว", "The VPN this server used is gone")}</h2>
          <p>
            {t(
              "เลือก VPN ใหม่ หรือเลือกไม่ใช้ VPN ก่อนเชื่อมต่อ โปรแกรมไม่ต่อตรงให้เอง เพราะที่อยู่เดียวกันอาจเป็นคนละเครื่อง",
              "Pick another VPN, or none, before you connect. The app does not connect directly by itself, because the same address may be a different machine.",
            )}
          </p>
          <div className="row">
            <button className="btn pri" onClick={() => first && set({ dialog: { kind: "server", server: first } })}>
              {t("เลือก VPN", "Pick a VPN")}
            </button>
            <button className="btn" onClick={() => void connect(pane.id)}>{t("ลองอีกครั้ง", "Try again")}</button>
            <button className="btn" onClick={() => closePane(pane.id)}>{t("ปิด", "Close")}</button>
          </div>
        </div>
      </div>
    </div>
  );
}

function Stopped({ pane }: { pane: Pane }) {
  const t = useText();
  return (
    <div className="row" style={{ flexWrap: "wrap" }}>
      <button className="btn pri" onClick={() => cancelConnect(pane.id)}>
        {t("ปิดการเชื่อมต่อนี้", "Stay disconnected")}
      </button>
      <button className="btn" onClick={() => void connect(pane.id)}>
        {t("ลองอีกครั้ง", "Try again")}
      </button>
      <button className="btn" onClick={() => set({ screen: "credentials" })}>
        {t("ดูคีย์ที่เชื่อถือ", "Review trusted keys")}
      </button>
    </div>
  );
}

function UnknownHost({ pane, hostKey }: { pane: Pane; hostKey: Extract<ErrorDetails, { kind: "hostKey" }> }) {
  const t = useText();
  const [typed, setTyped] = useState("");
  const given = typed.trim().replace(/^SHA256:/i, "").replace(/=+$/, "");
  const same = given === hostKey.fingerprint.replace(/^SHA256:/, "");
  let comparison = "";
  if (same) comparison = t("ตรงกัน", "They match");
  else if (given.length >= 43) comparison = t("ไม่ตรงกัน อย่าเพิ่งเชื่อมต่อ", "They do not match. Do not connect.");
  else if (given) {
    comparison = t(
      "ยังไม่ครบ ลายนิ้วมือยาว 43 ตัวอักษร",
      "Not complete yet. A fingerprint has 43 characters.",
    );
  }
  return (
    <div className="col" style={{ gap: 14 }}>
      <div className="col" style={{ gap: 6 }}>
        <p className="mut">
          {t(`ลายนิ้วมือของเซิร์ฟเวอร์นี้ (${hostKey.algorithm})`, `This server's fingerprint (${hostKey.algorithm})`)}
        </p>
        <div className="fp mono">{hostKey.fingerprint}</div>
      </div>
      <p>
        {t(
          "เทียบลายนิ้วมือนี้กับค่าที่ผู้ดูแลเซิร์ฟเวอร์ให้ไว้ ถ้าตรงกัน Nex Remote จะจำไว้และตรวจทุกครั้งที่เชื่อมต่อ",
          "Compare this fingerprint with the one your server admin gave you. If it matches, Nex Remote remembers it and checks it on every connection.",
        )}
      </p>
      <label className="fld">
        <span>
          {t(
            "วางลายนิ้วมือที่ได้รับมาเพื่อเทียบให้อัตโนมัติ (ไม่บังคับ)",
            "Paste the fingerprint you were given to compare it (optional)",
          )}
        </span>
        <input
          className="inp mono"
          placeholder="SHA256:"
          spellCheck={false}
          value={typed}
          onChange={(event) => setTyped(event.target.value)}
        />
      </label>
      {comparison && (
        <p className={same ? "ok" : "err"} role="status">
          {comparison}
        </p>
      )}
      <div className="row" style={{ flexWrap: "wrap" }}>
        <button className="btn pri" disabled={!!given && !same} onClick={() => void trustAndConnect(pane.id)}>
          {t("เชื่อถือและเชื่อมต่อ", "Trust and connect")}
        </button>
        <button className="btn" onClick={() => cancelConnect(pane.id)}>
          {t("ยกเลิก", "Cancel")}
        </button>
      </div>
    </div>
  );
}

function CredentialForm({ pane }: { pane: Pane }) {
  const t = useText();
  const { server } = useWay(pane);
  const vaultAvailable = useStore((state) => state.vaultAvailable);
  const [secret, setSecret] = useState("");
  const [remember, setRemember] = useState(() => get().settings.security.rememberCredentials);
  const isPassphrase = pane.credential === "passphrase";
  // The first request for a secret isn't a mistake; a refused one is.
  const refused = pane.error?.code === "SSH_AUTH_FAILED" || pane.error?.message.includes("doesn't unlock");
  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (secret) void connect(pane.id, secret, remember && vaultAvailable);
  };
  const keyName = server?.identityPath ? baseName(server.identityPath) : "";
  return (
    <form className="col" style={{ gap: 14 }} onSubmit={submit}>
      <label className="fld">
        <span>
          {isPassphrase
            ? t(`รหัสล็อกของคีย์ ${keyName}`, `Passphrase for key ${keyName}`)
            : t(`รหัสผ่านของ ${server?.username}`, `Password for ${server?.username}`)}
        </span>
        <input
          className="inp"
          type="password"
          autoComplete="off"
          autoFocus
          value={secret}
          onChange={(event) => setSecret(event.target.value)}
        />
      </label>
      {refused && (
        <p className="err" role="alert">
          {isPassphrase
            ? t("รหัสนี้เปิดคีย์ไม่ได้ ลองอีกครั้ง", "This passphrase doesn't unlock the key. Try again.")
            : t("เซิร์ฟเวอร์ไม่รับรหัสผ่านนี้ ลองอีกครั้ง", "The server didn't accept this password. Try again.")}
        </p>
      )}
      {isPassphrase && (
        <p className="mut">
          {t(
            "ใช้เปิดคีย์บนเครื่องนี้เท่านั้น ไม่ถูกส่งไปที่เซิร์ฟเวอร์",
            "Opens the key on this computer only. It is never sent to the server.",
          )}
        </p>
      )}
      {vaultAvailable ? (
        <label className="row">
          <input type="checkbox" checked={remember} onChange={(event) => setRemember(event.target.checked)} />
          <span>{t("เก็บไว้ในที่เก็บรหัสของระบบ", "Save in the system keychain")}</span>
        </label>
      ) : (
        <div className="box col" style={{ gap: 2, borderColor: "var(--c-y)" }}>
          <h2>{t("จะไม่บันทึกรหัสนี้", "This will not be saved")}</h2>
          <p className="mut">
            {t(
              "ที่เก็บรหัสของระบบใช้ไม่ได้ตอนนี้ Nex Remote จึงถามทุกครั้งแทนการเก็บไว้แบบไม่ปลอดภัย",
              "The system keychain is unavailable, so Nex Remote asks each time instead of storing it unsafely.",
            )}
          </p>
        </div>
      )}
      <div className="row">
        <button className="btn pri" disabled={!secret}>
          {isPassphrase ? t("ปลดล็อกและเชื่อมต่อ", "Unlock and connect") : t("เข้าสู่ระบบ", "Sign in")}
        </button>
        <button type="button" className="btn" onClick={() => cancelConnect(pane.id)}>
          {t("ยกเลิก", "Cancel")}
        </button>
      </div>
    </form>
  );
}

/** Questions the server asks while signing in, such as a one-time code. */
function PromptForm({ pane }: { pane: Pane }) {
  const t = useText();
  const id = useId();
  const { fields = [], instructions } = pane.prompt ?? {};
  const [answers, setAnswers] = useState(() => fields.map(() => ""));
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void answerPrompt(pane.id, answers);
  };
  return (
    <form className="col" style={{ gap: 14 }} onSubmit={submit}>
      {instructions && <p style={{ whiteSpace: "pre-wrap" }}>{instructions}</p>}
      {fields.map((field, index) => {
        // Servers hide one-time codes too, but they are easier to type when visible.
        const isCode = /code|otp|token|verification/i.test(field.label) && !/pass/i.test(field.label);
        return (
          <label key={index} className="fld" htmlFor={`${id}-${index}`}>
            <span>{field.label}</span>
            <input
              id={`${id}-${index}`}
              className="inp"
              type={field.echo || isCode ? "text" : "password"}
              autoComplete="off"
              spellCheck={false}
              autoFocus={index === 0}
              value={answers[index]}
              onChange={(event) => setAnswers(answers.map((old, i) => (i === index ? event.target.value : old)))}
            />
          </label>
        );
      })}
      <p className="mut">
        {t("คำถามนี้มาจากเซิร์ฟเวอร์ และคำตอบจะไม่ถูกบันทึก", "This question comes from the server. Your answer is not saved.")}
      </p>
      <div className="row">
        <button className="btn pri">{t("เข้าสู่ระบบ", "Sign in")}</button>
        <button type="button" className="btn" onClick={() => cancelConnect(pane.id)}>
          {t("ยกเลิก", "Cancel")}
        </button>
      </div>
    </form>
  );
}

function Failed({ pane }: { pane: Pane }) {
  const t = useText();
  const { way, server, via, next } = useWay(pane);
  const { vpn } = useVpn(pane);
  // What the app can change about a refusal is how the server itself is reached.
  const edited = next ? way.at(-1) : server;
  const code = pane.error?.code;
  const unreachable = code === "SSH_TIMEOUT" || code === "SSH_UNREACHABLE" || code === "SSH_DNS_FAILED" || code === "VPN_NO_ROUTE";
  return (
    <div className="col" style={{ gap: 14 }}>
      {unreachable && via && server && (
        <p>
          {t(
            `เข้า ${via.name} ได้แล้ว ปัญหาอยู่ระหว่าง ${via.name} กับ ${server.name} ตรวจว่า ${server.name} เปิดอยู่ และ ${via.name} เข้าถึง ${server.hostname} พอร์ต ${server.port} ได้`,
            `You are signed in to ${via.name}. The problem is between ${via.name} and ${server.name}. Check that ${server.name} is on and that ${via.name} can reach ${server.hostname} on port ${server.port}.`,
          )}
        </p>
      )}
      {unreachable && !via && vpn && server && (
        <p>
          {t(
            `VPN ${vpn.name} เปิดอยู่แล้ว ปัญหาอยู่ระหว่าง gateway กับ ${server.name} ตรวจว่าเครื่องเปิดอยู่ และบัญชี VPN ของคุณมีสิทธิ์เข้าที่อยู่นี้`,
            `VPN ${vpn.name} is on. The problem is between its gateway and ${server.name}. Check that the server is on and that your VPN account may reach this address.`,
          )}
        </p>
      )}
      {unreachable && !via && !vpn && (
        <p>
          {t(
            `ตรวจว่าเครื่องเปิดอยู่ พอร์ต ${server?.port} ไม่ถูกไฟร์วอลล์ปิด และคุณอยู่ในเครือข่ายหรือ VPN ที่เข้าถึงได้`,
            `Check that the machine is on, port ${server?.port} is not blocked by a firewall, and you are on a network or VPN that can reach it.`,
          )}
        </p>
      )}
      {next && server && (
        <p>
          {t(
            `เข้า ${server.name} ได้แล้ว แต่ ${server.name} ตั้งค่าไม่ให้ส่งต่อไปเครื่องอื่น ให้ผู้ดูแลเปิด AllowTcpForwarding ใน sshd_config ของ ${server.name}`,
            `You are signed in to ${server.name}, but it is set not to pass connections on. Ask its admin to allow AllowTcpForwarding in the sshd_config on ${server.name}.`,
          )}
        </p>
      )}
      <div className="row" style={{ flexWrap: "wrap" }}>
        <button className="btn pri" onClick={() => void connect(pane.id)}>
          {t("ลองอีกครั้ง", "Try again")}
        </button>
        {edited && (
          <button className="btn" onClick={() => set({ dialog: { kind: "server", server: edited } })}>
            {t("แก้ไขเซิร์ฟเวอร์", "Edit server")}
          </button>
        )}
        <button className="btn" onClick={() => closePane(pane.id)}>
          {t("ปิด", "Close")}
        </button>
        <span className="mut mono" style={{ fontSize: 12 }}>{code}</span>
      </div>
    </div>
  );
}
