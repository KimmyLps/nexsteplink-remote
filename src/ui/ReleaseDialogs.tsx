import { ArrowDown, ArrowUp, FileInput, X } from "lucide-react";
import { useState } from "react";
import { changeTrack, FIRST_ENVIRONMENTS, hasSameNames, MORE_ENVIRONMENTS, moved, newStep, stepHint, stepTitle, TEMPLATES, templateSteps, type StepKind, type TemplateId } from "../lib/release";
import { importSetup, newSetup } from "../state/release";
import { get, set, useText, type Dialog } from "../state/store";
import { CloseButton, IconButton, Modal } from "./parts";

const KINDS: StepKind[] = ["pull", "build", "push", "command", "ask", "deploy"];
const DOTS: Record<StepKind, string> = { pull: "pull", command: "test", build: "build", push: "push", deploy: "deploy", ask: "ask" };

export function NewReleaseDialog({ from }: { from: Extract<Dialog, { kind: "newRelease" }>["from"] }) {
  const t = useText();
  if (from === "environments") return <EnvironmentsDialog />;
  const title = t("ออกเวอร์ชันแบบไหน", "How do you release?");
  const texts: Record<TemplateId, [string, string]> = {
    environments: [
      t("Build แยกแต่ละสภาพแวดล้อม", "Build again for each environment"),
      t(
        "เช่น Dev, UAT และ Production แต่ละที่มีโฟลเดอร์ branch และชื่อ image ของตัวเอง กดออกคนละรอบ",
        "Such as Dev, UAT and Production. Each has its own folder, branch and image name, and is released separately",
      ),
    ],
    usual: [
      t("Build แล้ว deploy", "Build, then deploy"),
      t("ดึงโค้ด build push แล้วเปลี่ยนเวอร์ชันใน Rancher", "Pull, build, push, then change the version in Rancher"),
    ],
    path: [
      t("ผ่าน Dev และ Staging ก่อน", "Through Dev and Staging first"),
      t(
        "ไล่ทีละสภาพแวดล้อม ใช้ image เดิม หรือ build ใหม่ถ้าแต่ละที่ใช้คนละชื่อ",
        "One environment at a time, with the same image, or built again where the name differs",
      ),
    ],
    pick: [
      t("มี image อยู่แล้ว", "The image already exists"),
      t("เลือก image จากเครื่อง build แล้วส่งขึ้น registry และ deploy", "Pick one from the build machine, push it and deploy"),
    ],
    empty: [t("เริ่มจากว่าง", "Start empty"), t("เลือกทุกขั้นตอนเอง", "Choose every step yourself")],
  };
  const pick = (id: TemplateId) => {
    if (id === "environments") set({ dialog: { kind: "newRelease", from: "environments" } });
    else newSetup(id, [""]);
  };
  return (
    <Modal label={title} width={680}>
      <Head title={title} />
      <div className="col" style={{ padding: "4px 24px 22px", gap: 14, overflow: "auto" }}>
        <div className="col" style={{ gap: 8 }}>
          {TEMPLATES.map((id, index) => (
            <button key={id} className="rtp" data-autofocus={index === 0 || undefined} onClick={() => pick(id)}>
              <b>{texts[id][0]}</b>
              <span className="mut">{texts[id][1]}</span>
              <span className="rtd mono">
                {templateSteps(id, "").steps.map(({ kind }, step) => (
                  <i key={step}>{DOTS[kind]}</i>
                ))}
              </span>
            </button>
          ))}
        </div>
        <div className="row" style={{ flexWrap: "wrap" }}>
          <span className="grow mut" style={{ minWidth: 240 }}>
            {t("แก้ เพิ่ม หรือสลับขั้นตอนได้ภายหลังทุกแบบ", "Every one can be changed, extended or reordered later")}
          </span>
          <button className="btn" onClick={() => void importSetup()}>
            <FileInput size={15} />
            {t("นำเข้าไฟล์จากทีม", "Import a file from the team")}
          </button>
        </div>
      </div>
    </Modal>
  );
}

function Head({ title }: { title: string }) {
  return (
    <div className="row" style={{ padding: "18px 18px 12px 24px" }}>
      <h1 className="grow">{title}</h1>
      <CloseButton />
    </div>
  );
}

