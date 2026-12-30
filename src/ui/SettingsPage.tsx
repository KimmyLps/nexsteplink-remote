import { Bell, LockKeyhole, Palette, ShieldCheck } from "lucide-react";
import { useEffect, useState, type ReactNode } from "react";
import type { AppearanceSettings } from "../ipc/bindings/AppearanceSettings";
import { ipc } from "../ipc/client";
import { BUNDLED_FONTS, codeFont, DEFAULT_FONT } from "../lib/fonts";
import { changeSettings, loadActivity } from "../state/data";
import { attempt } from "../state/errors";
import { KIND_CLASSES } from "../terminal/blocks";
import { splitCommand } from "../terminal/shell";
import { ask, say, set, useStore, useText } from "../state/store";
import { Segments } from "./parts";

export function Setting(props: { name: string; detail: string; children: ReactNode }) {
  return (
    <div className="set">
      <h2>{props.name}</h2>
      <p>{props.detail}</p>
      <div className="ctl">{props.children}</div>
    </div>
  );
}

export function Switch({ label, on, onChange }: { label: string; on: boolean; onChange: (on: boolean) => void }) {
  const t = useText();
  return (
    <Segments
      label={label}
      value={on ? "on" : "off"}
      options={[
        ["on", t("เปิด", "On")],
        ["off", t("ปิด", "Off")],
      ]}
      onChange={(value) => onChange(value === "on")}
    />
  );
}

export function Command({ text, colored }: { text: string; colored: boolean }) {
  return splitCommand(text).map((piece, index) => (
    <span key={index} className={colored ? KIND_CLASSES[piece.kind] : ""}>
      {piece.text}
    </span>
  ));
}

function CodeFont({ chosen, onChoose }: { chosen: string; onChoose: (name: string) => void }) {
  const t = useText();
  const [installed, setInstalled] = useState<string[] | null>(null);
  useEffect(() => {
    void ipc
      .listFonts()
      .catch(() => [])
      .then((names) => setInstalled(names.filter((name) => !(name in BUNDLED_FONTS))));
  }, []);
  const label = t("ฟอนต์เทอร์มินัลและโค้ด", "Terminal and code font");
  const isInstalled = !(chosen in BUNDLED_FONTS);
  const isMissing = isInstalled && installed !== null && !installed.includes(chosen);
  return (
    <>
      <Setting
        name={label}
        detail={
          isMissing
            ? t(
                `ไม่พบ ${chosen} ในเครื่องนี้ ระหว่างนี้ใช้ ${DEFAULT_FONT} แทน`,
                `${chosen} isn't on this computer, so ${DEFAULT_FONT} is used for now`,
              )
            : t(
                "หกแบบนี้มากับโปรแกรม หรือใช้ฟอนต์ที่ติดตั้งในเครื่องนี้",
                "These six come with the app, or use one installed on this computer",
              )
        }
      >
        <select
          className="inp"
          style={{ width: 220 }}
          aria-label={t("ฟอนต์ในเครื่องนี้", "Font on this computer")}
          value={isInstalled ? chosen : ""}
          onChange={(event) => onChoose(event.target.value || DEFAULT_FONT)}
        >
          <option value="">
            {installed?.length === 0
              ? t("ไม่พบฟอนต์โค้ดในเครื่องนี้", "No code font found here")
              : t("ฟอนต์ในเครื่องนี้", "On this computer")}
          </option>
          {isInstalled && !installed?.includes(chosen) && <option value={chosen}>{chosen}</option>}
          {installed?.map((name) => (
            <option key={name} value={name}>
              {name}
            </option>
          ))}
        </select>
      </Setting>
      <div className="faces" role="group" aria-label={label}>
        {Object.keys(BUNDLED_FONTS).map((name) => (
          <button
            key={name}
            type="button"
            className={`face ${name === chosen ? "on" : ""}`}
            style={{ fontFamily: codeFont(name) }}
            aria-pressed={name === chosen}
            onClick={() => onChoose(name)}
          >
            <b>{name}</b>
            <span>{"0O 1lI {}[] :443 ~/"}</span>
          </button>
        ))}
      </div>
    </>
  );
}

