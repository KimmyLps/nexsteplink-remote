import { Check, MessageSquare, Plus, Settings, Trash2 } from "lucide-react";
import type { ChatView } from "../ipc/bindings/ChatView";
import type { NoteKind } from "../ipc/bindings/NoteKind";
import type { NotifySettings } from "../ipc/bindings/NotifySettings";
import { ipc } from "../ipc/client";
import { CHAT_NAMES, CHAT_SERVICES, NOTE_KINDS, noteTexts } from "../lib/chats";
import { changeSettings } from "../state/data";
import { attempt } from "../state/errors";
import { changeChat, removeChat } from "../state/notify";
import { ask, set, useStore, useText } from "../state/store";
import { IconButton, Segments } from "./parts";
import { Setting } from "./SettingsPage";

const DISK_LIMITS = [75, 80, 85, 90, 95];
export const SYSTEM = navigator.userAgent.includes("Windows") ? "Windows" : navigator.userAgent.includes("Mac") ? "macOS" : "Linux";

const flipped = (kinds: NoteKind[], kind: NoteKind) => (kinds.includes(kind) ? kinds.filter((one) => one !== kind) : [...kinds, kind]);

export function NotifyPage() {
  const t = useText();
  const notify = useStore((state) => state.settings.notify);
  const chats = useStore((state) => state.chats);
  const change = (part: Partial<NotifySettings>) => changeSettings((settings) => ({ ...settings, notify: { ...settings.notify, ...part } }));
  return (
    <section className="page">
      <div className="col" style={{ width: "100%", maxWidth: 980, gap: 22 }}>
        <div className="row" style={{ gap: 14, flexWrap: "wrap" }}>
          <button className="btn" onClick={() => set({ screen: "settings" })}>
            <Settings size={15} />
            {t("ตั้งค่า", "Settings")}
          </button>
          <h1 className="grow">{t("การแจ้งเตือน", "Notifications")}</h1>
        </div>
        <p className="mut" style={{ marginTop: -10 }}>
          {t(
            "แจ้งได้เฉพาะตอนที่ Nex Remote เปิดอยู่ในเครื่องนี้ และทุกเรื่องจะเก็บไว้ที่กระดิ่งด้านบนเสมอ",
            "Works while Nex Remote is open on this computer. Everything is also kept under the bell at the top.",
          )}
        </p>
        <div className="scrollx">
          <table className="tb ntm">
            <thead>
              <tr>
                <th scope="col">{t("เรื่อง", "What happened")}</th>
                <th scope="col" className="nth">{SYSTEM}</th>
                {chats.map((chat) => (
                  <th key={chat.id} scope="col" className="nth cut" title={chat.name}>{chat.name}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {NOTE_KINDS.map((kind) => {
                const { name, detail } = noteTexts(kind, notify.diskLimit, t);
                return (
                  <tr key={kind}>
                    <th scope="row">
                      <span className="nmh">
                        <b className="cut" style={{ fontWeight: 600 }}>{name}</b>
                        <span className="mut cut hst">{detail}</span>
                      </span>
                    </th>
                    <Cell
                      label={`${name}, ${SYSTEM}`}
                      isOn={notify.desktop.includes(kind)}
                      onFlip={() => change({ desktop: flipped(notify.desktop, kind) })}
                    />
                    {chats.map((chat) => (
                      <Cell
                        key={chat.id}
                        label={`${name}, ${chat.name}`}
                        isOn={chat.kinds.includes(kind)}
                        onFlip={() => changeChat(chat, { kinds: flipped(chat.kinds, kind) })}
                      />
                    ))}
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
        <div className="col">
          <Setting
            name={t(`แจ้งบน ${SYSTEM}`, `On ${SYSTEM}`)}
            detail={t(
              "การยืนยัน Production ทำได้ในโปรแกรมเท่านั้น กดจากการแจ้งเตือนไม่ได้",
              "A yes for Production can only be given in the app, never from a notification",
            )}
          >
            <div className="row" style={{ flexWrap: "wrap", justifyContent: "flex-end" }}>
              <Segments
                label={t("แจ้งเมื่อไร", "When to notify")}
                value={notify.isAlways ? "all" : "away"}
                options={[
                  ["away", t("เฉพาะตอนไม่ได้มองโปรแกรมอยู่", "Only when I am in another window")],
                  ["all", t("ทุกครั้ง", "Every time")],
                ]}
                onChange={(when) => change({ isAlways: when === "all" })}
              />
              <button
                className="btn"
                onClick={() =>
                  void attempt(() =>
                    ipc.tryNotice(t("booking Production รอคุณยืนยัน", "booking Production is waiting for your yes"), t("ตัวอย่างจาก Nex Remote", "An example from Nex Remote")),
                  )
                }
              >
                {t("ลองดู", "Try it")}
              </button>
            </div>
          </Setting>
          <Setting
            name={t("ดิสก์ใกล้เต็มเมื่อใช้เกิน", "Disk is nearly full above")}
            detail={t("ตัวเลขเดียวกับสีเตือนในหน้าสถานะเครื่อง", "The same number that turns the monitor amber")}
          >
            <select
              className="inp"
              style={{ width: 110 }}
              value={notify.diskLimit}
              aria-label={t("ดิสก์ใกล้เต็มเมื่อใช้เกิน", "Disk is nearly full above")}
              onChange={(event) => change({ diskLimit: Number(event.target.value) })}
            >
              {[...new Set([...DISK_LIMITS, notify.diskLimit])].sort().map((limit) => (
                <option key={limit} value={limit}>
                  {limit}%
                </option>
              ))}
            </select>
          </Setting>
        </div>
        <div className="col" style={{ gap: 10 }}>
          <h2 style={{ fontSize: 18 }}>{t("แชตของทีม", "Team chat")}</h2>
          <p className="mut">
            {t(
              "ส่งชื่อ app หรือชื่อเซิร์ฟเวอร์ เวอร์ชัน สภาพแวดล้อม และผล ไม่ส่ง log รหัส หรือที่อยู่เซิร์ฟเวอร์ ถ้าหลายคนเปิดโปรแกรมพร้อมกัน เรื่องดิสก์และเซิร์ฟเวอร์หลุดอาจเข้าแชตซ้ำ",
              "Sends the name of the app or server, version, environment and result. Never logs, passwords or server addresses. If several people have the app open, disk and dropped-server messages may arrive more than once.",
            )}
          </p>
          <div className="col">
            {chats.map((chat) => (
              <ChatRow key={chat.id} chat={chat} />
            ))}
          </div>
          <div className="row" style={{ flexWrap: "wrap" }}>
            {CHAT_SERVICES.map((service) => (
              <button key={service} className="btn" onClick={() => set({ dialog: { kind: "chat", service, chat: null } })}>
                <Plus size={15} />
                {CHAT_NAMES[service]}
              </button>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}

function Cell({ label, isOn, onFlip }: { label: string; isOn: boolean; onFlip: () => void }) {
  return (
    <td className="nth">
      <button className={`cb ${isOn ? "on" : ""}`} role="checkbox" aria-checked={isOn} aria-label={label} onClick={onFlip}>
        {isOn && <Check size={13} />}
      </button>
    </td>
  );
}

function ChatRow({ chat }: { chat: ChatView }) {
  const t = useText();
  const { service, name, place, placeName } = chat;
  let where = CHAT_NAMES[service];
  if (service === "line") where += place ? t(", กลุ่ม", ", a group") : t(", เพื่อนทุกคนของบัญชีนี้", ", every friend of the account");
  else if (placeName) where += `, ${placeName}`;
  const remove = t(`เอา ${name} ออก`, `Remove ${name}`);
  return (
    <div className="kv chn">
      <MessageSquare size={18} />
      <span className="nmh grow">
        <b className="cut">{name}</b>
        <span className="mut hst cut">{where}</span>
      </span>
      <span className="mut" style={{ whiteSpace: "nowrap" }}>
        {chat.isProductionOnly ? t("เฉพาะ Production", "Production only") : t("ทุกสภาพแวดล้อม", "Every environment")}
      </span>
      <button className="btn" style={{ height: 28 }} onClick={() => set({ dialog: { kind: "chat", service, chat } })}>
        {t("แก้ไข", "Edit")}
      </button>
      <IconButton
        label={remove}
        onClick={() =>
          ask({
            title: remove,
            detail: t(
              "โปรแกรมจะลืม token หรือลิงก์ของแชตนี้ ถ้าจะใช้อีกต้องใส่ใหม่",
              "The app forgets this chat’s token or link. To use it again you have to enter it again.",
            ),
            confirm: t("เอาออก", "Remove"),
            dangerous: true,
            onConfirm: () => removeChat(chat),
          })
        }
      >
        <Trash2 size={16} />
      </IconButton>
    </div>
  );
}
