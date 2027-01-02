// Turning a VPN on, step by step: the same in a pane that waits for it and in a dialog.
import { writeText } from "@tauri-apps/plugin-clipboard-manager";
import { useState, type FormEvent, type ReactNode } from "react";
import type { AppError } from "../ipc/bindings/AppError";
import type { IkeSettings } from "../ipc/bindings/IkeSettings";
import type { VpnQuestion } from "../ipc/bindings/VpnQuestion";
import type { VpnView } from "../ipc/bindings/VpnView";
import { ipc } from "../ipc/client";
import { formatDate } from "../lib/format";
import { VPN_KINDS, VPN_STEPS } from "../lib/vpns";
import { waitingFor } from "../state/destinations";
import { attempt, errorText } from "../state/errors";
import { get, say, set, tr, useStore, useText } from "../state/store";
import { answerVpn, startVpn, stopVpn, vpnOf } from "../state/vpns";
import { closeOverlays, Modal } from "./parts";

const GAP = { gap: 14 };
/** Settings of the VPN that may be why. */
const FIXED_BY_EDITING = new Set(["VPN_KEY_MISSING", "VPN_SHARED_KEY", "VPN_PROPOSAL", "VPN_UNREACHABLE", "VPN_REFUSED", "VPN_CERTIFICATE", "VPN_CERTIFICATE_ISSUER", "VPN_CERTIFICATE_NAME", "VPN_FAILED"]);

function questionTitle(question: VpnQuestion, name: string): string {
  switch (question.kind) {
    case "certificate":
      return question.changed
        ? tr(`ใบรับรองของ gateway VPN ${name} เปลี่ยนไป`, `The gateway’s certificate for VPN ${name} has changed`)
        : tr("ยังไม่รู้จักใบรับรองของ gateway นี้", "You have not met this gateway’s certificate");
    case "password":
      return tr(`เข้าระบบ VPN ${name}`, `Sign in to VPN ${name}`);
    case "code":
      return tr(`ใส่รหัส OTP ของ VPN ${name}`, `Enter the code for VPN ${name}`);
    case "browser":
      return tr("เข้าระบบต่อในเบราว์เซอร์", "Finish signing in in your browser");
  }
}

function failTitle({ code }: AppError, name: string): string {
  switch (code) {
    case "VPN_NO_SSL":
      return tr("gateway นี้ไม่มี SSL VPN", "This gateway has no SSL VPN");
    case "VPN_UNREACHABLE":
      return tr(`gateway ของ VPN ${name} ไม่ตอบกลับ`, `The gateway for VPN ${name} does not answer`);
    case "VPN_CLIENT_REQUIRED":
      return tr(`VPN ${name} รับเฉพาะ FortiClient ที่องค์กรดูแล`, `VPN ${name} only lets in a FortiClient that the organisation manages`);
    case "VPN_SHARED_KEY":
      return tr(`pre-shared key ของ VPN ${name} ไม่ตรงกับ gateway`, `The pre-shared key for VPN ${name} does not match the gateway`);
    case "VPN_REFUSED":
      return tr(`gateway ของ VPN ${name} ไม่ให้เข้า`, `The gateway for VPN ${name} turned you away`);
    case "VPN_KEY_MISSING":
      return tr(`ต้องใส่ไฟล์หรือคีย์ของ VPN ${name} อีกครั้ง`, `VPN ${name} needs its file or key again`);
    case "VPN_EXPIRED":
      return tr(`VPN ${name} หมดเวลาเข้าระบบ`, `The ${name} VPN sign-in has expired`);
    case "VPN_SIGN_IN_NEEDED":
      return tr(`VPN ${name} ปิดอยู่`, `VPN ${name} is off`);
    default:
      return tr(`เปิด VPN ${name} ไม่สำเร็จ`, `VPN ${name} did not turn on`);
  }
}

