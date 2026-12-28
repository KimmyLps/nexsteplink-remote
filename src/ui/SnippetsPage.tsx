import { Pencil, Plus, Star, Trash2, X } from "lucide-react";
import { useState, type FormEvent } from "react";
import type { Snippet } from "../ipc/bindings/Snippet";
import type { SnippetInput } from "../ipc/bindings/SnippetInput";
import { asAppError, ipc } from "../ipc/client";
import { fillVariables, isMissingValues, variablesIn } from "../lib/snippets";
import { insertCommand, runCommand } from "../state/commands";
import { attempt, errorText } from "../state/errors";
import { serverName, snippetTarget } from "../state/sessions";
import { ask, get, set, tr, useStore, useText } from "../state/store";
import { CloseButton, closeOverlays, IconButton, Modal } from "./parts";

function sorted(snippets: Snippet[]): Snippet[] {
  return [...snippets].sort((a, b) => Number(b.isFavorite) - Number(a.isFavorite) || a.name.localeCompare(b.name));
}

function newSnippet(): void {
  set({ dialog: { kind: "snippet", snippet: null } });
}

function useChosenSnippet() {
  const snippets = useStore((state) => state.snippets);
  const chosen = useStore((state) => state.selectedSnippet);
  const values = useStore((state) => state.snippetValues);
  const snippet = snippets.find((snippet) => snippet.id === chosen) ?? sorted(snippets)[0];
  return {
    snippets: sorted(snippets),
    snippet,
    values,
    command: snippet ? fillVariables(snippet.commandText, values) : "",
    incomplete: !snippet || isMissingValues(snippet.commandText, values),
  };
}

function Variables({ snippet, values }: { snippet: Snippet; values: Record<string, string> }) {
  return variablesIn(snippet.commandText).map((name) => (
    <label key={name} className="fld">
      <span>{name}</span>
      <input
        className="inp mono"
        spellCheck={false}
        autoCapitalize="off"
        value={values[name] ?? ""}
        onChange={(event) => set({ snippetValues: { ...values, [name]: event.target.value } })}
      />
    </label>
  ));
}

function useTargetName(): { name: string; live: boolean } {
  // Re-render when the focused pane changes.
  useStore((state) => `${state.activeTab}${state.tabs.find((tab) => tab.id === state.activeTab)?.focus}`);
  const status = useStore(() => snippetTarget()?.status);
  const pane = snippetTarget();
  return { name: pane ? serverName(pane.serverId) : tr("เทอร์มินัล", "terminal"), live: status === "ready" };
}