export function SettingsPage() {
  const t = useText();
  const settings = useStore((state) => state.settings);
  const { appearance, terminal, history } = settings;
  const look = (part: Partial<AppearanceSettings>) =>
    changeSettings((settings) => ({ ...settings, appearance: { ...settings.appearance, ...part } }));
  const setTerminal = (part: Partial<typeof terminal>) =>
    changeSettings((settings) => ({ ...settings, terminal: { ...settings.terminal, ...part } }));

  const backUp = () =>
    void attempt(async () => {
      if (await ipc.createBackup()) say(t("บันทึกไฟล์สำรองแล้ว", "Backup saved"));
    });
  const restore = () =>
    void attempt(async () => {
      if (!(await ipc.restoreBackup())) return;
      ask({
        title: t("พร้อมกู้คืนแล้ว", "Ready to restore"),
        detail: t(
          "ข้อมูลจากไฟล์สำรองจะเข้ามาแทนเมื่อเปิดโปรแกรมใหม่ ข้อมูลเดิมจะเก็บไว้ให้อีกชุด การเชื่อมต่อที่เปิดอยู่จะปิด",
          "The backup replaces your data when the app restarts. A copy of the current data is kept. Open connections will close.",
        ),
        confirm: t("เปิดโปรแกรมใหม่ตอนนี้", "Restart now"),
        cancel: t("ไว้ทีหลัง", "Later"),
        onConfirm: () => void attempt(() => ipc.restart()),
      });
    });
  const clearHistory = () =>
    ask({
      title: t("ลบประวัติการเชื่อมต่อ", "Clear connection history"),
      detail: t("กราฟและเวลาที่ใช้ล่าสุดของทุกเซิร์ฟเวอร์จะเริ่มนับใหม่", "Charts and last-used times start over for every server."),
      confirm: t("ลบประวัติ", "Clear history"),
      dangerous: true,
      onConfirm: () =>
        void attempt(async () => {
          await ipc.clearHistory();
          await loadActivity();
        }),
    });

  return (
    <section className="page">
      <div className="col" style={{ width: "100%", maxWidth: 760 }}>
        <h1 style={{ paddingBottom: 10 }}>{t("ตั้งค่า", "Settings")}</h1>
        <Setting name={t("ธีม", "Theme")} detail={t("ใช้กับทั้งโปรแกรมรวมถึงเทอร์มินัล", "Applies to the whole app, terminal included")}>
          <Segments
            label={t("ธีม", "Theme")}
            value={appearance.theme}
            options={[
              ["system", t("ตามระบบ", "System")],
              ["light", t("สว่าง", "Light")],
              ["dark", t("มืด", "Dark")],
            ]}
            onChange={(theme) => look({ theme })}
          />
        </Setting>
        <Setting name={t("ภาษา", "Language")} detail={t("เปลี่ยนได้ทันที ไม่ต้องเปิดโปรแกรมใหม่", "Changes right away, no restart")}>
          <Segments
            label={t("ภาษา", "Language")}
            value={appearance.language}
            options={[
              ["th", "ไทย"],
              ["en", "English"],
            ]}
            onChange={(language) => look({ language })}
          />
        </Setting>
        <Setting
          name={t("ความแน่นของรายการ", "List density")}
          detail={t("แบบกระชับเห็นเซิร์ฟเวอร์ได้มากขึ้นในหน้าจอเดียว", "Compact fits more servers on one screen")}
        >
          <Segments
            label={t("ความแน่นของรายการ", "List density")}
            value={appearance.density}
            options={[
              ["cozy", t("สบายตา", "Comfortable")],
              ["compact", t("กระชับ", "Compact")],
            ]}
            onChange={(density) => look({ density })}
          />
        </Setting>
        <Setting
          name={t("ฟอนต์ของโปรแกรม", "App font")}
          detail={t(
            "แบบ Developer ใช้ฟอนต์โค้ดทั้งโปรแกรม ส่วนภาษาไทยใช้ฟอนต์ที่อ่านง่าย",
            "Developer uses the code font everywhere. Thai keeps a font that is easy to read.",
          )}
        >
          <Segments
            label={t("ฟอนต์ของโปรแกรม", "App font")}
            value={appearance.font}
            options={[
              ["standard", t("มาตรฐาน", "Standard")],
              ["developer", "Developer"],
            ]}
            onChange={(font) => look({ font })}
          />
        </Setting>
        <Setting
          name={t("หน้าตาเทอร์มินัล", "Terminal look")}
          detail={t("ธีมสี แบบของ prompt และข้อมูลข้างคำสั่ง", "Colours, prompt style and what shows beside a command")}
        >
          <button className="btn" onClick={() => set({ screen: "look" })}>
            <Palette size={16} />
            {t("ปรับหน้าตา", "Customise")}
          </button>
        </Setting>
        <CodeFont chosen={terminal.fontFamily} onChoose={(fontFamily) => setTerminal({ fontFamily })} />
        <Setting name={t("ขนาดตัวอักษรในเทอร์มินัล", "Terminal font size")} detail={`${terminal.fontFamily} ${terminal.fontSize}px`}>
          <input
            type="range"
            min="11"
            max="20"
            style={{ width: 200 }}
            aria-label={t("ขนาดตัวอักษร", "Font size")}
            value={terminal.fontSize}
            onChange={(event) => setTerminal({ fontSize: Number(event.target.value) })}
          />
        </Setting>
        <div
          className="mono"
          aria-hidden="true"
          style={{
            fontSize: terminal.fontSize,
            background: "var(--term)",
            border: "1px solid var(--line)",
            borderRadius: 8,
            padding: "12px 14px",
            lineHeight: 1.5,
          }}
        >
          <span className="g">deploy@web-01</span>:<span className="b">/var/www/shop</span>${" "}
          <Command text="sudo systemctl restart nginx --now" colored={terminal.colorCommands} />
          <br />
          <span className="g">deploy@web-01</span>:<span className="b">/var/www/shop</span>${" "}
          <Command text="systemctl is-active nginx" colored={terminal.colorCommands} />
          <br />
          <span className="g">active</span>
          <br />
          -rw-r--r-- 1 deploy www-data 80431 รายงานยอดขาย.csv
        </div>
        <Setting
          name={t("สีของคำสั่ง", "Command colours")}
          detail={t(
            "แยกสีคำสั่ง ตัวเลือก พาธ และข้อความ คำสั่งที่ลบหรือใช้สิทธิ์ root เป็นสีแดง",
            "Commands, options, paths and text get their own colour. Commands that delete or need root are red.",
          )}
        >
          <Switch
            label={t("สีของคำสั่ง", "Command colours")}
            on={terminal.colorCommands}
            onChange={(colorCommands) => setTerminal({ colorCommands })}
          />
        </Setting>
        <Setting
          name={t("แนะนำจากคำสั่งที่เคยใช้", "Suggest from past commands")}
          detail={t(
            "กดลูกศรขวาเพื่อเติม จำแยกตามเซิร์ฟเวอร์ และลืมเมื่อปิดโปรแกรม",
            "Press the right arrow to fill in. Kept per server and forgotten when the app closes.",
          )}
        >
          <Switch
            label={t("แนะนำจากคำสั่งที่เคยใช้", "Suggest from past commands")}
            on={terminal.suggestCommands}
            onChange={(suggestCommands) => setTerminal({ suggestCommands })}
          />
        </Setting>
        <Setting
          name={t("เก็บประวัติการเชื่อมต่อ", "Keep connection history")}
          detail={t("เก็บเฉพาะเวลาและผลการเชื่อมต่อ ไม่เก็บคำสั่งที่พิมพ์", "Times and results only, never what you type")}
        >
          <div className="row">
            <button className="btn ghost" onClick={clearHistory}>
              {t("ลบตอนนี้", "Clear now")}
            </button>
            <Segments
              label={t("เก็บประวัติการเชื่อมต่อ", "Keep connection history")}
              value={String(history.retentionDays)}
              options={["7", "30", "90"].map((days) => [days, t(`${days} วัน`, `${days} days`)])}
              onChange={(days) =>
                changeSettings((settings) => ({ ...settings, history: { retentionDays: Number(days) } }))
              }
            />
          </div>
        </Setting>
        <Setting
          name={t("เคอร์เซอร์กะพริบ", "Blinking cursor")}
          detail={t("ปิดไว้ถ้ารบกวนสายตา", "Turn it off if it distracts you")}
        >
          <Switch
            label={t("เคอร์เซอร์กะพริบ", "Blinking cursor")}
            on={terminal.cursorBlink}
            onChange={(cursorBlink) => setTerminal({ cursorBlink })}
          />
        </Setting>
        <Setting
          name={t("ตรวจตัวตนของเซิร์ฟเวอร์", "Verify server identity")}
          detail={t(
            "เปิดอยู่เสมอ ปิดไม่ได้ เพื่อกันคนดักกลางทาง",
            "Always on, to protect you from someone intercepting the connection",
          )}
        >
          <span className="row ok">
            <ShieldCheck size={18} />
            {t("เปิดเสมอ", "Always on")}
          </span>
        </Setting>
        <Setting
          name={t("การแจ้งเตือน", "Notifications")}
          detail={t("บนเครื่องนี้ และในแชตของทีม", "On this computer, and in your team chat")}
        >
          <button className="btn" onClick={() => set({ screen: "notify" })}>
            <Bell size={16} />
            {t("ตั้งค่าแจ้งเตือน", "Set up")}
          </button>
        </Setting>
        <Setting
          name={t("สำรองและย้ายเครื่อง", "Back up and move")}
          detail={t(
            "ไฟล์เดียวที่เข้ารหัส มีเซิร์ฟเวอร์ ขั้นตอนออกเวอร์ชัน และการตั้งค่า เปิดได้ด้วยรหัสที่คุณตั้ง",
            "One encrypted file with your servers, release setups and settings. Only your passphrase opens it.",
          )}
        >
          <button className="btn" onClick={() => set({ screen: "move" })}>
            <LockKeyhole size={16} />
            {t("เปิด", "Open")}
          </button>
        </Setting>
        <Setting
          name={t("สำเนาฐานข้อมูล", "Copy of the database")}
          detail={t(
            "สำหรับกู้คืนเครื่องนี้ รวมประวัติการเชื่อมต่อ ไม่มีรหัสผ่าน และไม่ได้เข้ารหัส",
            "To restore this computer, connection history included. It has no passwords and is not encrypted.",
          )}
        >
          <div className="row">
            <button className="btn" onClick={backUp}>
              {t("สำรองข้อมูล", "Back up")}
            </button>
            <button className="btn" onClick={restore}>
              {t("กู้คืน", "Restore")}
            </button>
          </div>
        </Setting>
      </div>
    </section>
  );
}
