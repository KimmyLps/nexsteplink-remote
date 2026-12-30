// One encrypted file with everything the user set up, for another computer.
import { Check, FolderOpen, KeyRound, LockKeyhole, Settings } from "lucide-react";
import { useEffect, useState, type FormEvent } from "react";
import type { BackupChoice } from "../ipc/bindings/BackupChoice";
import type { BackupClash } from "../ipc/bindings/BackupClash";
import type { BackupHolds } from "../ipc/bindings/BackupHolds";
import type { BackupPreview } from "../ipc/bindings/BackupPreview";
import type { BackupSection } from "../ipc/bindings/BackupSection";
import type { ClashChange } from "../ipc/bindings/ClashChange";
import { asAppError, ipc } from "../ipc/client";
import {
  BACKUP_SECTIONS,
  clashName,
  fieldName,
  isStrongPassphrase,
  MIN_PASSPHRASE,
  passphraseStrength,
  sectionCount,
  sectionText,
  todoLines,
} from "../lib/backup";
import { ENVIRONMENTS } from "../lib/format";
import { errorText } from "../state/errors";
import { importBackup, undoImport } from "../state/move";
import { set, tr, useText } from "../state/store";
import { authName } from "./names";
import { Segments } from "./parts";

type Tab = "out" | "in";

export function MovePage() {
  const t = useText();
  const [tab, setTab] = useState<Tab>("out");
  return (
    <section className="page">
      <div className="col" style={{ width: "100%", maxWidth: 820, gap: 20 }}>
        <div className="row" style={{ gap: 14, flexWrap: "wrap" }}>
          <button className="btn" onClick={() => set({ screen: "settings" })}>
            <Settings size={15} />
            {t("ตั้งค่า", "Settings")}
          </button>
          <h1 className="grow">{t("สำรองและย้ายเครื่อง", "Back up and move")}</h1>
          <Segments<Tab>
            label={t("ทำอะไร", "What to do")}
            value={tab}
            options={[
              ["out", t("สำรองจากเครื่องนี้", "Back up this computer")],
              ["in", t("นำเข้าจากไฟล์", "Import from a file")],
            ]}
            onChange={setTab}
          />
        </div>
        {tab === "out" ? <Export /> : <Import />}
      </div>
    </section>
  );
}

function CheckBox({ on, label, onFlip }: { on: boolean; label: string; onFlip: () => void }) {
  return (
    <button type="button" className={`cb ${on ? "on" : ""}`} role="checkbox" aria-checked={on} aria-label={label} onClick={onFlip}>
      {on && <Check size={13} strokeWidth={3} />}
    </button>
  );
}

/* Out */

interface Saved {
  path: string;
  holds: BackupHolds[];
  withSecrets: boolean;
}

