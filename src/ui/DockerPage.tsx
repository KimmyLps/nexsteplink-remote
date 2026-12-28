import { ChevronRight, Play, RotateCw, Square, SquareTerminal, X } from "lucide-react";
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { Container } from "../ipc/bindings/Container";
import type { ContainerAction } from "../ipc/bindings/ContainerAction";
import type { DockerOverview } from "../ipc/bindings/DockerOverview";
import type { ServerView } from "../ipc/bindings/ServerView";
import { formatSize } from "../lib/format";
import {
  byProject,
  containerStatus,
  formatDuration,
  formatPercent,
  healthText,
  isRunning,
  logLines,
  portTexts,
  secondsSince,
} from "../lib/machine";
import { insertCommand } from "../state/commands";
import { errorText } from "../state/errors";
import {
  controlContainer,
  measureVolumes,
  readDocker,
  readLogs,
  showTerminalOf,
  useMonitor,
  watchDocker,
  type DockerView,
} from "../state/monitor";
import { openServer } from "../state/sessions";
import { set, useText, type tr } from "../state/store";
import { Empty, IconButton } from "./parts";

type Kind = "containers" | "images" | "volumes" | "networks";

export function DockerPage({ server, header }: { server: ServerView; header: ReactNode }) {
  const t = useText();
  const { id, name, username } = server;
  const view = useMonitor((state) => state.docker[id]);
  const [kind, setKind] = useState<Kind>("containers");
  const [chosen, setChosen] = useState<string | null>(null);
  const [checking, setChecking] = useState(false);
  useEffect(() => {
    return watchDocker(id);
  }, [id]);
  const again = () => {
    setChecking(true);
    void readDocker(id).finally(() => setChecking(false));
  };
  const actions = (
    <>
      <button className="btn pri" disabled={checking} onClick={again}>
        {checking ? t("กำลังตรวจ", "Checking") : t("ตรวจอีกครั้ง", "Check again")}
      </button>
      <button className="btn" onClick={() => set({ monitorView: "overview" })}>
        {t("ดูสถานะเครื่อง", "See the monitor")}
      </button>
    </>
  );
  const report = view?.report;
  const overview = report?.status === "ready" ? report.overview : null;
  const container = overview?.containers.find((one) => one.id === chosen);
  let body: ReactNode;
  if (view?.error && !overview) {
    body = (
      <Empty title={t("อ่านข้อมูล Docker ไม่สำเร็จ", "Couldn't read Docker")} detail={errorText(view.error)}>
        {actions}
      </Empty>
    );
  } else if (!report) {
    body = (
      <div role="status">
        <Empty title={t("กำลังอ่านข้อมูล Docker", "Reading Docker")} />
      </div>
    );
  } else if (report.status === "notInstalled") {
    body = (
      <Empty
        title={t(`ไม่พบ Docker บน ${name}`, `Docker was not found on ${name}`)}
        detail={t(
          "ถ้าเพิ่งติดตั้ง ให้ตรวจอีกครั้ง Nex Remote ไม่ติดตั้ง Docker ให้เอง",
          "If you have just installed it, check again. Nex Remote never installs Docker for you.",
        )}
      >
        {actions}
      </Empty>
    );
  } else if (report.status === "notRunning") {
    body = (
      <Empty
        title={t(`Docker บน ${name} ไม่ได้ทำงานอยู่`, `Docker is not running on ${name}`)}
        detail={t(
          "Docker ติดตั้งไว้แล้วแต่ยังไม่ได้เปิด ถามผู้ดูแลเซิร์ฟเวอร์ก่อนเปิด",
          "Docker is installed but stopped. Check with the server admin before starting it.",
        )}
      >
        {actions}
      </Empty>
    );
  } else if (report.status === "noPermission") {
    body = (
      <Empty
        title={t(`${username} ไม่มีสิทธิ์ใช้ Docker บน ${name}`, `${username} is not allowed to use Docker on ${name}`)}
        detail={t(
          "ผู้ดูแลเซิร์ฟเวอร์เป็นคนให้สิทธิ์ได้ โดยเพิ่มผู้ใช้นี้เข้ากลุ่ม docker แล้วเชื่อมต่อใหม่ สิทธิ์นี้มีอำนาจเทียบเท่า root Nex Remote จึงไม่ขอหรือเพิ่มให้เอง",
          "The server admin can allow it by adding this user to the docker group, then you reconnect. That access is as powerful as root, so Nex Remote never requests or grants it for you.",
        )}
      >
        {actions}
      </Empty>
    );
  } else if (report.status === "failed") {
    body = (
      <div className="empt">
        <h2>{t("อ่านข้อมูล Docker ไม่สำเร็จ", "Couldn't read Docker")}</h2>
        <p>{t("Docker ตอบกลับมาว่า", "Docker answered:")}</p>
        <div className="fp mono">{report.message}</div>
        <div className="row" style={{ flexWrap: "wrap" }}>
          {actions}
        </div>
      </div>
    );
  } else {
    body = (
      <Ready
        serverId={id}
        overview={report.overview}
        view={view}
        kind={kind}
        setKind={(kind) => {
          setKind(kind);
          setChosen(null);
        }}
        chosen={chosen}
        choose={(id) => setChosen(id === chosen ? null : id)}
      />
    );
  }
  return (
    <>
      <section className="page host" aria-label={`Docker ${name}`}>
        {header}
        {overview && <p className="mut" style={{ marginTop: -10 }}>Docker {overview.version}</p>}
        {body}
      </section>
      {container && (
        <ContainerPanel key={container.id} serverId={id} container={container} view={view!} onClose={() => setChosen(null)} />
      )}
    </>
  );
}

