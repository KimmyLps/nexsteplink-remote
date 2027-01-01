import { ArrowDown, ArrowUp, Clock, Cpu, HardDrive, MemoryStick, Network, Users } from "lucide-react";
import { chartLines, formatDuration, formatPercent, formatRate, fullest, fullness, traffic } from "../lib/machine";
import { formatSize } from "../lib/format";
import { openMonitor, useMonitor } from "../state/monitor";
import { focusPane, serverName } from "../state/sessions";
import { useStore, useText } from "../state/store";

/** How many readings the small chart shows. */
const POINTS = 31;

/** One line under a terminal with the server's state. Opens the full page. */
export function MonitorStrip({ server, paneId }: { server: string; paneId: string }) {
  const diskLimit = useStore((state) => state.settings.notify.diskLimit);
  const t = useText();
  const watch = useMonitor((state) => state.watches[server]);
  // Servers that can't be watched say so on the page. Here it would only take a line away.
  if (!watch || watch.error?.code === "MONITORING_UNSUPPORTED") return null;
  const { latest, samples, error } = watch;
  const recent = samples.slice(-POINTS);
  const start = POINTS - recent.length;
  const points = recent.map((sample, index) => ({
    x: (start + index) / (POINTS - 1),
    value: sample.cpu?.total ?? null,
  }));
  const network = latest && traffic(latest.networks);
  const mount = latest && fullest(latest.mounts);
  const full = mount ? fullness(mount) : 0;
  const label = t(`ดูสถานะละเอียดของ ${serverName(server)}`, `Open full status of ${serverName(server)}`);
  return (
    <button
      className="mon"
      aria-label={label}
      title={label}
      onClick={() => {
        focusPane(paneId);
        openMonitor(server, "overview");
      }}
    >
      {error && !latest && <span>{t("อ่านสถานะไม่ได้ กำลังลองใหม่", "Couldn't read the status. Trying again.")}</span>}
      {!error && !latest?.cpu && <span>{t("กำลังอ่านค่าครั้งแรก", "Taking the first readings")}</span>}
      {latest?.cpu && (
        <span className="mg">
          <Cpu size={14} />
          CPU
          <svg className="spark" width="60" height="16" viewBox="0 0 600 120" preserveAspectRatio="none" aria-hidden="true">
            <path
              d={chartLines(points, 100, 1).line}
              fill="none"
              stroke="var(--v1)"
              strokeWidth="1.5"
              strokeLinejoin="round"
              vectorEffect="non-scaling-stroke"
            />
          </svg>
          <b>{formatPercent(latest.cpu.total)}</b>
        </span>
      )}
      {latest?.memory && (
        <span className="mg">
          <MemoryStick size={14} />
          RAM
          <span className="bar">
            <i style={{ width: `${(latest.memory.used / latest.memory.total) * 100}%` }} />
          </span>
          <b>
            {formatSize(latest.memory.used)} / {formatSize(latest.memory.total)}
          </b>
        </span>
      )}
      {network && (
        <span className="mg m2">
          <Network size={14} />
          <ArrowDown size={12} />
          <b>{formatRate(network.down)}</b>
          <ArrowUp size={12} />
          <b>{formatRate(network.up)}</b>
        </span>
      )}
      {mount && (
        <span className={`mg ${full >= diskLimit ? "y" : ""}`}>
          <HardDrive size={14} />
          <b>
            {mount.path} {full}%
          </b>
        </span>
      )}
      {latest && (
        <span className="mg m2">
          <Clock size={14} />
          {t("เปิดมา", "Up")} {formatDuration(latest.uptimeSeconds, t)}
        </span>
      )}
      {latest?.users && latest.users.length > 0 && (
        <span className="mg m2">
          <Users size={14} />
          {t(`${latest.users.length} คนใช้อยู่`, `${latest.users.length} signed in`)}
        </span>
      )}
    </button>
  );
}