function Export() {
  const t = useText();
  const [holds, setHolds] = useState<BackupHolds[]>([]);
  const [left, setLeft] = useState<BackupSection[]>([]);
  const [withSecrets, setWithSecrets] = useState(false);
  const [passphrase, setPassphrase] = useState("");
  const [again, setAgain] = useState("");
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState<Saved | null>(null);
  useEffect(() => {
    void ipc.moveHolds().then(setHolds, () => {});
  }, []);
  if (saved) return <SavedFile saved={saved} onAgain={() => setSaved(null)} />;
  const chosen = BACKUP_SECTIONS.filter((section) => !left.includes(section));
  const count = (section: BackupSection) => holds.find((one) => one.section === section)?.count ?? 0;
  const length = [...passphrase].length;
  const isStrong = isStrongPassphrase(passphrase);
  const strength = Math.max(passphrase ? 1 : 0, passphraseStrength(passphrase));
  const word = !passphrase
    ? t("อย่างน้อย 12 ตัวอักษร ใช้ประโยคที่จำง่ายก็ได้", "At least 12 characters. A sentence you can remember works well.")
    : length < MIN_PASSPHRASE
      ? t(`ขาดอีก ${MIN_PASSPHRASE - length} ตัวอักษร`, `${MIN_PASSPHRASE - length} more characters needed`)
      : isStrong
        ? t("แข็งแรงพอ", "Strong enough")
        : t("ยังเดาง่าย เพิ่มคำหรือตัวเลขอีก", "Still easy to guess. Add another word or a number.");
  const save = async (event: FormEvent) => {
    event.preventDefault();
    if (!isStrong) return setError(t("ตั้งรหัสให้แข็งแรงกว่านี้ก่อน", "Choose a stronger passphrase first"));
    if (passphrase !== again) return setError(t("รหัสสองช่องไม่ตรงกัน", "The two passphrases do not match"));
    setError("");
    setBusy(true);
    try {
      const day = new Date().toLocaleDateString("sv-SE");
      const path = await ipc.exportMove(chosen, withSecrets, passphrase, `nex-remote-${day}.nexbackup`);
      if (path !== null) {
        setPassphrase("");
        setAgain("");
        setSaved({ path, withSecrets, holds: holds.filter(({ section }) => chosen.includes(section)) });
      }
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    }
    setBusy(false);
  };
  const type = (change: (value: string) => void) => (event: { target: { value: string } }) => {
    change(event.target.value);
    setError("");
  };
  const secretsLabel = t("ใส่รหัสผ่านและ token ด้วย", "Include passwords and tokens");
  return (
    <form className="col" style={{ gap: 20 }} onSubmit={(event) => void save(event)}>
      <div className="col">
        {BACKUP_SECTIONS.map((section) => {
          const { name, detail } = sectionText(section, t);
          const isOn = !left.includes(section);
          return (
            <div key={section} className="kv bki">
              <CheckBox on={isOn} label={name} onFlip={() => setLeft(isOn ? [...left, section] : left.filter((one) => one !== section))} />
              <span className="nmh grow">
                <b>{name}</b>
                <span className="mut hst">{detail}</span>
              </span>
              <span className="mut" style={{ whiteSpace: "nowrap" }}>
                {sectionCount(section, count(section), t)}
              </span>
            </div>
          );
        })}
      </div>
      <div className="box col" style={{ gap: 10 }}>
        <div className="kv" style={{ alignItems: "flex-start" }}>
          <CheckBox on={withSecrets} label={secretsLabel} onFlip={() => setWithSecrets(!withSecrets)} />
          <span className="nmh grow">
            <b>{secretsLabel}</b>
            <span className="mut hst" style={{ lineHeight: 1.5 }}>
              {t(
                "รหัสผ่านเซิร์ฟเวอร์ token ของ Rancher ลิงก์ของแชต และคำตอบที่จำไว้ ไม่ติ๊กก็ย้ายได้ แค่ต้องใส่ใหม่ในเครื่องใหม่",
                "Server passwords, the Rancher token, chat links and remembered answers. You can move without them and enter them again on the new computer.",
              )}
            </span>
          </span>
        </div>
        {withSecrets && (
          <p className="y">
            {t(
              "ใครมีทั้งไฟล์และรหัสของไฟล์ จะเข้าเซิร์ฟเวอร์ของคุณได้ อย่าส่งสองอย่างนี้ทางเดียวกัน",
              "Anyone with both the file and its passphrase can get into your servers. Never send the two the same way.",
            )}
          </p>
        )}
        <p className="mut row" style={{ alignItems: "flex-start" }}>
          <KeyRound size={16} style={{ flex: "none", marginTop: 2 }} />
          <span>
            {t(
              "ไฟล์คีย์ SSH และรหัสของคีย์ไม่ถูกใส่ทุกกรณี คัดลอกไปเอง หรือสร้างคีย์ใหม่ในเครื่องใหม่",
              "SSH key files and their passphrases are never included. Copy the keys yourself, or create new ones on the new computer.",
            )}
          </span>
        </p>
      </div>
      <div className="col" style={{ gap: 10 }}>
        <h2>{t("ตั้งรหัสสำหรับเปิดไฟล์", "Passphrase for the file")}</h2>
        <div className="two">
          <label className="fld">
            {t("รหัส", "Passphrase")}
            <input className="inp" type="password" autoComplete="new-password" value={passphrase} onChange={type(setPassphrase)} />
          </label>
          <label className="fld">
            {t("ใส่อีกครั้ง", "Once more")}
            <input className="inp" type="password" autoComplete="new-password" value={again} onChange={type(setAgain)} />
          </label>
        </div>
        <div className="row" style={{ gap: 12 }}>
          <span className="pwb" aria-hidden="true">
            {[1, 2, 3, 4].map((bar) => (
              <i key={bar} className={bar <= strength ? (isStrong ? "o" : "w") : ""} />
            ))}
          </span>
          <span className="mut" role="status">{word}</span>
        </div>
        <p>
          {t(
            "ลืมรหัสนี้แล้วเปิดไฟล์ไม่ได้อีก ไม่มีใครกู้ให้ได้ รวมถึงเราด้วย",
            "If you forget it, the file cannot be opened again. Nobody can recover it, us included.",
          )}
        </p>
      </div>
      {error && <p className="err" role="alert">{error}</p>}
      <div className="row">
        <button className="btn pri" disabled={isBusy || !chosen.length}>
          <LockKeyhole size={15} />
          {isBusy ? t("กำลังเข้ารหัส", "Encrypting") : t("บันทึกไฟล์", "Save the file")}
        </button>
      </div>
    </form>
  );
}