function Ready(props: {
  serverId: string;
  overview: DockerOverview;
  view: DockerView;
  kind: Kind;
  setKind: (kind: Kind) => void;
  chosen: string | null;
  choose: (id: string) => void;
}) {
  const t = useText();
  const { serverId, overview, view, kind } = props;
  const { containers, images, volumes, networks } = overview;
  const running = containers.filter(isRunning).length;
  const kinds: [Kind, string, number][] = [
    ["containers", t("Container", "Containers"), containers.length],
    ["images", t("Image", "Images"), images.length],
    ["volumes", t("Volume", "Volumes"), volumes.length],
    ["networks", t("Network", "Networks"), networks.length],
  ];
  return (
    <>
      <div className="row" style={{ flexWrap: "wrap" }}>
        {kinds.map(([key, name, count]) => (
          <button
            key={key}
            className={`chip ${key === kind ? "on" : ""}`}
            aria-pressed={key === kind}
            onClick={() => props.setKind(key)}
          >
            {name}
            <span className="mut">{count}</span>
          </button>
        ))}
        <span className="grow" />
        {kind === "containers" && containers.length > 0 && (
          <span className="mut">
            {t(`ทำงานอยู่ ${running} จาก ${containers.length}`, `${running} of ${containers.length} running`)},{" "}
            {t("CPU 100% เท่ากับหนึ่งคอร์", "CPU 100% is one core")}
          </span>
        )}
        {kind === "volumes" && volumes.length > 0 && (
          <>
            <span className="mut">
              {t(
                "Docker ต้องไล่อ่านดิสก์ อาจใช้เวลาหลายวินาที",
                "Docker has to scan the disk, which can take a while",
              )}
            </span>
            <button className="btn" disabled={view.measuring} onClick={() => void measureVolumes(serverId)}>
              {view.measuring ? t("กำลังวัด", "Measuring") : t("วัดขนาด", "Measure sizes")}
            </button>
          </>
        )}
      </div>
      {view.error && (
        <p className="y" role="status">
          {t("อ่านข้อมูลล่าสุดไม่ได้ กำลังลองใหม่", "The latest reading failed. Trying again.")} {errorText(view.error)}
        </p>
      )}
      {kind === "containers" && overview.unreadableContainers > 0 && (
        <p className="y" role="status">
          {t(
            `อ่านข้อมูลไม่ได้ ${overview.unreadableContainers} container รายการนี้จึงยังไม่ครบ`,
            overview.unreadableContainers === 1
              ? "1 container could not be read, so this list is not complete"
              : `${overview.unreadableContainers} containers could not be read, so this list is not complete`,
          )}
        </p>
      )}
      {kind === "containers" && <Containers {...props} />}
      {kind === "images" && <Images overview={overview} />}
      {kind === "volumes" && <Volumes overview={overview} view={view} />}
      {kind === "networks" && <Networks overview={overview} />}
    </>
  );
}