/** A gateway that isn't set up for what it is asked just stays silent. */
function silentIpsec({ version, mode }: IkeSettings, port: number): string {
  const used = version === "v2" ? "IKEv2" : `IKEv1 ${mode === "main" ? "Main" : "Aggressive"}`;
  const other = version === "v2" ? "IKEv1" : "IKEv2";
  const odd = port !== 500;
  return tr(
    `gateway มักเงียบเมื่อการตั้งค่าไม่ตรงกัน VPN นี้ตั้งเป็น ${used} พอร์ต ${port} เทียบกับ FortiClient หรือถามผู้ดูแลว่าต้องเป็น ${other} หรือเปลี่ยน mode ไหม${odd ? " พอร์ตของ IPsec ปกติคือ 500" : ""} ถ้าตรงแล้ว ตรวจอินเทอร์เน็ต และดูว่าเครือข่ายนี้ไม่ปิดกั้น UDP ${port}${odd ? "" : " กับ 4500"}`,
    `A gateway often stays silent when the settings don’t match. This VPN uses ${used} on port ${port}. Compare with FortiClient or ask the admin whether it should be ${other} or another mode.${odd ? " IPsec normally uses port 500." : ""} If they match, check your internet connection and that this network doesn’t block UDP ${port}${odd ? "" : " and 4500"}.`,
  );
}

function failAdvice(error: AppError, { kind, port, gateway, ike }: VpnView): string {
  switch (error.code) {
    case "VPN_UNREACHABLE":
      return kind === "wireguard"
        ? tr(
            `WireGuard ไม่บอกสาเหตุเมื่อคีย์ไม่ถูกต้อง แค่ไม่ตอบกลับ ตรวจว่า UDP ${port} ไม่ถูกปิดกั้นในเครือข่ายนี้ และผู้ดูแลเพิ่มคีย์ของคุณแล้ว`,
            `WireGuard gives no reason for a wrong key. It just stays silent. Check that UDP ${port} is not blocked on this network and that the admin has added your key.`,
          )
        : ike
          ? silentIpsec(ike, port)
          : tr(
            `ตรวจอินเทอร์เน็ตของเครื่องนี้ และดูว่าพอร์ต ${port} ของ ${gateway} ถูกต้อง`,
            `Check this computer’s internet connection and that port ${port} on ${gateway} is right.`,
          );
    case "VPN_NO_SSL":
      return tr(
        "FortiGate รุ่นใหม่ตัด SSL VPN ออกแล้ว และใช้ IPsec แทน ขอ pre-shared key จากผู้ดูแล แล้วเปลี่ยนชนิดของ VPN นี้",
        "Newer FortiGate versions dropped SSL VPN and use IPsec instead. Ask the admin for a pre-shared key, then change this VPN’s type.",
      );
    case "VPN_CLIENT_REQUIRED":
      return tr(
        "องค์กรตั้งให้ตรวจเครื่องผ่าน FortiClient ก่อนเข้า โปรแกรมนี้ไม่ข้ามการตรวจนั้น ถามผู้ดูแลว่าอนุญาตโปรแกรมอื่นได้ไหม",
        "The organisation checks computers through FortiClient first, and this app does not get around that. Ask the admin whether another app may connect.",
      );
    case "VPN_SHARED_KEY":
      return tr("ใส่ pre-shared key ใหม่ในหน้าแก้ไข ตัวพิมพ์เล็กใหญ่ต้องตรงกันทุกตัว", "Enter the pre-shared key again on the edit page. Every letter’s case has to match.");
    case "VPN_PROPOSAL":
      return tr(
        "gateway กับโปรแกรมไม่มีวิธีเข้ารหัสที่ตรงกัน ตรวจรุ่นของ IKE, mode และ DH group กับผู้ดูแล",
        "The gateway and the app have no way to protect the data in common. Check the IKE version, mode and DH group with the admin.",
      );
    case "VPN_EXPIRED":
    case "VPN_SIGN_IN_NEEDED":
      return tr("เปิด VPN แล้วโปรแกรมจะเชื่อมต่อให้ต่อเอง", "Turn it on and the app connects by itself after that.");
    default:
      return errorText(error);
  }
}