export function SnippetsPage() {
  const t = useText();
  const { snippets, snippet, values, command, incomplete } = useChosenSnippet();
  const target = useTargetName();
  if (!snippet) {
    return (
      <section className="page">
        <h1>{t("คำสั่งที่บันทึก", "Snippets")}</h1>
        <div className="empty">
          <h2>{t("เก็บคำสั่งที่พิมพ์บ่อยไว้ใช้ซ้ำ", "Keep the commands you type often")}</h2>
          <p className="mut">
            {t("ใช้ ", "Use ")}
            <span className="mono">{"${service}"}</span>
            {t(
              " ในคำสั่ง แล้ว Nex Remote จะถามค่าก่อนใส่ในเทอร์มินัลให้",
              " in a command and Nex Remote asks for its value before inserting it in the terminal.",
            )}
          </p>
          <button className="btn pri" onClick={newSnippet}>
            <Plus size={15} />
            {t("บันทึกคำสั่งแรก", "Save your first command")}
          </button>
        </div>
      </section>
    );
  }
  const remove = () =>
    ask({
      title: t(`ลบ ${snippet.name}`, `Delete ${snippet.name}`),
      detail: t("คำสั่งนี้จะหายจากรายการ", "This command is removed from the list."),
      confirm: t("ลบ", "Delete"),
      dangerous: true,
      onConfirm: () =>
        void attempt(async () => {
          await ipc.deleteSnippet(snippet.id);
          set(({ snippets }) => ({ snippets: snippets.filter((other) => other.id !== snippet.id) }));
        }),
    });
  return (
    <>
      <section className="page" style={{ flex: "0 0 44%", paddingRight: 16 }}>
        <div className="row">
          <h1 className="grow">{t("คำสั่งที่บันทึก", "Snippets")}</h1>
          <button className="btn" onClick={newSnippet}>
            <Plus size={15} />
            {t("เพิ่มคำสั่ง", "Add snippet")}
          </button>
        </div>
        <div className="col" style={{ gap: 2 }}>
          {snippets.map((item) => (
            <button
              key={item.id}
              className={`it ${item.id === snippet.id ? "on" : ""}`}
              style={{ padding: "9px 12px" }}
              aria-pressed={item.id === snippet.id}
              onClick={() => set({ selectedSnippet: item.id })}
            >
              <span className={item.isFavorite ? "y" : "mut"}>
                <Star size={16} />
              </span>
              <span className="grow col" style={{ minWidth: 0 }}>
                <span className="cut" style={{ fontWeight: 600 }}>{item.name}</span>
                <span className="mono mut cut" style={{ fontSize: 12.5 }}>{item.commandText}</span>
              </span>
              <span className="mut">{item.category}</span>
            </button>
          ))}
        </div>
      </section>
      <section className="page" style={{ borderLeft: "1px solid var(--line)" }}>
        <div className="col" style={{ gap: 4 }}>
          <div className="row">
            <h1 className="grow">{snippet.name}</h1>
            <IconButton label={t("แก้ไข", "Edit")} onClick={() => set({ dialog: { kind: "snippet", snippet } })}>
              <Pencil size={16} />
            </IconButton>
            <IconButton label={t("ลบ", "Delete")} onClick={remove}>
              <Trash2 size={16} />
            </IconButton>
          </div>
          <p className="mut">{snippet.description}</p>
        </div>
        <div className="two">
          <Variables snippet={snippet} values={values} />
        </div>
        <div className="col" style={{ gap: 6 }}>
          <p className="mut">{t("คำสั่งที่จะได้", "Resulting command")}</p>
          <div className="fp mono" style={{ fontSize: 14, padding: 16, whiteSpace: "pre-wrap" }}>{command}</div>
        </div>
        <div className="row" style={{ flexWrap: "wrap" }}>
          <button className="btn pri" disabled={incomplete} onClick={() => insertCommand(command)}>
            {t(`ใส่ใน ${target.name}`, `Insert in ${target.name}`)}
          </button>
          <span className="mut">
            {incomplete
              ? t("ใส่ค่าให้ครบก่อน", "Fill in every value first")
              : t("จะรอให้คุณกด Enter เอง", "Waits for you to press Enter")}
          </span>
        </div>
      </section>
    </>
  );
}

/** Snippets beside the terminal. */
export function SnippetPanel() {
  const t = useText();
  const { snippets, snippet, values, command, incomplete } = useChosenSnippet();
  const target = useTargetName();
  return (
    <aside className="dock" aria-label={t("คำสั่งที่บันทึก", "Snippets")}>
      <div className="dh">
        <h2 className="grow">{t("คำสั่งที่บันทึก", "Snippets")}</h2>
        <IconButton label={t("เพิ่มคำสั่ง", "Add snippet")} onClick={newSnippet}>
          <Plus size={17} />
        </IconButton>
        <IconButton label={t("ปิดแผงนี้", "Close panel")} onClick={() => set({ dock: null })}>
          <X size={15} />
        </IconButton>
      </div>
      <div className="list">
        {!snippets.length && (
          <p className="mut" style={{ padding: 8 }}>
            {t("ยังไม่มีคำสั่งที่บันทึกไว้", "No saved commands yet")}
          </p>
        )}
        {snippets.map((item) => (
          <button
            key={item.id}
            className={`it ${item.id === snippet?.id ? "on" : ""}`}
            aria-pressed={item.id === snippet?.id}
            onClick={() => set({ selectedSnippet: item.id })}
          >
            <span className="grow col" style={{ minWidth: 0 }}>
              <span className="cut">{item.name}</span>
              <span className="mono mut cut" style={{ fontSize: 12 }}>{item.commandText}</span>
            </span>
          </button>
        ))}
      </div>
      {snippet && (
        <div className="foot">
          <Variables snippet={snippet} values={values} />
          <div className="fp mono" style={{ whiteSpace: "pre-wrap" }}>{command}</div>
          <button className="btn pri" disabled={incomplete || !target.live} onClick={() => insertCommand(command)}>
            {t(`ใส่ใน ${target.name}`, `Insert in ${target.name}`)}
          </button>
          <button className="btn" disabled={incomplete || !target.live} onClick={() => runCommand(command)}>
            {t("รันเลย", "Run now")}
          </button>
        </div>
      )}
    </aside>
  );
}

