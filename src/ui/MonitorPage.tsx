import { ArrowDown, ArrowUp, SquareTerminal } from "lucide-react";
import { useState, type ReactNode } from "react";
import type { MonitorSnapshot } from "../ipc/bindings/MonitorSnapshot";
import { ENVIRONMENTS, formatSize } from "../lib/format";
import {
  byDisk,
  CHART,
  chartLines,
  chartTop,
  formatDuration,
  formatPercent,
  formatRate,
  fullness,
  traffic,
  type Sample,
} from "../lib/machine";
import { errorText } from "../state/errors";
import { DEFAULT_INTERVAL, setMonitoring, showTerminalOf, stopMonitoring, useMonitor } from "../state/monitor";
import { openServer } from "../state/sessions";
import { set, useStore, useText } from "../state/store";
import { DockerPage } from "./DockerPage";
import { Empty, Segments, Tape, useServer } from "./parts";

const SPANS = { five: 5 * 60_000, hour: 60 * 60_000 };
type Span = keyof typeof SPANS;
const PROCESS_ROWS = 10;

export function MonitorPage() {
  const t = useText();
  const serverId = useStore((state) => state.monitorServer);
  const view = useStore((state) => state.monitorView);
  const server = useServer(serverId);
  const connected = useStore((state) =>
    Object.values(state.panes).some((pane) => pane.serverId === serverId && pane.status === "ready"),
  );
  const [span, setSpan] = useState<Span>("five");
  const preference = useMonitor((state) => (serverId ? state.preferences[serverId] : undefined));
  const watch = useMonitor((state) => (serverId ? state.watches[serverId] : undefined));
  if (!server) {
    return (
      <section className="page">
        <Empty title={t("ไม่พบเซิร์ฟเวอร์นี้แล้ว", "This server no longer exists")} />
      </section>
    );
  }
  const { id, name } = server;
  const latest = watch?.latest;
  const isShown = connected && view === "overview" && latest?.cpu;
  const header = (
    <div className="row" style={{ flexWrap: "wrap", gap: "10px 14px" }}>
      <button className="btn" onClick={() => showTerminalOf(id) || openServer(id)}>
        <SquareTerminal size={15} />
        {t("เทอร์มินัล", "Terminal")}
      </button>
      <h1>{name}</h1>
      <Tape environment={server.environment} />
      <Segments
        label={t("มุมมอง", "View")}
        value={view}
        options={[
          ["overview", t("สถานะเครื่อง", "Monitor")],
          ["docker", "Docker"],
        ]}
        onChange={(monitorView) => set({ monitorView })}
      />
      <span className="grow" />
      {isShown && (
        <>
          <Segments
            label={t("ช่วงเวลา", "Time range")}
            value={span}
            options={[
              ["five", t("5 นาที", "5 min")],
              ["hour", t("1 ชั่วโมง", "1 hour")],
            ]}
            onChange={setSpan}
          />
          <label className="row">
            <span className="mut">{t("อ่านทุก", "Every")}</span>
            <select
              className="inp"
              style={{ width: 112 }}
              value={preference?.intervalSeconds ?? DEFAULT_INTERVAL}
              onChange={(event) => setMonitoring(id, { intervalSeconds: Number(event.target.value) })}
            >
              {[2, 5, 30].map((seconds) => (
                <option key={seconds} value={seconds}>
                  {t(`${seconds} วินาที`, `${seconds} s`)}
                </option>
              ))}
            </select>
          </label>
        </>
      )}
    </div>
  );
  if (connected && view === "docker") return <DockerPage key={id} server={server} header={header} />;
  const off = (
    <button className="btn" onClick={() => stopMonitoring(id)}>
      {t("ปิดการดูสถานะเครื่องนี้", "Stop monitoring this server")}
    </button>
  );
  let body: ReactNode;
  if (!connected) {
    body = (
      <Empty
        title={t("ยังไม่ได้เชื่อมต่อ", "Not connected")}
        detail={t("เชื่อมต่อก่อน แล้วข้อมูลจะแสดงที่นี่", "Connect first and the readings appear here.")}
      >
        <button className="btn pri" onClick={() => openServer(id)}>
          {t("เชื่อมต่อ", "Connect")}
        </button>
      </Empty>
    );
  } else if (!preference?.enabled) {
    body = (
      <Empty
        title={t("ดู CPU หน่วยความจำ ดิสก์ และเครือข่ายแบบสด", "Watch CPU, memory, disks and network live")}
        detail={t(
          "อ่านค่าผ่าน SSH ที่เชื่อมต่ออยู่แล้ว ไม่ติดตั้งอะไรบนเซิร์ฟเวอร์ และไม่ใช้สิทธิ์ root เปิดแยกทีละเครื่อง ปิดได้ทุกเมื่อ",
          "Readings come through the SSH connection you already have. Nothing is installed on the server and root is not used. You turn it on per server and can turn it off any time.",
        )}
      >
        <button className="btn pri" onClick={() => setMonitoring(id, { enabled: true })}>
          {t(`เปิดใช้กับ ${name}`, `Turn on for ${name}`)}
        </button>
      </Empty>
    );
  } else if (watch?.error?.code === "MONITORING_UNSUPPORTED") {
    body = (
      <Empty
        title={t(`ยังดูสถานะของ ${name} ไม่ได้`, `${name} can't be monitored yet`)}
        detail={t(
          "ตอนนี้ดูได้เฉพาะเซิร์ฟเวอร์ Linux ส่วนเทอร์มินัลและไฟล์ยังใช้ได้ตามปกติ",
          "Only Linux servers can be monitored for now. The terminal and files still work as usual.",
        )}
      >
        {off}
      </Empty>
    );
  } else if (watch && latest?.cpu) {
    body = (
      <>
        {watch.error && (
          <p className="y" role="status">
            {t("อ่านค่าล่าสุดไม่ได้ กำลังลองใหม่", "The latest reading failed. Trying again.")} {errorText(watch.error)}
          </p>
        )}
        <Overview latest={latest} samples={watch.samples} span={span} interval={preference.intervalSeconds} />
        <div className="row" style={{ flexWrap: "wrap" }}>
          <p className="mut grow">
            {t(
              "กราฟเก็บไว้เฉพาะตอนที่เชื่อมต่ออยู่ ไม่บันทึกลงเครื่อง",
              "Charts are kept only while you are connected and never saved to disk.",
            )}
          </p>
          {off}
        </div>
      </>
    );
  } else if (watch?.error) {
    body = (
      <Empty title={t("อ่านสถานะไม่ได้", "Couldn't read the status")} detail={errorText(watch.error)}>
        {off}
      </Empty>
    );
  } else {
    body = (
      <div role="status">
        <Empty
          title={t("กำลังอ่านค่าครั้งแรก", "Taking the first readings")}
          detail={t(
            "CPU และความเร็วต้องอ่านสองครั้งเพื่อเทียบกัน จะแสดงในไม่กี่วินาที",
            "CPU and speeds compare two readings, so they appear in a few seconds.",
          )}
        />
      </div>
    );
  }
  return (
    <section className="page host" aria-label={`${name} ${ENVIRONMENTS[server.environment].name}`}>
      {header}
      {isShown && <p className="mut" style={{ marginTop: -10 }}>{about(latest, t)}</p>}
      {body}
    </section>
  );
}