function EnvironmentsDialog() {
  const t = useText();
  const [rows, setRows] = useState(() => FIRST_ENVIRONMENTS.map((name) => ({ key: crypto.randomUUID(), name })));
  const [error, setError] = useState("");
  const change = (next: typeof rows) => {
    setRows(next);
    setError("");
  };
  const used = rows.map(({ name }) => name.trim().toLowerCase());
  const more = [...MORE_ENVIRONMENTS.filter((name) => !used.includes(name.toLowerCase())), ""];
  const finish = () => {
    if (used.some((name) => !name)) return setError(t("ใส่ชื่อให้ครบทุกแถว", "Give every row a name"));
    if (hasSameNames(used)) return setError(t("มีชื่อซ้ำกัน", "Two rows have the same name"));
    newSetup("environments", rows.map(({ name }) => name.trim()));
  };
  const title = t("มีสภาพแวดล้อมอะไรบ้าง", "Which environments do you have?");
  return (
    <Modal label={title} width={680}>
      <Head title={title} />
      <form
        className="col"
        style={{ padding: "0 24px 22px", gap: 14, overflow: "auto" }}
        onSubmit={(event) => {
          event.preventDefault();
          finish();
        }}
      >
        <p className="mut">
          {t("เรียงจากที่ทดสอบก่อนไปหลัง เปลี่ยนชื่อและลำดับได้ภายหลัง", "In the order you test them. Names and order can be changed later.")}
        </p>
        <div className="col" style={{ gap: 6 }}>
          {rows.map(({ key, name }, index) => (
            <div key={key} className="row" style={{ gap: 4 }}>
              <span className="mut mono" style={{ width: 20 }}>{index + 1}</span>
              <input
                className="inp grow"
                spellCheck={false}
                maxLength={60}
                value={name}
                aria-label={t(`ชื่อที่ ${index + 1}`, `Name ${index + 1}`)}
                onChange={(event) => change(rows.map((row) => (row.key === key ? { key, name: event.target.value } : row)))}
              />
              <IconButton label={t(`เลื่อน ${name} ขึ้น`, `Move ${name} up`)} disabled={index === 0} onClick={() => change(moved(rows, index, -1))}>
                <ArrowUp size={16} />
              </IconButton>
              <IconButton label={t(`เลื่อน ${name} ลง`, `Move ${name} down`)} disabled={index === rows.length - 1} onClick={() => change(moved(rows, index, 1))}>
                <ArrowDown size={16} />
              </IconButton>
              <IconButton label={t(`เอา ${name} ออก`, `Remove ${name}`)} disabled={rows.length < 2} onClick={() => change(rows.filter((row) => row.key !== key))}>
                <X size={16} />
              </IconButton>
            </div>
          ))}
        </div>
        <div className="row" style={{ flexWrap: "wrap", gap: 6 }}>
          <span className="mut">{t("เพิ่ม", "Add")}</span>
          {more.map((name) => (
            <button key={name} type="button" className="chip tagc" onClick={() => change([...rows, { key: crypto.randomUUID(), name }])}>
              {name || t("ชื่ออื่น", "Another name")}
            </button>
          ))}
        </div>
        <div className="row">
          <span className="grow err" role="alert">{error}</span>
          <button type="button" className="btn" onClick={() => set({ dialog: { kind: "newRelease", from: "templates" } })}>
            {t("ย้อนกลับ", "Back")}
          </button>
          <button className="btn pri">{t("ไปตั้งค่าแต่ละที่", "Set up each one")}</button>
        </div>
      </form>
    </Modal>
  );
}

export function NewStepDialog() {
  const t = useText();
  const title = t("เพิ่มขั้นตอน", "Add a step");
  const add = (kind: StepKind) => {
    const draft = get().releaseDraft;
    if (!draft) return;
    const { steps } = draft.tracks[draft.at]!;
    set({ dialog: null, releaseDraft: { ...changeTrack(draft, { steps: [...steps, newStep(kind)] }), openStep: steps.length } });
  };
  const later: [string, string][] = [
    [t("รอผลจาก CI", "Wait for CI"), "GitHub Actions, GitLab CI, Jenkins"],
    [t("เลือก tag จาก registry", "Pick a tag from the registry"), "Docker Hub, Harbor, GitLab, ECR"],
    [t("Deploy ไป Kubernetes โดยไม่ผ่าน Rancher", "Deploy to Kubernetes without Rancher"), "kubeconfig"],
    [t("แก้ค่าใน Helm", "Change Helm values"), "Helm"],
    [t("Commit เวอร์ชันลง Git", "Commit the version to Git"), "Fleet, Argo CD"],
  ];
  return (
    <Modal label={title} width={680}>
      <Head title={title} />
      <div className="col" style={{ padding: "0 24px 22px", gap: 14, overflow: "auto" }}>
        <div className="rks">
          {KINDS.map((kind, index) => (
            <button key={kind} className="rtp" data-autofocus={index === 0 || undefined} onClick={() => add(kind)}>
              <b>{stepTitle(kind, t)}</b>
              <span className="mut">{stepHint(kind, t)}</span>
            </button>
          ))}
        </div>
        <div className="col" style={{ gap: 6 }}>
          <h2>{t("จะเพิ่มในรอบถัดไป", "Coming in a later round")}</h2>
          {later.map(([name, detail]) => (
            <div key={detail} className="row mut" style={{ minHeight: 26 }}>
              <span className="grow">{name}</span>
              <span style={{ fontSize: 12.5 }}>{detail}</span>
            </div>
          ))}
        </div>
      </div>
    </Modal>
  );
}