function SavedFile({ saved, onAgain }: { saved: Saved; onAgain: () => void }) {
  const t = useText();
  return (
    <div className="col" style={{ gap: 14 }}>
      <div className="row" style={{ gap: 10 }}>
        <i className="led ready" />
        <h2 style={{ fontSize: 18 }}>{t("บันทึกไฟล์แล้ว", "File saved")}</h2>
      </div>
      <div className="fp mono">{saved.path}</div>
      <div className="col">
        {saved.holds.filter(({ section, count }) => count > 0 || section === "look").map(({ section, count }) => (
          <div key={section} className="kv">
            <span className="grow">{sectionText(section, t).name}</span>
            <span className="mut">{sectionCount(section, count, t)}</span>
          </div>
        ))}
      </div>
      <p>
        {saved.withSecrets
          ? t("มีรหัสผ่านและ token อยู่ในไฟล์นี้ ลบไฟล์เมื่อย้ายเสร็จ", "This file holds passwords and tokens. Delete it once you have moved.")
          : t("ไม่มีรหัสผ่านหรือ token ในไฟล์นี้", "There are no passwords or tokens in this file")}
      </p>
      <div className="col" style={{ gap: 6 }}>
        <h2>{t("ในเครื่องใหม่", "On the new computer")}</h2>
        <ol className="how">
          <li>{t("ติดตั้ง Nex Remote แล้วคัดลอกไฟล์นี้ไป", "Install Nex Remote and copy this file over")}</li>
          <li>{t("เปิด ตั้งค่า แล้วเลือก สำรองและย้ายเครื่อง", "Open Settings, then Back up and move")}</li>
          <li>{t("เลือก นำเข้าจากไฟล์ แล้วใส่รหัสเดิม", "Choose Import from a file and enter the same passphrase")}</li>
        </ol>
      </div>
      <div className="row">
        <button className="btn" onClick={onAgain}>{t("สำรองอีกครั้ง", "Back up again")}</button>
      </div>
    </div>
  );
}

/* In */

