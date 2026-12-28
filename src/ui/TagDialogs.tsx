import { Plus, Trash2 } from "lucide-react";
import { useEffect, useEffectEvent, useState, type ReactNode } from "react";
import type { ServerTag } from "../ipc/bindings/ServerTag";
import { asAppError } from "../ipc/client";
import { sameName } from "../lib/groups";
import { TAG_COLORS, tagState } from "../lib/tags";
import { attempt, errorText } from "../state/errors";
import { assignTag, createTag, deleteTag, serverCount, updateTag } from "../state/organise";
import { useStore, useText } from "../state/store";
import { ARIA_CHECKED, CheckMark, CloseButton, closeOverlays, IconButton, Modal, TagDot } from "./parts";

const NAME_LENGTH = 40;

function TagDialog(props: {
  title: string;
  placeholder: string;
  name: string;
  onName: (name: string) => void;
  onEnter: () => void;
  button?: ReactNode;
  error: string | null;
  blocked?: boolean;
  children: ReactNode;
}) {
  const t = useText();
  return (
    <Modal label={props.title} width={560}>
      <div className="row" style={{ padding: "20px 18px 12px 24px" }}>
        <h1 className="grow cut">{props.title}</h1>
        <CloseButton />
      </div>
      <div className="row" style={{ padding: "0 24px 10px" }}>
        <input
          className="inp"
          data-autofocus
          maxLength={NAME_LENGTH}
          value={props.name}
          placeholder={props.placeholder}
          aria-label={t("ชื่อแท็ก", "Tag name")}
          onChange={(event) => props.onName(event.target.value)}
          onKeyDown={(event) => {
            if (event.key === "Enter" && !event.nativeEvent.isComposing) props.onEnter();
          }}
        />
        {props.button}
      </div>
      <div className="list" style={{ padding: "0 16px 10px" }}>{props.children}</div>
      <div className="row" style={{ padding: "12px 24px 18px", borderTop: "1px solid var(--line)" }}>
        <p className="err grow" role="alert">
          {props.error}
        </p>
        <button className="btn pri" disabled={props.blocked} onClick={closeOverlays}>
          {t("เสร็จแล้ว", "Done")}
        </button>
      </div>
    </Modal>
  );
}

/** Ticks tags on and off for one or more servers. */
export function AssignTagsDialog({ serverIds }: { serverIds: string[] }) {
  const t = useText();
  const tags = useStore((state) => state.tags);
  const servers = useStore((state) => state.servers).filter((server) => serverIds.includes(server.id));
  const [query, setQuery] = useState("");
  const [error, setError] = useState<string | null>(null);
  const name = query.trim();
  const same = tags.find((tag) => sameName(tag.name, name));
  const shown = tags.filter((tag) => tag.name.toLowerCase().includes(name.toLowerCase()));
  const add = async () => {
    if (!name) return;
    try {
      const tag = same ?? (await createTag(name));
      await assignTag(tag.id, serverIds, true);
      setQuery("");
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    }
  };
  return (
    <TagDialog
      title={
        servers.length === 1
          ? t(`แท็กของ ${servers[0]!.name}`, `Tags on ${servers[0]!.name}`)
          : t(`แท็กของ ${servers.length} เครื่อง`, `Tags on ${servers.length} servers`)
      }
      placeholder={t("พิมพ์ชื่อเพื่อค้นหาหรือสร้างแท็ก", "Type to find or create a tag")}
      name={query}
      onName={(name) => {
        setQuery(name);
        setError(null);
      }}
      onEnter={() => void add()}
      error={error}
    >
      {shown.map((tag) => {
        const state = tagState(servers, tag.id);
        return (
          <button
            key={tag.id}
            className="it"
            style={{ minHeight: 38 }}
            role="checkbox"
            aria-checked={ARIA_CHECKED[state]}
            onClick={() => void attempt(() => assignTag(tag.id, serverIds, state !== "all"))}
          >
            <CheckMark state={state} />
            <TagDot color={tag.color} />
            <span className="grow cut">{tag.name}</span>
            {state === "some" && <span className="mut">{t("ติดบางเครื่อง", "On some")}</span>}
          </button>
        );
      })}
      {name && !same && (
        <button className="it" style={{ minHeight: 38 }} onClick={() => void add()}>
          <Plus size={16} />
          <span className="grow cut">{t(`สร้างแท็ก ${name}`, `Create tag ${name}`)}</span>
          <span className="kbd">Enter</span>
        </button>
      )}
      {!name && !tags.length && (
        <p className="mut" style={{ padding: 8 }}>
          {t("ยังไม่มีแท็ก พิมพ์ชื่อเพื่อสร้างแท็กแรก", "No tags yet. Type a name to create the first one.")}
        </p>
      )}
    </TagDialog>
  );
}