interface Props {
  vpnId: string;
  /** Why it isn't on, for something that waited for it. */
  error?: AppError | null;
  onCancel: () => void;
  onRetry: () => void;
  /** Runs before leaving for the page where the VPN is changed. */
  onEdit?: () => void;
}

export function VpnAsk({ vpnId, error, onCancel, onRetry, onEdit }: Props) {
  const t = useText();
  const vpn = useStore((state) => vpnOf(state, vpnId));
  const state = useStore((state) => state.vpnStatuses[vpnId]?.state);
  const waiting = useStore((state) => waitingFor(state, vpnId).map(({ name }) => name).join(", "));
  if (!vpn) return null;
  const question = !error && state?.kind === "asking" ? state.question : null;
  const failure = error ?? (state?.kind === "failed" ? state.error : null);
  const isOff = failure?.code === "VPN_EXPIRED" || failure?.code === "VPN_SIGN_IN_NEEDED";
  const step = state && "step" in state ? VPN_STEPS.indexOf(state.step) : 0;
  const names = [t("หา gateway", "Find gateway"), t("ตรวจตัวตน", "Verify"), t("เข้าระบบ", "Sign in"), t("รับที่อยู่", "Get address"), t("พร้อมใช้", "Ready")];
  const current = question ? "st" : failure ? "bd" : "nw";
  let title = t(`กำลังเปิด VPN ${vpn.name}`, `Turning on VPN ${vpn.name}`);
  if (question) title = questionTitle(question, vpn.name);
  else if (failure) title = failTitle(failure, vpn.name);
  const edit = (kindTo?: "forti_ipsec") => {
    onEdit?.();
    set({ screen: "vpn", dialog: { kind: "vpn", vpn, kindTo } });
  };
  return (
    <div className={`cbox vbox ${question ? "asks" : failure ? "fails" : ""}`}>
      <div className="col" style={{ gap: 3 }}>
        <h2 style={{ fontSize: 18 }}>{title}</h2>
        <p className="mut">{`${VPN_KINDS[vpn.kind]}, ${vpn.gateway}:${vpn.port}`}</p>
        {waiting && <p className="wrap">{t(`${waiting} ต้องใช้ VPN นี้`, `${waiting} needs this VPN`)}</p>}
      </div>
      {!isOff && (
        <ol className="trk">
          {names.map((name, index) => (
            <li key={name} className={index < step ? "dn" : index === step ? current : ""} aria-current={index === step ? "step" : undefined}>
              {name}
            </li>
          ))}
        </ol>
      )}
      {!question && !failure && (
        <div className="row">
          <button className="btn" onClick={onCancel}>{t("ยกเลิก", "Cancel")}</button>
        </div>
      )}
      {question && <Question key={JSON.stringify(question)} vpn={vpn} question={question} onCancel={onCancel} />}
      {failure && (
        <div className="col" style={GAP}>
          <p>{failAdvice(failure, vpn)}</p>
          <div className="row" style={{ flexWrap: "wrap" }}>
            {failure.code === "VPN_NO_SSL" ? (
              <button className="btn pri" onClick={() => edit("forti_ipsec")}>{t("เปลี่ยนเป็น IPsec", "Change to IPsec")}</button>
            ) : failure.code === "VPN_KEY_MISSING" ? (
              <button className="btn pri" onClick={() => edit()}>{t("แก้ไข VPN", "Edit VPN")}</button>
            ) : (
              <button className="btn pri" data-autofocus onClick={onRetry}>{isOff ? t("เปิด VPN", "Turn on VPN") : t("ลองอีกครั้ง", "Try again")}</button>
            )}
            {failure.code !== "VPN_KEY_MISSING" && FIXED_BY_EDITING.has(failure.code) && (
              <button className="btn" onClick={() => edit()}>{t("แก้ไข VPN", "Edit VPN")}</button>
            )}
            <button className="btn" onClick={onCancel}>{t("ปิด", "Close")}</button>
            <span className="mut mono" style={{ fontSize: 12 }}>{failure.code}</span>
            {!isOff && <CopyNotes vpnId={vpn.id} />}
          </div>
        </div>
      )}
    </div>
  );
}