function Import() {
  const t = useText();
  const [file, setFile] = useState<string | null>(null);
  const [passphrase, setPassphrase] = useState("");
  const [preview, setPreview] = useState<BackupPreview | null>(null);
  const [choices, setChoices] = useState<Record<string, BackupChoice>>({});
  const [done, setDone] = useState<BackupPreview | null>(null);
  const [isBusy, setBusy] = useState(false);
  const [error, setError] = useState("");
  // The open file holds passwords, so it doesn't outlive the page.
  useEffect(() => () => void ipc.closeMove().catch(() => {}), []);

  const attempt = async (work: () => Promise<void>) => {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    }
    setBusy(false);
  };
  const choose = () =>
    void attempt(async () => {
      const name = await ipc.chooseMove();
      if (name === null) return;
      setFile(name);
      setPreview(null);
      setPassphrase("");
      setDone(null);
    });
  const open = (event: FormEvent) => {
    event.preventDefault();
    void attempt(async () => {
      try {
        setPreview(await ipc.openMove(passphrase));
        setChoices({});
      } finally {
        setPassphrase("");
      }
    });
  };
  const decide = (next: Record<string, BackupChoice>) => {
    setChoices(next);
    void attempt(async () => setPreview(await ipc.previewMove(next)));
  };
  const cancel = () => {
    void ipc.closeMove().catch(() => {});
    setFile(null);
    setPreview(null);
    setError("");
  };
  const take = () =>
    void attempt(async () => {
      await importBackup(choices);
      setDone(preview);
      setFile(null);
      setPreview(null);
    });
  const problem = error && (
    <p className="err" role="alert">
      {error}
    </p>
  );

  if (done) return <Done preview={done} onMore={() => setDone(null)} />;
  if (!file) {
    return (
      <div className="empt" style={{ padding: "8px 0" }}>
        <h2>{t("เลือกไฟล์ .nexbackup จากเครื่องเดิม", "Choose the .nexbackup file from the old computer")}</h2>
        <p>
          {t(
            "จะแสดงให้ดูก่อนว่ามีอะไรเพิ่มหรือไม่ตรงกัน แล้วค่อยกดนำเข้า ของในเครื่องนี้ไม่ถูกลบ",
            "You see what is new and what differs before anything is imported. Nothing on this computer is deleted.",
          )}
        </p>
        {problem}
        <div className="row">
          <button className="btn pri" disabled={isBusy} onClick={choose}>
            <FolderOpen size={15} />
            {t("เลือกไฟล์", "Choose file")}
          </button>
        </div>
      </div>
    );
  }
  if (!preview) {
    return (
      <form className="col" style={{ gap: 12, maxWidth: 460 }} onSubmit={open}>
        <div className="row" style={{ flexWrap: "wrap" }}>
          <span className="mono" style={{ overflowWrap: "anywhere" }}>{file}</span>
          <button type="button" className="btn ghost" style={{ height: 28 }} onClick={choose}>
            {t("เลือกไฟล์อื่น", "Choose another file")}
          </button>
        </div>
        <label className="fld">
          {t("รหัสของไฟล์นี้", "Passphrase of this file")}
          <input
            key={error}
            className="inp"
            type="password"
            autoComplete="off"
            autoFocus
            value={passphrase}
            onChange={(event) => setPassphrase(event.target.value)}
          />
        </label>
        {problem}
        <div className="row">
          <button className="btn pri" disabled={!passphrase || isBusy}>
            <LockKeyhole size={15} />
            {t("เปิดไฟล์", "Open the file")}
          </button>
          {isBusy && <span className="mut" role="status">{t("กำลังถอดรหัส", "Decrypting")}</span>}
        </div>
      </form>
    );
  }
  const { clashes, counts } = preview;
  const left = clashes.filter(({ id }) => !choices[id]).length;
  const isEmpty = !counts.length;
  const chooseAll = (choice: BackupChoice) => decide(Object.fromEntries(clashes.map(({ id }) => [id, choice])));
  return (
    <>
      <p className="mut">
        {t("สำรองไว้เมื่อ", "Backed up on")} {new Date(preview.madeAt).toLocaleString(t("th-TH", "en-GB"), { dateStyle: "long", timeStyle: "short" })}
      </p>
      <Counts preview={preview} />
      {isEmpty && <p>{t("ไม่มีอะไรในไฟล์นี้ให้นำเข้า", "There is nothing in this file to import")}</p>}
      {clashes.length > 0 && (
        <div className="col" style={{ gap: 8 }}>
          <div className="row" style={{ flexWrap: "wrap" }}>
            <h2 className="grow">{t("ไม่ตรงกับของเครื่องนี้", "Different from this computer")}</h2>
            {clashes.length > 2 && (
              <>
                <button className="btn ghost" onClick={() => chooseAll("mine")}>{t("ใช้ของเครื่องนี้ทั้งหมด", "Keep all of mine")}</button>
                <button className="btn ghost" onClick={() => chooseAll("file")}>{t("ใช้จากไฟล์ทั้งหมด", "Use the file for all")}</button>
              </>
            )}
          </div>
          {clashes.map((clash) => (
            <Clash key={clash.id} clash={clash} choice={choices[clash.id]} onChoose={(choice) => decide({ ...choices, [clash.id]: choice })} />
          ))}
        </div>
      )}
      <Todo preview={preview} />
      {problem}
      <div className="row">
        <button className="btn pri" disabled={left > 0 || isBusy || isEmpty} onClick={take}>
          {left > 0 ? t("เลือกรายการที่ไม่ตรงกันก่อน", "Choose for the ones that differ") : t("นำเข้า", "Import")}
        </button>
        <button className="btn" onClick={cancel}>{t("ยกเลิก", "Cancel")}</button>
      </div>
    </>
  );
}