/** What a container is doing, or being told to do. */
function status(container: Container, view: DockerView, t: typeof tr): { led: string; text: string; health: string } {
  const action = view.busy[container.id];
  if (action) {
    const texts = {
      start: t("กำลังเริ่ม", "Starting"),
      stop: t("กำลังหยุด อาจใช้เวลา 10 วินาทีขึ้นไป", "Stopping, may take 10 s or more"),
      restart: t("กำลังรีสตาร์ต", "Restarting"),
    };
    return { led: "busy", text: texts[action], health: "" };
  }
  const health = container.state === "running" ? healthText(container.health, t) : "";
  return { ...containerStatus(container, Date.now(), t), health };
}

function Containers(props: {
  overview: DockerOverview;
  view: DockerView;
  chosen: string | null;
  choose: (id: string) => void;
}) {
  const t = useText();
  const [closed, setClosed] = useState<ReadonlySet<string>>(new Set());
  const { view, chosen, choose } = props;
  const projects = byProject(props.overview.containers);
  if (!projects.length) return <Empty title={t("ยังไม่มี container บนเครื่องนี้", "No containers on this server yet")} />;
  const toggle = (project: string) => {
    const next = new Set(closed);
    if (!next.delete(project)) next.add(project);
    setClosed(next);
  };
  return (
    <div className="scrollx">
      <table className="tb srv dkt">
        <thead>
          <tr>
            <th scope="col" style={{ width: "30%" }}>{t("ชื่อ", "Name")}</th>
            <th scope="col" style={{ width: "25%" }}>{t("สถานะ", "Status")}</th>
            <th scope="col" style={{ width: "12%" }}>CPU</th>
            <th scope="col" style={{ width: "13%" }}>RAM</th>
            <th scope="col" style={{ width: "20%" }}>{t("พอร์ต", "Ports")}</th>
          </tr>
        </thead>
        {projects.map(({ project, files, containers }) => {
          const open = !closed.has(project);
          const running = containers.filter(isRunning).length;
          return (
            <tbody key={project}>
              <tr className="gr">
                <th scope="row">
                  <button className="cellb" aria-expanded={open} onClick={() => toggle(project)}>
                    <ChevronRight size={14} className={`chev ${open ? "open" : ""}`} />
                    <span className="cut">{project || t("ไม่ได้อยู่ใน Compose", "Not in Compose")}</span>
                  </button>
                </th>
                <td className="mut">
                  {t(`ทำงาน ${running} จาก ${containers.length}`, `${running} of ${containers.length} running`)}
                </td>
                <td className="mono mut" colSpan={3} style={{ fontSize: 12 }} title={files}>
                  {files}
                </td>
              </tr>
              {open &&
                containers.map((container) => {
                  const { led, text, health } = status(container, view, t);
                  const stats = isRunning(container) ? view.stats[container.id] : undefined;
                  const ports = portTexts(container).join(", ");
                  return (
                    <tr key={container.id} className={chosen === container.id ? "on" : ""}>
                      <th scope="row">
                        <div style={{ paddingLeft: 20, height: "100%" }}>
                          <button className="cellb" aria-pressed={chosen === container.id} onClick={() => choose(container.id)}>
                            <i className={`led ${led}`} />
                            <span className="nmh">
                              <span className="cut">{container.name}</span>
                              <span className="mono mut cut hst">{container.image}</span>
                            </span>
                          </button>
                        </div>
                      </th>
                      <td>
                        <div className="nmh">
                          <span className="cut" title={text}>{text}</span>
                          {health && (
                            <span className={container.health === "healthy" ? "mut" : "y"} style={{ fontSize: 12.5 }}>
                              {health}
                            </span>
                          )}
                        </div>
                      </td>
                      <td>{formatPercent(stats?.cpu, 1)}</td>
                      <td>{formatSize(stats?.memory ?? null)}</td>
                      <td className="mono" style={{ fontSize: 12 }} title={ports}>
                        {ports}
                      </td>
                    </tr>
                  );
                })}
            </tbody>
          );
        })}
      </table>
    </div>
  );
}