/** What to send to someone who can help, as the gateway itself seldom says why. */
function CopyNotes({ vpnId }: { vpnId: string }) {
  const t = useText();
  const copy = () =>
    void attempt(async () => {
      await writeText((await ipc.vpnNotes(vpnId)).join("\n"));
      say(tr("คัดลอกบันทึกการต่อแล้ว ไม่มีรหัสผ่าน ชื่อผู้ใช้ หรือที่อยู่ gateway", "Copied the connection log. It has no passwords, user names or gateway address."));
    });
  return (
    <button type="button" className="lnk" style={{ textDecoration: "underline" }} onClick={copy}>
      {t("คัดลอกบันทึกการต่อ", "Copy the connection log")}
    </button>
  );
}

function Question({ vpn, question, onCancel }: { vpn: VpnView; question: VpnQuestion; onCancel: () => void }) {
  const t = useText();
  const language = useStore((state) => state.settings.appearance.language);
  const cancel = (
    <button type="button" className="btn" onClick={onCancel}>{t("ยกเลิก", "Cancel")}</button>
  );
  if (question.kind === "password") return <PasswordForm vpn={vpn} question={question} cancel={cancel} />;
  if (question.kind === "code") return <CodeForm vpn={vpn} question={question} cancel={cancel} />;
  if (question.kind === "browser") {
    return (
      <div className="col" style={GAP}>
        <p>
          {t(
            "เปิดหน้าเข้าระบบขององค์กรในเบราว์เซอร์แล้ว เมื่อเข้าระบบเสร็จ VPN จะเปิดต่อให้เอง",
            "Your organisation’s sign-in page is open in your browser. When you finish there, the VPN turns on by itself.",
          )}
        </p>
        <div className="row" style={{ flexWrap: "wrap" }}>
          <button className="btn pri" onClick={() => answerVpn(vpn.id, { kind: "openBrowser" })}>{t("เปิดเบราว์เซอร์อีกครั้ง", "Open the browser again")}</button>
          {cancel}
        </div>
      </div>
    );
  }
  const { host, fingerprint, issuer, validUntil, changed } = question;
  const until = validUntil ? Date.parse(validUntil) : NaN;
  return (
    <div className="col" style={GAP}>
      <p>
        {changed
          ? t(
              "ใบรับรองไม่ตรงกับใบที่คุณเคยเชื่อถือ ผู้ดูแลอาจเปลี่ยนใบใหม่ หรืออาจมีคนดักอยู่ตรงกลาง ถามผู้ดูแลก่อน ยังไม่มีการส่งรหัสผ่านออกไป",
              "It is not the certificate you trusted before. The admin may have replaced it, or someone may be in between. Ask the admin first. Your password has not been sent.",
            )
          : vpn.kind === "openvpn"
            ? t(
                "ใบรับรองนี้มาจากผู้ออกที่อยู่ในไฟล์ แต่ไม่มีอะไรบอกว่าเป็นของ gateway ผู้ใช้คนอื่นของ VPN นี้จึงอาจปลอมเป็น gateway ได้ เทียบลายนิ้วมือกับผู้ดูแลก่อน ยังไม่มีการส่งรหัสผ่านออกไป",
                "Its issuer is the one in the file, but nothing says that it belongs to the gateway, so another user of this VPN could pose as it. Compare the fingerprint with the admin first. Your password has not been sent.",
              )
            : t(
                "ใบรับรองนี้ไม่ได้ออกโดยผู้ออกที่เครื่องคุณรู้จัก ซึ่งพบได้บ่อยกับ VPN ขององค์กร เทียบลายนิ้วมือกับผู้ดูแลก่อน ยังไม่มีการส่งรหัสผ่านออกไป",
                "This certificate was not issued by anyone your computer knows, which is common for company VPNs. Compare the fingerprint with the admin first. Your password has not been sent.",
              )}
      </p>
      <div className="fp mono">
        <span className="mut">SHA256</span>
        <br />
        {fingerprint.replace(/^SHA256[: ]*/i, "")}
      </div>
      <dl className="dl">
        <dt>{t("ออกให้", "Issued to")}</dt>
        <dd className="mono">{host}</dd>
        <dt>{t("ออกโดย", "Issued by")}</dt>
        <dd className="mono">{issuer}</dd>
        {!Number.isNaN(until) && (
          <>
            <dt>{t("ใช้ได้ถึง", "Valid until")}</dt>
            <dd>{formatDate(until, language)}</dd>
          </>
        )}
      </dl>
      <div className="row" style={{ flexWrap: "wrap" }}>
        <button className={`btn ${changed ? "bad" : "pri"}`} onClick={() => answerVpn(vpn.id, { kind: "trust", fingerprint })}>
          {t("เชื่อถือและไปต่อ", "Trust and continue")}
        </button>
        {cancel}
      </div>
    </div>
  );
}

