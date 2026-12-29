import { Settings } from "lucide-react";
import { useState, type CSSProperties, type ReactNode } from "react";
import type { CommandResults } from "../ipc/bindings/CommandResults";
import type { Environment } from "../ipc/bindings/Environment";
import type { PromptStyle } from "../ipc/bindings/PromptStyle";
import type { TerminalSettings } from "../ipc/bindings/TerminalSettings";
import { ENVIRONMENTS } from "../lib/format";
import { changeSettings } from "../state/data";
import { set, useStore, useText } from "../state/store";
import { PART_CLASSES } from "../terminal/blocks";
import { THEMES, themeVariables } from "../terminal/looks";
import { readPrompt } from "../terminal/prompt";
import { Segments } from "./parts";
import { Command, Setting, Switch } from "./SettingsPage";

function Prompt({ text, style }: { text: string; style: PromptStyle }) {
  return (
    <span className={`pm ${style}`}>
      {readPrompt(text)?.map((part, index) => (
        <span key={index} className={PART_CLASSES[part.kind]}>
          {part.text}
        </span>
      ))}
    </span>
  );
}

/** Commands for the preview, with their output, seconds and exit code. */
const EXAMPLES: { command: string; output: ReactNode; seconds: string; at: string; code: number }[] = [
  {
    command: "git pull --rebase",
    output: (
      <>
        {"Updating 4be1c02..9ad7f31\n app/Cart.php  | 14 "}
        <span className="g">++++++++++</span>
        <span className="r">----</span>
      </>
    ),
    seconds: "1.8s",
    at: "22:41",
    code: 0,
  },
  {
    command: 'npm run build | tee "build.log"',
    output: (
      <>
        <span className="d">vite building for production</span>
        {"\n"}
        <span className="g">✓</span>
        {" 412 modules transformed\n"}
        <span className="y">warn</span>
        {" chunk "}
        <span className="b">vendor.js</span>
        {" is 612 kB"}
      </>
    ),
    seconds: "12.4s",
    at: "22:42",
    code: 0,
  },
  {
    command: "dcoker ps",
    output: <span className="r">dcoker: command not found</span>,
    seconds: "0.1s",
    at: "22:43",
    code: 127,
  },
  {
    command: "sudo rm -rf ./cache --verbose",
    output: "removed './cache/รายงาน.tmp'",
    seconds: "0.2s",
    at: "22:44",
    code: 0,
  },
];
const PROMPTS: Record<Environment | "local", string> = {
  production: "deploy@web-01:/var/www/shop$ ",
  staging: "deploy@web-staging:/var/www/shop$ ",
  development: "deploy@build-runner:/var/www/shop$ ",
  local: "kimmy@laptop:~$ ",
};

function Preview({ terminal }: { terminal: TerminalSettings }) {
  const t = useText();
  const [environment, setEnvironment] = useState<Environment | "local">("production");
  const { commandResults, promptStyle } = terminal;
  const isKnown = commandResults === "all" || (commandResults === "local" && environment === "local");
  let note = t(
    "เซิร์ฟเวอร์นี้ยังไม่บอกผลของคำสั่ง จึงแสดงแค่เวลา",
    "This server does not report results, so only times are shown",
  );
  if (commandResults === "off") note = t("ปิดการแสดงผลของคำสั่งไว้", "Results are turned off");
  if (isKnown) {
    note = t(
      "เครื่องหมายถูกและกากบาทมาจาก shell ของเครื่องนั้นโดยตรง",
      "The tick and cross come straight from that machine's shell",
    );
  }
  return (
    <div className="lkp">
      <div className="row" style={{ flexWrap: "wrap" }}>
        <h2 className="grow">{t("ตัวอย่าง", "Preview")}</h2>
        {(["production", "staging", "development", "local"] as const).map((one) => (
          <button
            key={one}
            className={`chip ${one === environment ? "on" : ""}`}
            aria-pressed={one === environment}
            onClick={() => setEnvironment(one)}
          >
            {ENVIRONMENTS[one].name}
          </button>
        ))}
      </div>
      <div className={`pane foc ${ENVIRONMENTS[environment].tape}`}>
        <div
          className="scr mono"
          style={{ ...(themeVariables(terminal.theme) as CSSProperties), fontSize: terminal.fontSize }}
          role="img"
          aria-label={t("ตัวอย่างเทอร์มินัล", "Terminal preview")}
        >
          {EXAMPLES.map(({ command, output, seconds, at, code }) => (
            <div key={command} className="blk">
              <i className={`bbar ${isKnown ? (code ? "no" : "yes") : ""}`} style={{ top: 2, bottom: 2 }} />
              <Prompt text={PROMPTS[environment]} style={promptStyle} />{" "}
              <Command text={command} colored={terminal.colorCommands} />
              {terminal.showTimes && (
                <span className="btimes">
                  {isKnown && <span className={code ? "err" : "ok"}>{code ? `✕ ${code}` : "✓"}</span>}
                  <span>{seconds}</span>
                  <span>{at}</span>
                </span>
              )}
              <div>{output}</div>
            </div>
          ))}
        </div>
      </div>
      <p className="mut" style={{ fontSize: 12.5 }}>
        {note}
      </p>
    </div>
  );
}

const SWATCHES = ["--c-r", "--c-y", "--c-g", "--c-k", "--c-b", "--c-m"];