function List({ columns, rows }: { columns: [string, string][]; rows: { key: string; cells: ReactNode[] }[] }) {
  return (
    <div className="scrollx">
      <table className="tb dkt">
        <thead>
          <tr>
            {columns.map(([name, width]) => (
              <th key={name} scope="col" style={{ width }}>{name}</th>
            ))}
          </tr>
        </thead>
        <tbody>
          {rows.map(({ key, cells: [first, ...rest] }) => (
            <tr key={key}>
              <th scope="row">{first}</th>
              {rest.map((cell, index) => (
                <td key={index}>{cell}</td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Names({ names, none }: { names: string[]; none: string }) {
  const text = names.join(", ");
  return text ? <span title={text}>{text}</span> : <span className="mut">{none}</span>;
}

function ago(time: string | null, t: typeof tr): string {
  const seconds = secondsSince(time, Date.now());
  if (seconds === null) return "";
  const duration = formatDuration(seconds, t);
  return t(`${duration}ก่อน`, `${duration} ago`);
}

function Images({ overview: { images, containers } }: { overview: DockerOverview }) {
  const t = useText();
  if (!images.length) return <Empty title={t("ยังไม่มี image บนเครื่องนี้", "No images on this server yet")} />;
  const rows = images
    .flatMap((image) => (image.tags.length ? image.tags : [null]).map((tag) => ({ image, tag })))
    .sort((a, b) => (a.tag ?? "\uffff").localeCompare(b.tag ?? "\uffff"))
    .map(({ image, tag }) => {
      const colon = tag?.lastIndexOf(":") ?? -1;
      const users = containers.filter((container) => container.imageId === image.id).map((container) => container.name);
      return {
        key: `${image.id} ${tag}`,
        cells: [
          tag ? (
            <span title={tag}>
              <b>{tag.slice(0, colon)}</b>
              {tag.slice(colon)}
            </span>
          ) : (
            <span className="mut">{t("ไม่มีชื่อ", "No name")}</span>
          ),
          <span className="mono mut" style={{ fontSize: 12 }}>{image.id.replace(/^sha256:/, "").slice(0, 12)}</span>,
          formatSize(image.size),
          <span className="mut">
            {ago(image.createdAt, t)}
          </span>,
          <Names names={users} none={t("ไม่มี container ใช้", "Not used")} />,
        ],
      };
    });
  return (
    <List
      columns={[
        ["Image", "28%"],
        ["ID", "15%"],
        [t("ขนาด", "Size"), "11%"],
        [t("สร้างเมื่อ", "Created"), "16%"],
        [t("ใช้โดย", "Used by"), "30%"],
      ]}
      rows={rows}
    />
  );
}

function Volumes({ overview: { volumes, containers }, view }: { overview: DockerOverview; view: DockerView }) {
  const t = useText();
  if (!volumes.length) return <Empty title={t("ยังไม่มี volume บนเครื่องนี้", "No volumes on this server yet")} />;
  return (
    <List
      columns={[
        ["Volume", "34%"],
        ["Driver", "14%"],
        [t("ขนาด", "Size"), "14%"],
        [t("ใช้โดย", "Used by"), "38%"],
      ]}
      rows={volumes.map(({ name, driver }) => ({
        key: name,
        cells: [
          <b title={name}>{name}</b>,
          <span className="mut">{driver}</span>,
          formatSize(view.diskUse?.volumes[name] ?? null),
          <Names
            names={containers.filter((one) => one.mounts.some((mount) => mount.name === name)).map((one) => one.name)}
            none={t("ไม่มี container ใช้", "Not used")}
          />,
        ],
      }))}
    />
  );
}

function Networks({ overview: { networks, containers } }: { overview: DockerOverview }) {
  const t = useText();
  if (!networks.length) return <Empty title={t("ยังไม่มี network บนเครื่องนี้", "No networks on this server yet")} />;
  return (
    <List
      columns={[
        ["Network", "26%"],
        ["Driver", "14%"],
        ["Subnet", "22%"],
        [t("Container ที่เชื่อมอยู่", "Containers"), "38%"],
      ]}
      rows={networks.map(({ id, name, driver, subnets }) => ({
        key: id,
        cells: [
          <b title={name}>{name}</b>,
          <span className="mut">{driver}</span>,
          <span className="mono" style={{ fontSize: 12 }}>{subnets.join(", ")}</span>,
          <Names
            names={containers.filter((one) => one.networks.some((network) => network.name === name)).map((one) => one.name)}
            none={t("ไม่มี container เชื่อมอยู่", "No containers")}
          />,
        ],
      }))}
    />
  );
}

function policyName(policy: string, t: typeof tr): string {
  const names: Record<string, string> = {
    always: t("เสมอ", "Always"),
    "unless-stopped": t("เว้นแต่สั่งหยุด", "Unless stopped"),
    "on-failure": t("เมื่อล้มเหลว", "On failure"),
    no: t("ไม่เริ่มใหม่", "Never"),
    "": t("ไม่เริ่มใหม่", "Never"),
  };
  return names[policy] ?? policy;
}

function ContainerPanel(props: { serverId: string; container: Container; view: DockerView; onClose: () => void }) {
  const t = useText();
  const { serverId, container, view } = props;
  const { id, name } = container;
  useEffect(() => {
    void readLogs(serverId, id);
  }, [serverId, id]);
  const { led, text, health } = status(container, view, t);
  const isUp = isRunning(container);
  const isBusy = id in view.busy;
  const stats = isUp ? view.stats[id] : undefined;
  const pair = (one: number | null, other: number | null, texts: [string, string]) =>
    one === null || other === null ? "" : `${texts[0]} ${formatSize(one)} ${texts[1]} ${formatSize(other)}`;
  const info: [string, string][] = [
    ["Image", container.image],
    [t("พอร์ต", "Ports"), portTexts(container).join(", ")],
    ["Network", container.networks.map(({ name, address }) => (address ? `${name} (${address})` : name)).join(", ")],
    [t("เริ่มใหม่เอง", "Restarts"), t(`${container.restartCount} ครั้ง`, `${container.restartCount}`)],
    [t("นโยบายเริ่มใหม่", "Restart policy"), policyName(container.restartPolicy, t)],
    [t("เครือข่าย", "Traffic"), stats ? pair(stats.received, stats.sent, [t("รับ", "down"), t("ส่ง", "up")]) : ""],
    [t("ดิสก์", "Disk"), stats ? pair(stats.read, stats.written, [t("อ่าน", "read"), t("เขียน", "write")]) : ""],
    [t("โปรเซส", "Processes"), stats?.processes ? String(stats.processes) : ""],
  ];
  const log = view.logs[id];
  const insert = (command: string) => {
    if (showTerminalOf(serverId)) insertCommand(command);
    else openServer(serverId);
  };
  const act = (action: ContainerAction) => controlContainer(serverId, container, action);
  return (
    <aside className="insp dkin" aria-label={name}>
      <div className="row">
        <i className={`led ${led}`} />
        <h2 className="grow cut" style={{ fontSize: 18 }} title={name}>{name}</h2>
        <IconButton label={t("ปิด", "Close")} onClick={props.onClose}>
          <X size={16} />
        </IconButton>
      </div>
      <p style={{ marginTop: -10 }}>
        {text} <span className={container.health === "healthy" ? "ok" : "y"}>{health}</span>
      </p>
      {container.outOfMemory && !isUp && (
        <p className="err">{t("ถูกระบบปิดเพราะหน่วยความจำไม่พอ", "Killed by the system: out of memory")}</p>
      )}
      <div className="row" role="group" aria-label={t("สั่งงาน container", "Container actions")}>
        {isUp ? (
          <>
            <button className="btn grow" disabled={isBusy} onClick={() => act("restart")}>
              <RotateCw size={15} />
              {t("รีสตาร์ต", "Restart")}
            </button>
            <button className="btn grow" disabled={isBusy} onClick={() => act("stop")}>
              <Square size={15} />
              {t("หยุด", "Stop")}
            </button>
          </>
        ) : (
          <button className="btn grow" disabled={isBusy || container.state === "removing"} onClick={() => act("start")}>
            <Play size={15} />
            {t("เริ่ม", "Start")}
          </button>
        )}
      </div>
      {view.failures[id] && (
        <div className="fp mono" role="alert" style={{ borderColor: "var(--err)", fontSize: 12 }}>
          {view.failures[id]}
        </div>
      )}
      <dl className="dl">
        {info
          .filter(([, value]) => value)
          .map(([key, value]) => (
            <div key={key} style={{ display: "contents" }}>
              <dt>{key}</dt>
              <dd className="mono" style={{ fontSize: 12.5 }}>{value}</dd>
            </div>
          ))}
      </dl>
      <div className="col" style={{ gap: 6 }}>
        <div className="row">
          <h2 className="grow">{t("log ล่าสุด", "Recent log")}</h2>
          <IconButton label={t("อ่าน log ใหม่", "Read the log again")} onClick={() => void readLogs(serverId, id)}>
            <RotateCw size={15} />
          </IconButton>
        </div>
        <Log log={log} />
      </div>
      <div className="col" style={{ gap: 8 }}>
        <button className="btn" onClick={() => insert(`docker logs -f --tail 100 ${name}`)}>
          <SquareTerminal size={15} />
          {t("ใส่คำสั่งตาม log", "Insert command to follow the log")}
        </button>
        {container.state === "running" && !isBusy && (
          <button className="btn" onClick={() => insert(`docker exec -it ${name} sh`)}>
            <SquareTerminal size={15} />
            {t("ใส่คำสั่งเข้า shell ข้างใน", "Insert command to open its shell")}
          </button>
        )}
        <p className="mut" style={{ fontSize: 12.5 }}>
          {t(
            "คำสั่งจะไปรออยู่ในเทอร์มินัล ยังไม่รันจนกว่าคุณจะกด Enter",
            "The command waits in the terminal until you press Enter.",
          )}
        </p>
      </div>
      {container.mounts.length > 0 && (
        <div className="col" style={{ gap: 6 }}>
          <h2>{t("ที่เก็บข้อมูลที่ต่อไว้", "Mounts")}</h2>
          {container.mounts.map((mount) => (
            <p key={mount.destination} className="mono" style={{ fontSize: 12.5, overflowWrap: "anywhere" }}>
              {mount.name || mount.source || mount.kind}
              <br />
              <span className="mut">
                {mount.destination}
                {!mount.writable && t(" อ่านอย่างเดียว", " read-only")}
              </span>
            </p>
          ))}
        </div>
      )}
      {container.environment.length > 0 && (
        <div className="col" style={{ gap: 6 }}>
          <h2>{t("ตัวแปรที่ตั้งไว้", "Environment")}</h2>
          <p className="mono" style={{ fontSize: 12.5, overflowWrap: "anywhere" }}>{container.environment.join(", ")}</p>
          <p className="mut" style={{ fontSize: 12.5 }}>
            {t(
              "แสดงแค่ชื่อ ไม่แสดงค่า เพราะอาจเป็นรหัสผ่าน",
              "Names only. Values are hidden because they may be passwords.",
            )}
          </p>
        </div>
      )}
    </aside>
  );
}

function Log({ log }: { log: DockerView["logs"][string] | undefined }) {
  const t = useText();
  const box = useRef<HTMLDivElement>(null);
  // The newest lines are at the end.
  useEffect(() => {
    if (box.current) box.current.scrollTop = box.current.scrollHeight;
  }, [log]);
  if (log?.error) return <p className="err">{log.error}</p>;
  const lines = logLines(log?.text ?? "");
  if (!lines.length) {
    return <p className="mut">{log ? t("ยังไม่มี log", "The log is empty") : t("กำลังอ่าน log", "Reading the log")}</p>;
  }
  return (
    <div ref={box} className="fp mono" tabIndex={0} style={{ fontSize: 12, maxHeight: 220, overflow: "auto" }}>
      {lines.map((line, index) => (
        <div key={index}>
          <span className="mut">{line.time}</span> {line.text}
        </div>
      ))}
    </div>
  );
}