function PasswordForm({ vpn, question, cancel }: { vpn: VpnView; question: Extract<VpnQuestion, { kind: "password" }>; cancel: ReactNode }) {
  const t = useText();
  const vaultAvailable = useStore((state) => state.vaultAvailable);
  const [username, setUsername] = useState(question.username ?? vpn.username ?? "");
  const [password, setPassword] = useState("");
  const [keeps, setKeeps] = useState(() => vpn.hasPassword || get().settings.security.rememberCredentials);
  const submit = (event: FormEvent) => {
    event.preventDefault();
    answerVpn(vpn.id, { kind: "password", username: username.trim(), password, keep: keeps && vaultAvailable });
  };
  return (
    <form className="col" style={GAP} onSubmit={submit}>
      <label className="fld">
        <span>{t("ชื่อผู้ใช้", "User name")}</span>
        <input className="inp" spellCheck={false} autoCapitalize="off" autoComplete="off" autoFocus={!username} value={username} onChange={(event) => setUsername(event.target.value)} />
      </label>
      <label className="fld">
        <span>{t("รหัสผ่านของ VPN", "VPN password")}</span>
        <input className="inp" type="password" autoComplete="off" autoFocus={!!username} value={password} onChange={(event) => setPassword(event.target.value)} />
      </label>
      {question.refused && (
        <p className="err" role="alert">
          {t(
            "gateway ไม่รับชื่อผู้ใช้หรือรหัสผ่านนี้ ลองเกิน 2 ถึง 3 ครั้งบัญชีอาจถูกล็อก",
            "The gateway did not accept this user or password. Your account may lock after a few tries.",
          )}
          {vpn.kind === "forti_ipsec" &&
            t(
              " ถ้า FortiClient เข้าได้ด้วยรหัสเดียวกัน ให้เทียบ Local ID และ DH group เพราะ gateway อาจพาไปผิดกลุ่ม",
              " If FortiClient accepts the same password, compare the Local ID and DH group, as the gateway may have picked another group for you.",
            )}{" "}
          <CopyNotes vpnId={vpn.id} />
        </p>
      )}
      {vaultAvailable ? (
        <label className="row">
          <input type="checkbox" checked={keeps} onChange={(event) => setKeeps(event.target.checked)} />
          <span>
            {vpn.auth === "code"
              ? t("จำรหัสผ่านไว้ในที่เก็บรหัสของระบบ ครั้งต่อไปถามแค่ OTP", "Save the password in the system keychain and only ask for the code next time")
              : t("เก็บไว้ในที่เก็บรหัสของระบบ", "Save in the system keychain")}
          </span>
        </label>
      ) : (
        <p className="y">{t("ที่เก็บรหัสของระบบใช้ไม่ได้ จึงจะถามใหม่ทุกครั้งที่เปิดโปรแกรม", "The system keychain is unavailable, so the app asks again each time it opens.")}</p>
      )}
      <div className="row">
        <button className="btn pri" disabled={!password || !username.trim()}>{vpn.auth === "code" ? t("ถัดไป", "Next") : t("เข้าระบบ", "Sign in")}</button>
        {cancel}
      </div>
    </form>
  );
}