export function SnippetDialog({ snippet }: { snippet: Snippet | null }) {
  const t = useText();
  const [input, setInput] = useState<SnippetInput>(() =>
    snippet
      ? { ...snippet }
      : { name: "", description: null, commandText: "", category: null, isFavorite: false },
  );
  const [error, setError] = useState<string | null>(null);
  const change = (part: Partial<SnippetInput>) => {
    setInput({ ...input, ...part });
    setError(null);
  };
  const title = snippet ? t("แก้ไขคำสั่ง", "Edit snippet") : t("เพิ่มคำสั่ง", "Add snippet");
  const save = async () => {
    if (!input.name.trim()) return setError(t("ตั้งชื่อให้คำสั่งนี้", "Name this command"));
    if (!input.commandText.trim()) return setError(t("ใส่คำสั่งที่จะบันทึก", "Enter the command to save"));
    try {
      const saved = snippet ? await ipc.updateSnippet(snippet.id, input) : await ipc.createSnippet(input);
      const others = get().snippets.filter((other) => other.id !== saved.id);
      set({ snippets: [...others, saved], selectedSnippet: saved.id, dialog: null });
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    }
  };
  const submit = (event: FormEvent) => {
    event.preventDefault();
    void save();
  };
  return (
    <Modal label={title}>
      <form className="col" style={{ overflow: "auto", padding: "22px 24px", gap: 16 }} onSubmit={submit}>
        <div className="row">
          <h1 className="grow">{title}</h1>
          <CloseButton />
        </div>
        <label className="fld">
          <span>{t("ชื่อ", "Name")}</span>
          <input className="inp" data-autofocus value={input.name} onChange={(event) => change({ name: event.target.value })} />
        </label>
        <label className="fld">
          <span>{t("คำสั่ง", "Command")}</span>
          <textarea
            className="mono"
            rows={4}
            spellCheck={false}
            placeholder={"sudo systemctl restart ${service}"}
            value={input.commandText}
            onChange={(event) => change({ commandText: event.target.value })}
          />
        </label>
        <p className="mut">
          {t(
            "${ชื่อ} คือค่าที่ Nex Remote จะถามก่อนใช้ ตั้งชื่อเป็นภาษาอังกฤษ ส่วนตัวแปรของ shell ให้เขียนแบบ $HOME",
            "Nex Remote asks for each ${name} before use. Write shell variables as $HOME.",
          )}
        </p>
        <div className="two">
          <label className="fld">
            <span>{t("คำอธิบาย (ไม่บังคับ)", "Description (optional)")}</span>
            <input
              className="inp"
              value={input.description ?? ""}
              onChange={(event) => change({ description: event.target.value })}
            />
          </label>
          <label className="fld">
            <span>{t("หมวด (ไม่บังคับ)", "Category (optional)")}</span>
            <input
              className="inp"
              value={input.category ?? ""}
              onChange={(event) => change({ category: event.target.value })}
            />
          </label>
        </div>
        <label className="row">
          <input
            type="checkbox"
            checked={input.isFavorite}
            onChange={(event) => change({ isFavorite: event.target.checked })}
          />
          <span>{t("แสดงไว้บนสุด", "Keep at the top")}</span>
        </label>
        {error && (
          <p className="err" role="alert">
            {error}
          </p>
        )}
        <div className="row" style={{ justifyContent: "flex-end" }}>
          <button type="button" className="btn" onClick={closeOverlays}>
            {t("ยกเลิก", "Cancel")}
          </button>
          <button className="btn pri">{t("บันทึก", "Save")}</button>
        </div>
      </form>
    </Modal>
  );
}