/** Creates, renames, recolours and deletes tags. */
export function ManageTagsDialog() {
  const t = useText();
  const tags = useStore((state) => state.tags);
  const [name, setName] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Record<string, string | null>>({});
  const problem = tags.map((tag) => problems[tag.id]).find(Boolean) ?? null;
  const create = async () => {
    if (!name.trim()) return;
    if (tags.some((tag) => sameName(tag.name, name))) {
      return setError(t("มีแท็กชื่อนี้แล้ว", "That tag already exists"));
    }
    try {
      await createTag(name);
      setName("");
    } catch (reason) {
      setError(errorText(asAppError(reason)));
    }
  };
  return (
    <TagDialog
      title={t("จัดการแท็ก", "Manage tags")}
      placeholder={t("ชื่อแท็กใหม่", "New tag name")}
      name={name}
      onName={(name) => {
        setName(name);
        setError(null);
      }}
      onEnter={() => void create()}
      button={
        <button className="btn" disabled={!name.trim()} onClick={() => void create()}>
          {t("สร้าง", "Create")}
        </button>
      }
      error={error ?? problem}
      blocked={problem !== null}
    >
      {tags.map((tag) => (
        <TagEditor
          key={tag.id}
          tag={tag}
          onProblem={(problem) => setProblems((current) => ({ ...current, [tag.id]: problem }))}
        />
      ))}
    </TagDialog>
  );
}

function TagEditor({ tag, onProblem }: { tag: ServerTag; onProblem: (problem: string | null) => void }) {
  const t = useText();
  const tags = useStore((state) => state.tags);
  const used = useStore((state) => state.servers).filter((server) => server.tagIds.includes(tag.id)).length;
  const [name, setName] = useState(tag.name);
  const problemWith = (name: string) => {
    if (!name.trim()) return t("แท็กต้องมีชื่อ", "A tag needs a name");
    if (tags.some((other) => other.id !== tag.id && sameName(other.name, name))) {
      return t(`มีแท็กชื่อ ${name.trim()} อยู่แล้ว`, `There is already a tag named ${name.trim()}`);
    }
    return null;
  };
  // A name that can't be used is dropped when the dialog closes.
  const save = () => {
    if (name.trim() !== tag.name && !problemWith(name)) void attempt(() => updateTag({ ...tag, name }));
  };
  const saveOnClose = useEffectEvent(save);
  useEffect(() => () => saveOnClose(), []);
  const label = t(`ลบแท็ก ${tag.name}`, `Delete tag ${tag.name}`);
  return (
    <div className="tedit">
      <input
        className="inp"
        maxLength={NAME_LENGTH}
        value={name}
        aria-label={t("ชื่อแท็ก", "Tag name")}
        onChange={(event) => {
          setName(event.target.value);
          onProblem(problemWith(event.target.value));
        }}
        onBlur={save}
        onKeyDown={(event) => {
          if (event.key === "Enter" && !event.nativeEvent.isComposing) save();
        }}
      />
      <div className="row" style={{ gap: 3 }} role="group" aria-label={t("สีของแท็ก", "Tag colour")}>
        {TAG_COLORS.map(([thai, english, color]) => (
          <button
            key={color}
            className={`sw ${tag.color === color ? "on" : ""}`}
            aria-pressed={tag.color === color}
            aria-label={t(thai, english)}
            title={t(thai, english)}
            onClick={() => void attempt(() => updateTag({ ...tag, color }))}
          >
            <i style={{ background: color }} />
          </button>
        ))}
      </div>
      <span className="mut" style={{ textAlign: "right", whiteSpace: "nowrap" }}>
        {serverCount(used)}
      </span>
      <IconButton label={label} onClick={() => deleteTag(tag)}>
        <Trash2 size={16} />
      </IconButton>
    </div>
  );
}