function Counts({ preview }: { preview: BackupPreview }) {
  const t = useText();
  return (
    <div className="col">
      {preview.counts.map(({ section, added, same, different }) => {
        const parts = [
          added && t(`เพิ่ม ${added}`, `adds ${added}`),
          same && (added || different ? t(`ตรงกัน ${same}`, `${same} the same`) : t("ตรงกันทั้งหมด", "same as here")),
          different && t(`ไม่ตรงกัน ${different}`, `${different} different`),
        ].filter(Boolean);
        return (
          <div key={section} className="kv">
            <b className="grow" style={{ fontWeight: 600 }}>{sectionText(section, t).name}</b>
            <span className="mut">{parts.join(t(" ", ", "))}</span>
          </div>
        );
      })}
    </div>
  );
}

function Todo({ preview }: { preview: BackupPreview }) {
  const t = useText();
  const lines = todoLines(preview.todo, t);
  if (!lines.length) return null;
  return (
    <div className="col" style={{ gap: 6 }}>
      <h2>{t("ต้องทำต่อหลังนำเข้า", "Still to do afterwards")}</h2>
      <ul className="how">
        {lines.map((line) => (
          <li key={line}>{line}</li>
        ))}
      </ul>
    </div>
  );
}

function valueText({ field }: ClashChange, value: string): string {
  if (!value) return tr("ไม่มี", "None");
  if (field === "environment") return ENVIRONMENTS[value as keyof typeof ENVIRONMENTS]?.name ?? value;
  if (field === "signIn") return authName(value as Parameters<typeof authName>[0]);
  return value;
}

function Clash({ clash, choice, onChoose }: { clash: BackupClash; choice: BackupChoice | undefined; onChoose: (choice: BackupChoice) => void }) {
  const t = useText();
  const name = clashName(clash, t);
  const options: [BackupChoice, string][] = [
    ["mine", t("ใช้ของเครื่องนี้", "Keep mine")],
    ["file", t("ใช้จากไฟล์", "Use the file")],
  ];
  if (clash.kind === "server") options.push(["both", t("เก็บทั้งสอง", "Keep both")]);
  return (
    <div className="box col" style={{ gap: 9 }}>
      <b style={{ fontWeight: 600 }}>{name}</b>
      {clash.changes.map((change) => (
        <div key={`${change.part ?? ""} ${change.field}`} className="col" style={{ gap: 3 }}>
          <span>{[change.part, fieldName(change.field, t)].filter(Boolean).join(" ")}</span>
          <div className="cmpg" style={{ whiteSpace: "pre-wrap" }}>
            <span className="mut">{t("เครื่องนี้", "Here")}</span>
            <span className="mono">{valueText(change, change.here)}</span>
            <span className="mut">{t("ในไฟล์", "In the file")}</span>
            <span className="mono">{valueText(change, change.file)}</span>
          </div>
        </div>
      ))}
      <div className="seg" style={{ alignSelf: "flex-start" }} role="group" aria-label={name}>
        {options.map(([value, label]) => (
          <button key={value} className={choice === value ? "on" : ""} aria-pressed={choice === value} onClick={() => onChoose(value)}>
            {label}
          </button>
        ))}
      </div>
    </div>
  );
}

function Done({ preview, onMore }: { preview: BackupPreview; onMore: () => void }) {
  const t = useText();
  return (
    <div className="col" style={{ gap: 14 }}>
      <div className="row" style={{ gap: 10 }}>
        <i className="led ready" />
        <h2 style={{ fontSize: 18 }}>{t("นำเข้าแล้ว", "Imported")}</h2>
      </div>
      <Counts preview={preview} />
      <Todo preview={preview} />
      <p className="mut">
        {t(
          "ย้อนกลับได้จนกว่าจะปิดโปรแกรมหรือนำเข้าอีกครั้ง",
          "You can go back until the app closes or you import again.",
        )}
      </p>
      <div className="row">
        <button className="btn pri" onClick={() => set({ screen: "servers" })}>{t("ไปหน้าเซิร์ฟเวอร์", "Go to Servers")}</button>
        <button
          className="btn"
          onClick={() => {
            undoImport();
            onMore();
          }}
        >
          {t("ย้อนกลับเป็นก่อนนำเข้า", "Undo the import")}
        </button>
      </div>
    </div>
  );
}