function CodeForm({ vpn, question, cancel }: { vpn: VpnView; question: Extract<VpnQuestion, { kind: "code" }>; cancel: ReactNode }) {
  const t = useText();
  const [code, setCode] = useState("");
  const submit = (event: FormEvent) => {
    event.preventDefault();
    answerVpn(vpn.id, { kind: "code", code });
  };
  return (
    <form className="col" style={GAP} onSubmit={submit}>
      {question.prompt && <p style={{ whiteSpace: "pre-wrap", overflowWrap: "anywhere" }}>{question.prompt}</p>}
      <label className="fld">
        <span>
          {vpn.kind === "openvpn"
            ? t("OTP จากแอปยืนยันตัวตน", "Code from your authenticator app")
            : t("รหัสจาก FortiToken หรือแอปยืนยันตัวตน", "Code from FortiToken or your authenticator app")}
        </span>
        <input
          className="inp mono otpi"
          inputMode="numeric"
          autoComplete="one-time-code"
          spellCheck={false}
          maxLength={64}
          autoFocus
          value={code}
          onChange={(event) => setCode(event.target.value.replace(/\s/g, ""))}
        />
      </label>
      {question.refused && (
        <p className="err" role="alert">
          {vpn.joinsCode
            ? t(
                "gateway ไม่รับรหัสผ่านหรือ OTP นี้ รอให้แอปแสดงรหัสชุดใหม่แล้วใส่อีกครั้ง ลองเกิน 2 ถึง 3 ครั้งบัญชีอาจถูกล็อก",
                "The gateway did not accept the password or this code. Wait for the app to show a new one and try again. Your account may lock after a few tries.",
              )
            : t(
                "รหัสนี้ไม่ถูกต้องหรือหมดเวลาแล้ว รอให้แอปแสดงรหัสชุดใหม่แล้วใส่อีกครั้ง",
                "That code is wrong or has run out. Wait for the app to show a new one and try again.",
              )}
          {(vpn.kind === "forti_ipsec" || vpn.kind === "forti_ssl") &&
            !vpn.joinsCode &&
            t(
              " ถ้าปกติคุณพิมพ์ OTP ต่อท้ายรหัสผ่าน ให้ยกเลิก แล้วเลือกแบบนั้นในหน้าแก้ไข VPN",
              " If you usually type the code right behind your password, cancel and choose that on the VPN’s edit page.",
            )}{" "}
          <CopyNotes vpnId={vpn.id} />
        </p>
      )}
      <p className="mut">
        {question.savedPassword && vpn.username && t(`ใช้รหัสผ่านของ ${vpn.username} ที่เก็บไว้แล้ว `, `Using the saved password for ${vpn.username}. `)}
        {t("รหัสนี้ไม่ถูกเก็บ", "The code is never kept.")}{" "}
        <button type="button" className="lnk" style={{ textDecoration: "underline" }} onClick={() => answerVpn(vpn.id, { kind: "otherPassword" })}>
          {t("ใช้รหัสผ่านอื่น", "Use another password")}
        </button>
      </p>
      <div className="row">
        <button className="btn pri" disabled={!code}>{t("เข้าระบบ", "Sign in")}</button>
        {cancel}
      </div>
    </form>
  );
}

/** For what has no pane of its own: the VPN page, a tunnel, Rancher, or one that starts with the app. */
export function VpnSignInDialog({ vpnId }: { vpnId: string }) {
  const t = useText();
  const vpn = useStore((state) => vpnOf(state, vpnId));
  const state = useStore((state) => state.vpnStatuses[vpnId]?.state.kind);
  const close = () => {
    // Closing the window is an answer too, or it would come right back.
    if (state === "starting" || state === "asking") stopVpn(vpnId);
    closeOverlays();
  };
  return (
    <Modal label={vpn ? `VPN ${vpn.name}` : t("VPN", "VPN")} width={540} onClose={close}>
      <div className="vdl">
        <VpnAsk vpnId={vpnId} onCancel={close} onRetry={() => startVpn(vpnId)} />
      </div>
    </Modal>
  );
}
