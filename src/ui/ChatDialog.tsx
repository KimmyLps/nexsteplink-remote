import { useState } from "react";
import type { ChatInput } from "../ipc/bindings/ChatInput";
import type { ChatPlaces } from "../ipc/bindings/ChatPlaces";
import type { ChatService } from "../ipc/bindings/ChatService";
import type { ChatView } from "../ipc/bindings/ChatView";
import { asAppError, ipc } from "../ipc/client";
import { CHAT_KINDS, CHAT_NAMES, chatSteps, isLineGroup, SECRET_EXAMPLES, secretName, secretProblem } from "../lib/chats";
import { errorText } from "../state/errors";
import { saveChat } from "../state/notify";
import { say, useText } from "../state/store";
import { CloseButton, closeOverlays, Modal } from "./parts";

export function ChatDialog({ service, chat }: { service: ChatService; chat: ChatView | null }) {
  const t = useText();
  const [secret, setSecret] = useState("");
  const [name, setName] = useState(chat?.name ?? "");
  const [isProductionOnly, setProductionOnly] = useState(chat?.isProductionOnly ?? false);
  const [isGroup, setGroup] = useState(service === "line" && !!chat?.place);
  const [group, setGroupId] = useState(service === "line" ? (chat?.place ?? "") : "");
  const [found, setFound] = useState<ChatPlaces | null>(null);
  const [place, setPlace] = useState(service === "telegram" && chat?.place ? { id: chat.place, name: chat.placeName ?? "" } : null);
  const [busy, setBusy] = useState<"find" | "try" | "save" | null>(null);
  const [error, setError] = useState("");
  const [isTried, setTried] = useState(false);
  const brand = CHAT_NAMES[service];
  const title = chat ? t(`แก้ไข ${chat.name}`, `Edit ${chat.name}`) : t(`ส่งเข้า ${brand}`, `Send to ${brand}`);

  const changed = <T,>(change: (value: T) => void) => (value: T) => {
    change(value);
    setError("");
    setTried(false);
  };
  const typeSecret = changed((value: string) => {
    setSecret(value);
    setFound(null);
    if (service === "telegram") setPlace(null);
  });
  const badSecret = () => (chat && !secret ? null : secretProblem(service, secret, t));
  const problem = () => {
    const bad = badSecret();
    if (bad) return bad;
    if (service === "telegram" && !place) return t("เลือกกลุ่มก่อน", "Choose a group first");
    if (isGroup && !isLineGroup(group)) {
      return t("รหัสกลุ่มขึ้นต้นด้วย C ตามด้วยตัวเลขและตัวอักษร 32 ตัว", "A group ID is C and then 32 digits and letters");
    }
    return null;
  };
  const input = (): ChatInput => ({
    service,
    name: name.trim() || place?.name || brand,
    place: service === "telegram" ? (place?.id ?? null) : isGroup ? group.trim() : null,
    placeName: place?.name ?? null,
    isProductionOnly,
    kinds: chat?.kinds ?? CHAT_KINDS,
    secret: secret.trim() || null,
  });
  const run = async (what: "find" | "try" | "save", bad: string | null, work: () => Promise<void>) => {
    setTried(false);
    setError(bad ?? "");
    if (bad) return;
    setBusy(what);
    try {
      await work();
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    } finally {
      setBusy(null);
    }
  };
  const find = () =>
    run("find", badSecret(), async () => {
      const places = await ipc.findChatPlaces(chat?.id ?? null, secret.trim() || null);
      setFound(places);
      setPlace(places.places[0] ?? null);
      if (places.places.length) return;
      setError(
        t(
          `@${places.bot} ยังไม่เห็นกลุ่มไหน เพิ่มเข้ากลุ่ม แล้วส่ง /start@${places.bot} ในกลุ่มนั้น จากนั้นกดหากลุ่มอีกครั้ง`,
          `@${places.bot} has not seen a group yet. Add it to the group, send /start@${places.bot} there, then press Find groups again.`,
        ),
      );
    });
  const tryIt = () =>
    run("try", problem(), async () => {
      await ipc.tryChat(chat?.id ?? null, input(), t("ข้อความทดสอบจาก Nex Remote", "Test message from Nex Remote"), t("แชตนี้จะได้รับเรื่องที่เลือกไว้", "This chat will hear about what you choose"));
      setTried(true);
    });
  const save = () =>
    run("save", problem(), async () => {
      const wanted = input();
      await saveChat(chat?.id ?? null, wanted);
      closeOverlays();
      say(t(`บันทึก ${wanted.name} แล้ว`, `Saved ${wanted.name}`));
    });
  const places = found?.places ?? (place ? [place] : []);
  return (
    <Modal label={title} width={580}>
      <form
        className="col"
        style={{ padding: "22px 24px", gap: 16, overflow: "auto" }}
        onSubmit={(event) => {
          event.preventDefault();
          void save();
        }}
      >
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        {!chat && (
          <ol className="how">
            {chatSteps(service, t).map((step) => (
              <li key={step}>{step}</li>
            ))}
          </ol>
        )}
        <label className="fld">
          {secretName(service, t)}
          <input
            className="inp mono"
            type="password"
            autoComplete="off"
            spellCheck={false}
            data-autofocus
            value={secret}
            placeholder={chat ? t("ใช้ค่าเดิมที่เก็บไว้", "Keeps the one that is saved") : SECRET_EXAMPLES[service]}
            onChange={(event) => typeSecret(event.target.value)}
          />
          <span className="mut" style={{ fontWeight: 400 }}>
            {t("เก็บในที่เก็บรหัสของระบบ ใครมีค่านี้จะส่งข้อความเข้าแชตนี้ได้", "Kept in the system keychain. Anyone who has it can post to this chat.")}
          </span>
        </label>
        {service === "telegram" && (
          <div className="row" style={{ flexWrap: "wrap" }}>
            <button type="button" className="btn" disabled={busy !== null} onClick={() => void find()}>
              {t("หากลุ่ม", "Find groups")}
            </button>
            {busy === "find" && <span className="mut" role="status">{t("กำลังถาม Telegram", "Asking Telegram")}</span>}
            {places.map((one) => (
              <button
                key={one.id}
                type="button"
                className={`chip tagc ${place?.id === one.id ? "on" : ""}`}
                aria-pressed={place?.id === one.id}
                onClick={() => changed(setPlace)(one)}
              >
                {one.name}
              </button>
            ))}
          </div>
        )}
        {service === "line" && (
          <div className="fld">
            <span>{t("ส่งให้ใคร", "Send to")}</span>
            <div className="two">
              {[false, true].map((one) => (
                <button
                  key={String(one)}
                  type="button"
                  className={`rtp ${isGroup === one ? "on" : ""}`}
                  style={{ fontWeight: 400 }}
                  aria-pressed={isGroup === one}
                  onClick={() => changed(setGroup)(one)}
                >
                  <b>{one ? t("กลุ่มเดียว", "One group") : t("เพื่อนทุกคนของบัญชีนี้", "Every friend of the account")}</b>
                  <span className="mut">
                    {one
                      ? t("ต้องมีรหัสกลุ่ม ซึ่งได้จาก webhook ของทีมคุณ", "Needs a group ID, which comes from your team’s own webhook")
                      : t("ใช้แค่ token เหมาะกับบัญชีที่มีเฉพาะคนในทีม", "Needs only the token. Best when only your team follows it")}
                  </span>
                </button>
              ))}
            </div>
            <span className="mut" style={{ fontWeight: 400 }}>
              {t(
                "LINE นับโควตารายเดือนตามจำนวนคนที่ได้รับ ข้อความทดสอบก็นับด้วย",
                "LINE counts each person who gets a message against the monthly quota, test messages too.",
              )}
            </span>
          </div>
        )}
        {isGroup && (
          <label className="fld">
            {t("รหัสกลุ่ม", "Group ID")}
            <input className="inp mono" spellCheck={false} value={group} placeholder="C4af4980629…" onChange={(event) => changed(setGroupId)(event.target.value)} />
          </label>
        )}
        <div className="two">
          <label className="fld">
            {t("ชื่อที่ใช้ในโปรแกรม", "Name in the app")}
            <input className="inp" value={name} maxLength={80} placeholder={place?.name || brand} onChange={(event) => setName(event.target.value)} />
          </label>
          <label className="fld">
            {t("ส่งเรื่องของ", "Send news from")}
            <select className="inp" value={isProductionOnly ? "production" : "all"} onChange={(event) => setProductionOnly(event.target.value === "production")}>
              <option value="all">{t("ทุกสภาพแวดล้อม", "Every environment")}</option>
              <option value="production">{t("Production เท่านั้น", "Production only")}</option>
            </select>
          </label>
        </div>
        {error && <p className="err" role="alert">{error}</p>}
        {isTried && (
          <p className="ok" role="status">
            {t(`${brand} รับข้อความทดสอบแล้ว ดูในแชตว่าขึ้นหรือยัง`, `${brand} accepted the test message. Check that it shows in the chat.`)}
          </p>
        )}
        <div className="row" style={{ flexWrap: "wrap" }}>
          <button type="button" className="btn" disabled={busy !== null} onClick={() => void tryIt()}>
            {busy === "try" ? t("กำลังส่ง", "Sending") : t("ส่งข้อความทดสอบ", "Send a test message")}
          </button>
          <span className="grow" />
          <button type="button" className="btn" onClick={closeOverlays}>
            {t("ยกเลิก", "Cancel")}
          </button>
          <button className="btn pri" disabled={busy !== null}>
            {chat ? t("บันทึก", "Save") : t("เพิ่มแชตนี้", "Add this chat")}
          </button>
        </div>
      </form>
    </Modal>
  );
}