function about(snapshot: MonitorSnapshot, t: ReturnType<typeof useText>): string {
  const { os, kernel, architecture, coreCount, uptimeSeconds } = snapshot;
  const up = formatDuration(uptimeSeconds, t);
  return [
    os,
    `Linux ${kernel}`,
    architecture,
    t(`${coreCount} คอร์`, coreCount === 1 ? "1 core" : `${coreCount} cores`),
    t(`เปิดมา ${up}`, `up ${up}`),
  ]
    .filter(Boolean)
    .join(", ");
}

interface Shown {
  latest: MonitorSnapshot;
  samples: Sample[];
  span: Span;
  interval: number;
}

function Overview({ latest, samples: all, span, interval }: Shown) {
  const t = useText();
  /** When the pointer or arrow keys picked a moment, its reading's time. */
  const [picked, setPicked] = useState<number | null>(null);
  const [sort, setSort] = useState<"cpu" | "memory">("cpu");
  const end = all.at(-1)!.at;
  const start = end - SPANS[span];
  const diskLimit = useStore((state) => state.settings.notify.diskLimit);
  const samples = all.filter((sample) => sample.at >= start);
  const pickedIndex = picked === null ? -1 : samples.findIndex((sample) => sample.at === picked);
  const index = pickedIndex < 0 ? samples.length - 1 : pickedIndex;
  const isPast = pickedIndex >= 0;
  const sample = samples[index]!;
  const { cpu, memory, load } = sample;
  const flow = traffic(sample.networks);
  const ago = Math.round((end - sample.at) / 1000);
  const minutes = Math.floor(ago / 60);
  const when = isPast
    ? t(`${minutes ? `${minutes} นาที ` : ""}${ago % 60} วินาทีก่อน`, `${minutes ? `${minutes} min ` : ""}${ago % 60} s ago`)
    : t("ตอนนี้", "Now");

  const longestGap = Math.max(20_000, interval * 3000) / SPANS[span];
  const flows = samples.map(({ networks }) => traffic(networks));
  const top = chartTop(flows.flatMap((flow) => (flow ? [flow.down, flow.up] : [])));
  const lines = (values: (number | null)[], top: number) =>
    chartLines(
      samples.map((sample, index) => ({ x: (sample.at - start) / SPANS[span], value: values[index] ?? null })),
      top,
      longestGap,
    );
  const chart = {
    cursor: isPast ? (sample.at - start) / SPANS[span] : null,
    from: span === "five" ? t("5 นาทีก่อน", "5 min ago") : t("1 ชั่วโมงก่อน", "1 hour ago"),
    onPoint: (x: number) => {
      const at = start + x * SPANS[span];
      const nearest = samples.reduce((best, sample) => (Math.abs(sample.at - at) < Math.abs(best.at - at) ? sample : best));
      setPicked(nearest.at);
    },
    onStep: (step: number) => setPicked(samples[Math.max(0, Math.min(samples.length - 1, index + step))]!.at),
    onLeave: () => setPicked(null),
  };
  const processes = [...latest.processes.top]
    .sort((a, b) => (sort === "cpu" ? (b.cpu ?? 0) - (a.cpu ?? 0) : b.memory - a.memory))
    .slice(0, PROCESS_ROWS);
  const busiest = Math.max(1, ...processes.map((process) => process.cpu ?? 0));
  const unknown = <span className="mut">{t("เครื่องนี้ไม่มีข้อมูล", "Not available on this server")}</span>;
  return (
    <div className="hg">
      <div className="hc">
        <div className="box">
          <div className="hh">
            <h2>CPU</h2>
            <b className="big">{formatPercent(cpu?.total)}</b>
            <span className="mut grow">{when}</span>
            {load && (
              <>
                <span className="mut">{t("โหลดเฉลี่ย 1, 5, 15 นาที", "Load over 1, 5, 15 min")}</span>
                <span className="mono">{load.map((value) => value.toFixed(2)).join("  ")}</span>
              </>
            )}
          </div>
          <Chart
            {...chart}
            top="100%"
            label={`${t("กราฟ CPU กดลูกศรซ้ายขวาเพื่อดูย้อนหลัง", "CPU chart. Use the left and right arrows to look back.")} ${when} ${formatPercent(cpu?.total)}`}
            series={[{ ...lines(samples.map((sample) => sample.cpu?.total ?? null), 100), color: "var(--v1)", filled: true }]}
          />
          <div className="cores">
            {cpu?.cores.map((value, core) => (
              <div key={core} className="core">
                <span className="mut">{core}</span>
                <span className="bar">
                  <i style={{ width: `${value}%` }} />
                </span>
                <span>{formatPercent(value)}</span>
              </div>
            ))}
          </div>
          {cpu && (
            <div className="row mut" style={{ flexWrap: "wrap", gap: "4px 18px", fontSize: 12.5 }}>
              {(
                [
                  [t("โปรแกรม", "Programs"), cpu.user],
                  [t("ระบบ", "System"), cpu.system],
                  [t("รอดิสก์", "Waiting for disk"), cpu.ioWait],
                  [t("เครื่องเสมือนอื่นแย่งใช้", "Taken by other VMs"), cpu.steal],
                ] as const
              ).map(([name, value]) => (
                <span key={name} className="lg">
                  {name} <b>{formatPercent(value)}</b>
                </span>
              ))}
            </div>
          )}
        </div>

        <div className="box">
          <div className="hh">
            <h2>{t("เครือข่าย", "Network")}</h2>
            <span className="lg">
              <i style={{ background: "var(--v1)" }} />
              {t("รับ", "Down")} <b>{formatRate(flow?.down ?? null)}</b>
            </span>
            <span className="lg">
              <i style={{ background: "var(--v2)" }} />
              {t("ส่ง", "Up")} <b>{formatRate(flow?.up ?? null)}</b>
            </span>
            <span className="mut grow">{when}</span>
          </div>
          <Chart
            {...chart}
            top={formatRate(top)}
            label={`${t("กราฟเครือข่าย กดลูกศรซ้ายขวาเพื่อดูย้อนหลัง", "Network chart. Use the left and right arrows to look back.")} ${when}`}
            series={[
              { ...lines(flows.map((flow) => flow?.down ?? null), top), color: "var(--v1)" },
              { ...lines(flows.map((flow) => flow?.up ?? null), top), color: "var(--v2)" },
            ]}
          />
          {sample.networks.map((card) => (
            <div key={card.name} className="kv">
              <b className="mono">{card.name}</b>
              <span className="mut grow cut" title={t("รับและส่งตั้งแต่เปิดเครื่อง", "Received and sent since the server started")}>
                {t("รวม", "Total")} {formatSize(card.receivedTotal)} / {formatSize(card.sentTotal)}
              </span>
              <span className="nm">
                <ArrowDown size={13} />
                {formatRate(card.received)}
              </span>
              <span className="nm">
                <ArrowUp size={13} />
                {formatRate(card.sent)}
              </span>
            </div>
          ))}
        </div>

        <div className="box">
          <div className="hh">
            <h2 className="grow">{t("โปรเซสที่ใช้มากที่สุด", "Busiest processes")}</h2>
            <Segments
              label={t("เรียงตาม", "Sort by")}
              value={sort}
              options={[
                ["cpu", "CPU"],
                ["memory", t("หน่วยความจำ", "Memory")],
              ]}
              onChange={setSort}
            />
          </div>
          <table className="tb pr">
            <thead>
              <tr>
                <th scope="col" style={{ width: "34%" }}>{t("ชื่อ", "Name")}</th>
                <th scope="col" style={{ width: "20%" }}>{t("ผู้ใช้", "User")}</th>
                <th scope="col" style={{ width: "28%" }}>CPU</th>
                <th scope="col" style={{ width: "18%" }}>RAM</th>
              </tr>
            </thead>
            <tbody>
              {processes.map((process) => (
                <tr key={process.pid} title={`PID ${process.pid}`}>
                  <th scope="row" className="mono">{process.name}</th>
                  <td className="mut">{process.user}</td>
                  <td>
                    <div className="row" style={{ gap: 8 }}>
                      <span style={{ width: 52 }}>{formatPercent(process.cpu, 1)}</span>
                      <span className="bar grow">
                        <i style={{ width: `${((process.cpu ?? 0) / busiest) * 100}%` }} />
                      </span>
                    </div>
                  </td>
                  <td>{formatSize(process.memory)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          <p className="mut" style={{ fontSize: 12.5 }}>
            {t("CPU 100% เท่ากับหนึ่งคอร์ จึงเกิน 100% ได้", "CPU: 100% is one core, so it can pass 100%.")}
            {latest.processes.isPartial &&
              t(
                " เซิร์ฟเวอร์นี้ให้เห็นเฉพาะโปรเซสของบัญชีที่ใช้เชื่อมต่อ",
                " This server only shows processes of the account you signed in with.",
              )}
          </p>
        </div>
      </div>

      <div className="hc">
        <div className="box">
          <div className="hh">
            <h2>{t("หน่วยความจำ", "Memory")}</h2>
            {memory ? (
              <>
                <b className="big">{formatSize(memory.used)}</b>
                <span className="mut grow">{t(`จาก ${formatSize(memory.total)}`, `of ${formatSize(memory.total)}`)}</span>
                <span className="mut">{when}</span>
              </>
            ) : (
              unknown
            )}
          </div>
          {memory && (
            <>
              <Chart
                {...chart}
                top={formatSize(memory.total)}
                label={`${t("กราฟหน่วยความจำ กดลูกศรซ้ายขวาเพื่อดูย้อนหลัง", "Memory chart. Use the left and right arrows to look back.")} ${when} ${formatSize(memory.used)}`}
                series={[
                  { ...lines(samples.map((sample) => sample.memory?.used ?? null), memory.total), color: "var(--v1)", filled: true },
                ]}
              />
              <MemoryParts memory={memory} />
            </>
          )}
        </div>

        <div className="box">
          <h2>{t("ดิสก์", "Disks")}</h2>
          {byDisk(sample.disks, latest.mounts).map(({ disk, mounts }) => (
            <div key={disk?.name ?? ""} className="col" style={{ gap: 6 }}>
              {disk && (
                <div className="kv">
                  <b className="mono grow">{disk.name}</b>
                  <span className="mut">
                    {t("อ่าน", "Read")} {formatRate(disk.read)}
                  </span>
                  <span className="mut">
                    {t("เขียน", "Write")} {formatRate(disk.write)}
                  </span>
                </div>
              )}
              {mounts.map((mount) => {
                const full = fullness(mount);
                const isHot = full >= diskLimit;
                return (
                  <div key={mount.path} className="dsk">
                    <div className="row">
                      <span className="mono cut">{mount.path}</span>
                      <span className="mut grow cut">{mount.device.replace(/^\/dev\//, "")}</span>
                      {isHot && <span className="y">{t("ใกล้เต็ม", "Nearly full")}</span>}
                      <b className={isHot ? "y" : ""}>{full}%</b>
                    </div>
                    <div className={`bar ${isHot ? "hot" : ""}`}>
                      <i style={{ width: `${full}%` }} />
                    </div>
                    <span className="mut" style={{ fontSize: 12.5 }}>
                      {t(
                        `ว่าง ${formatSize(mount.available)} จาก ${formatSize(mount.total)}`,
                        `${formatSize(mount.available)} of ${formatSize(mount.total)} free`,
                      )}
                    </span>
                  </div>
                );
              })}
            </div>
          ))}
          {!latest.mounts.length && !sample.disks.length && unknown}
        </div>

        <div className="box">
          <h2>{t("คนที่เข้าใช้อยู่", "Signed in")}</h2>
          {latest.users?.map((user) => (
            <div key={`${user.name} ${user.terminal} ${user.since}`} className="kv">
              <b>{user.name}</b>
              <span className="mono mut grow cut">{user.from ?? user.terminal}</span>
              <span className="mut">{user.since}</span>
            </div>
          ))}
          {latest.users?.length === 0 && <span className="mut">{t("ไม่มีใครเปิด shell อยู่", "Nobody has a shell open")}</span>}
          {!latest.users && unknown}
        </div>

        <div className="box">
          <div className="hh">
            <h2 className="grow">{t("อุณหภูมิ", "Temperature")}</h2>
            {!latest.temperatures.length && unknown}
          </div>
          {latest.temperatures.map((sensor, index) => (
            <div key={index} className="kv">
              <span className="grow cut">{sensor.name}</span>
              <b>{sensor.celsius.toFixed(0)}°C</b>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

const CACHE_COLOR = "color-mix(in srgb, var(--v1) 42%, var(--panel))";

function MemoryParts({ memory }: { memory: NonNullable<Sample["memory"]> }) {
  const t = useText();
  // Some of the cache can count as used, such as shared memory, so it only fills what is left.
  const cached = Math.min(memory.cached, memory.total - memory.used);
  const free = memory.total - memory.used - cached;
  const part = (bytes: number) => `${(bytes / memory.total) * 100}%`;
  return (
    <>
      <div className="stk" aria-hidden="true">
        <i style={{ width: part(memory.used), background: "var(--v1)" }} />
        <i style={{ width: part(cached), background: CACHE_COLOR }} />
      </div>
      <div className="row" style={{ flexWrap: "wrap", gap: "4px 16px" }}>
        <span className="lg">
          <i style={{ background: "var(--v1)" }} />
          {t("ใช้จริง", "In use")} <b>{formatSize(memory.used)}</b>
        </span>
        <span className="lg">
          <i style={{ background: CACHE_COLOR }} />
          {t("แคช", "Cache")} <b>{formatSize(cached)}</b>
        </span>
        <span className="lg">
          <i style={{ background: "var(--line)" }} />
          {t("ว่าง", "Free")} <b>{formatSize(free)}</b>
        </span>
        <span className="lg">
          Swap{" "}
          <b>
            {memory.swapTotal ? `${formatSize(memory.swapUsed)} / ${formatSize(memory.swapTotal)}` : t("ไม่มี", "None")}
          </b>
        </span>
      </div>
    </>
  );
}

function Chart(props: {
  label: string;
  top: string;
  from: string;
  series: { line: string; area: string; color: string; filled?: boolean }[];
  /** Where the picked moment is, from 0 to 1. */
  cursor: number | null;
  onPoint: (x: number) => void;
  onStep: (step: number) => void;
  onLeave: () => void;
}) {
  const t = useText();
  return (
    <>
      <div
        className="ch"
        tabIndex={0}
        role="img"
        aria-label={props.label}
        onPointerMove={(event) => {
          const { left, width } = event.currentTarget.getBoundingClientRect();
          props.onPoint((event.clientX - left) / width);
        }}
        onPointerLeave={props.onLeave}
        onBlur={props.onLeave}
        onKeyDown={(event) => {
          const step = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
          if (!step) return;
          event.preventDefault();
          props.onStep(step);
        }}
      >
        <svg width="100%" height={CHART.height} viewBox={`0 0 ${CHART.width} ${CHART.height}`} preserveAspectRatio="none">
          <path d="M0 1H600M0 60H600M0 119.500H600" stroke="var(--line)" vectorEffect="non-scaling-stroke" />
          {props.series.map(({ line, area, color, filled }) => (
            <g key={color}>
              {filled && <path d={area} fill={color} opacity=".14" />}
              <path
                d={line}
                fill="none"
                stroke={color}
                strokeWidth="2"
                strokeLinejoin="round"
                strokeLinecap="round"
                vectorEffect="non-scaling-stroke"
              />
            </g>
          ))}
        </svg>
        <span className="yl">{props.top}</span>
        {props.cursor !== null && <i className="cx" style={{ left: `${props.cursor * 100}%` }} />}
      </div>
      <div className="xl">
        <span>{props.from}</span>
        <span>{t("ตอนนี้", "Now")}</span>
      </div>
    </>
  );
}