export function LookPage() {
  const t = useText();
  const terminal = useStore((state) => state.settings.terminal);
  const change = (part: Partial<TerminalSettings>) =>
    changeSettings((settings) => ({ ...settings, terminal: { ...settings.terminal, ...part } }));
  const colors = t("ธีมสี", "Colours");
  const styles = t("แบบของ prompt", "Prompt style");
  const times = t("เวลาข้างคำสั่ง", "Time beside commands");
  const branch = t("git branch ของโฟลเดอร์", "Git branch of the folder");
  const results = t("บอกว่าคำสั่งสำเร็จหรือไม่", "Show if a command worked");
  const resultDetails: Record<CommandResults, string> = {
    off: t("แสดงแค่เวลา", "Only times are shown"),
    local: t(
      "ใช้กับเทอร์มินัลของเครื่องนี้ที่เปิดใหม่ โดยไม่ส่งอะไรไปที่เซิร์ฟเวอร์",
      "For new terminals on this computer. Nothing is sent to servers.",
    ),
    all: t(
      "บนเซิร์ฟเวอร์ที่ใช้ bash โปรแกรมพิมพ์คำสั่งตั้งค่า 1 บรรทัดให้เองตอนเชื่อมต่อ แล้วลบออกจากจอและประวัติ ไม่แก้ไฟล์",
      "On servers that use bash, the app types one setup line when it connects, then removes it from the screen and history. No files change.",
    ),
  };
  return (
    <section className="page">
      <div className="lk">
        <div className="col" style={{ gap: 22, minWidth: 0 }}>
          <div className="row" style={{ gap: 14 }}>
            <button className="btn" onClick={() => set({ screen: "settings" })}>
              <Settings size={16} />
              {t("ตั้งค่า", "Settings")}
            </button>
            <h1>{t("หน้าตาเทอร์มินัล", "Terminal look")}</h1>
          </div>
          <div className="col" style={{ gap: 10 }}>
            <h2>{colors}</h2>
            <div className="ths" role="group" aria-label={colors}>
              {THEMES.map(({ id, name }) => (
                <button
                  key={id}
                  className={`th ${id === terminal.theme ? "on" : ""}`}
                  aria-pressed={id === terminal.theme}
                  onClick={() => change({ theme: id })}
                >
                  <span className="thp mono" style={themeVariables(id) as CSSProperties}>
                    <span>
                      <Command text="ls -la /srv" colored />
                    </span>
                    <span className="thd">
                      {SWATCHES.map((color) => (
                        <i key={color} style={{ background: `var(${color})` }} />
                      ))}
                    </span>
                  </span>
                  <b>{id === "nex" ? t("Nex ตามธีมโปรแกรม", "Nex (app theme)") : name}</b>
                </button>
              ))}
            </div>
          </div>
          <div className="col" style={{ gap: 10 }}>
            <div>
              <h2>{styles}</h2>
              <p className="mut" style={{ fontSize: 12.5 }}>
                {t(
                  "โปรแกรมวาดทับ prompt เดิมบนจอเท่านั้น ไม่ต้องติดตั้งอะไรบนเซิร์ฟเวอร์ และข้อความที่คัดลอกยังเหมือนเดิม",
                  "Drawn over the original prompt on screen only. Nothing to install on the server, and copied text stays the same.",
                )}
              </p>
            </div>
            <div className="prs" role="group" aria-label={styles}>
              {(
                [
                  ["ribbon", t("แถบ", "Ribbon")],
                  ["pills", t("ป้าย", "Pills")],
                  ["plain", t("เรียบ", "Plain")],
                  ["raw", t("ของเซิร์ฟเวอร์", "As the server sends it")],
                ] as const
              ).map(([style, name]) => (
                <button
                  key={style}
                  className={`prb ${style === terminal.promptStyle ? "on" : ""}`}
                  aria-pressed={style === terminal.promptStyle}
                  onClick={() => change({ promptStyle: style })}
                >
                  <span className="prv prod mono" style={themeVariables(terminal.theme) as CSSProperties}>
                    <Prompt text="deploy@web-01:~/shop$ " style={style} />
                  </span>
                  <b>{name}</b>
                </button>
              ))}
            </div>
          </div>
          <div className="col">
            <Setting
              name={times}
              detail={t(
                "ใช้เวลากี่วินาที และรันเมื่อไร วัดจากเครื่องคุณ",
                "How long it took and when it ran, measured on your computer",
              )}
            >
              <Switch label={times} on={terminal.showTimes} onChange={(showTimes) => change({ showTimes })} />
            </Setting>
            <Setting
              name={branch}
              detail={t("อ่านผ่านช่องแยก ไม่พิมพ์อะไรในเทอร์มินัล", "Read over a separate channel, never typed in the terminal")}
            >
              <Switch label={branch} on={terminal.showBranch} onChange={(showBranch) => change({ showBranch })} />
            </Setting>
            <Setting name={results} detail={resultDetails[terminal.commandResults]}>
              <Segments
                label={results}
                value={terminal.commandResults}
                options={[
                  ["off", t("ปิด", "Off")],
                  ["local", t("เครื่องนี้", "This computer")],
                  ["all", t("ทุกเครื่อง", "All")],
                ]}
                onChange={(commandResults) => change({ commandResults })}
              />
            </Setting>
          </div>
        </div>
        <Preview terminal={terminal} />
      </div>
    </section>
  );
}
