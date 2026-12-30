import { Bell, Settings } from "lucide-react";
import { useEffect, useRef } from "react";
import type { ErrorCode } from "../ipc/bindings/ErrorCode";
import type { Note } from "../ipc/bindings/Note";
import type { NoteKind } from "../ipc/bindings/NoteKind";
import { formatDate } from "../lib/format";
import { errorText } from "../state/errors";
import { clearNotes, closeBell, goTo, openBell } from "../state/notify";
import { set, useStore, useText } from "../state/store";
import { IconButton } from "./parts";

const LEDS: Record<NoteKind, string> = { built: "ready", ask: "ask", done: "ready", fail: "fail", sick: "fail", disk: "ask", drop: "fail" };

export function BellButton() {
  const t = useText();
  const isOpen = useStore((state) => state.bell);
  const count = useStore((state) => state.notes.filter(({ isSeen }) => !isSeen).length);
  const place = useRef<HTMLDivElement>(null);
  const label = count ? t(`การแจ้งเตือน ใหม่ ${count}`, `Notifications, ${count} new`) : t("การแจ้งเตือน", "Notifications");
  useEffect(() => {
    if (!isOpen) return;
    // Before anyone else hears of the press, which then still does what it landed on.
    const onPress = (event: PointerEvent) => {
      if (event.target instanceof Node && !place.current?.contains(event.target)) closeBell();
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") closeBell();
    };
    const onFocus = (event: FocusEvent) => {
      if (event.target instanceof Node && !place.current?.contains(event.target)) closeBell();
    };
    window.addEventListener("pointerdown", onPress, true);
    window.addEventListener("keydown", onKey, true);
    document.addEventListener("focusin", onFocus);
    return () => {
      window.removeEventListener("pointerdown", onPress, true);
      window.removeEventListener("keydown", onKey, true);
      document.removeEventListener("focusin", onFocus);
    };
  }, [isOpen]);
  return (
    <div ref={place} style={{ alignSelf: "center" }}>
      <button className="ico bell" aria-expanded={isOpen} aria-label={label} title={label} onClick={() => (isOpen ? closeBell() : openBell())}>
        <Bell size={18} />
        {count > 0 && <b>{count > 99 ? "99+" : count}</b>}
      </button>
      {isOpen && <BellCard />}
    </div>
  );
}

function BellCard() {
  const t = useText();
  const notes = useStore((state) => state.notes);
  const isNew = useStore((state) => state.bellNew);
  const label = t("การแจ้งเตือน", "Notifications");
  const settings = t("ตั้งค่าแจ้งเตือน", "Notification settings");
  return (
    <div className="blp" role="region" aria-label={label} data-stays>
      <div className="row" style={{ padding: "12px 10px 8px 16px" }}>
        <h2 className="grow">{label}</h2>
        {notes.length > 0 && (
          <button className="btn ghost" style={{ height: 28, padding: "0 9px" }} onClick={clearNotes}>
            {t("ล้าง", "Clear")}
          </button>
        )}
        <IconButton
          label={settings}
          onClick={() => {
            closeBell();
            set({ screen: "notify" });
          }}
        >
          <Settings size={16} />
        </IconButton>
      </div>
      <div className="ntl">
        {notes.map((note) => (
          <NoteRow key={note.id} note={note} isNew={isNew.has(note.id)} />
        ))}
        {!notes.length && (
          <p className="mut" style={{ padding: "4px 16px 18px" }}>
            {t("ไม่มีเรื่องใหม่", "Nothing new")}
          </p>
        )}
      </div>
    </div>
  );
}

function NoteRow({ note, isNew }: { note: Note; isNew: boolean }) {
  const t = useText();
  const language = useStore((state) => state.settings.appearance.language);
  return (
    <button className={`nti ${isNew ? "nu" : ""}`} onClick={() => goTo(note.target)}>
      <i className={`led ${LEDS[note.kind]}`} />
      <span className="col grow" style={{ gap: 1 }}>
        <b>{note.title}</b>
        <span>{note.detail}</span>
        {note.unsent.map(({ chat, reason }) => (
          <span key={chat} className="y">
            {t(`ส่งเข้า ${chat} ไม่ได้: `, `Not sent to ${chat}: `)}
            {errorText({ code: reason as ErrorCode, message: UNSENT[reason] ?? t("ส่งไม่สำเร็จ", "It did not go through") })}
          </span>
        ))}
        <span className="mut" style={{ fontSize: 12.5 }}>{formatDate(note.at, language)}</span>
      </span>
    </button>
  );
}

/** Only the code of a failed message is kept, so its English words are here. */
const UNSENT: Record<string, string> = {
  CHAT_REFUSED: "The token or link no longer works.",
  CHAT_PLACE_MISSING: "The group or channel can't be found.",
  CHAT_LIMIT: "No more messages are accepted for now.",
  CHAT_UNREACHABLE: "The service can't be reached.",
};
