// Places that programs outside the app reach through one of its VPNs: reading the address the user has, and
// what can be filled in from it.
import type { BrowserKind } from "../ipc/bindings/BrowserKind";
import type { DestinationKind } from "../ipc/bindings/DestinationKind";

export const BROWSERS: Record<BrowserKind, string> = {
  edge: "Microsoft Edge",
  chrome: "Google Chrome",
  firefox: "Firefox",
  brave: "Brave",
  vivaldi: "Vivaldi",
  opera: "Opera",
  operaGx: "Opera GX",
  chromium: "Chromium",
};

/** In Thai and in English. */
export type Words = [string, string];

/** Name and usual port. */
export const DESTINATION_KINDS: Record<DestinationKind, { name: string; port: number | null }> = {
  mysql: { name: "MySQL", port: 3306 },
  postgres: { name: "PostgreSQL", port: 5432 },
  mongodb: { name: "MongoDB", port: 27017 },
  redis: { name: "Redis", port: 6379 },
  sqlserver: { name: "SQL Server", port: 1433 },
  other: { name: "TCP", port: null },
  web: { name: "Web", port: 443 },
};

const SCHEMES: Record<string, DestinationKind> = {
  mysql: "mysql",
  mariadb: "mysql",
  postgres: "postgres",
  postgresql: "postgres",
  mongodb: "mongodb",
  redis: "redis",
  rediss: "redis",
  sqlserver: "sqlserver",
  http: "web",
  https: "web",
};
const WEB_PORTS = [80, 443, 8080, 8443];

export interface Address {
  host: string;
  port: number | null;
  /** `null` when neither the link nor the port tells. */
  kind: DestinationKind | null;
  /** The page, for a website. */
  url: string | null;
  /** A password came along. It isn't kept. */
  hasPassword: boolean;
}

function withUser(user: string): RegExp {
  return new RegExp(`^(?:([a-z][a-z0-9+.-]*)://)?(?:(${user})@)?(\\[[^\\]]+\\]|[^:/?#;,@\\s]+)(?::(?!//)(\\d*))?([/?#;].*)?$`, "i");
}

/** Reads `host:port`, a connection link, or a web address. Nothing typed gives `null`. */
export function readAddress(raw: string): Address | { error: Words } | null {
  const text = raw.trim().replace(/^jdbc:/i, "");
  if (!text) return null;
  // An "@" may also be in the page or the options, and a password may hold any sign.
  const match = withUser("[^/?#]*").exec(text) ?? withUser(".*").exec(text);
  const scheme = match?.[1]?.toLowerCase() ?? "";
  if (/^mongodb\+srv:/i.test(text)) {
    return {
      error: [
        "ลิงก์แบบ mongodb+srv ซ่อนชื่อเครื่องจริงไว้ ขอชื่อเครื่องกับพอร์ตจากผู้ดูแล DB แล้วใส่แบบ host:27017",
        "A mongodb+srv link hides the real servers. Ask the database admin for a server and port, and enter it as host:27017.",
      ],
    };
  }
  const hosts = text.replace(/^[a-z][a-z0-9+.-]*:\/\//i, "").replace(/^[^/?#]*@/, "");
  if (/^[^/?#;]*,/.test(hosts)) {
    return { error: ["ใส่ทีละเครื่อง ถ้ามีหลายเครื่องให้เพิ่มแยกกัน", "Enter one server at a time. Add the others separately."] };
  }
  if (!match) {
    return { error: ["อ่านที่อยู่นี้ไม่ได้ ใส่แบบ 10.20.4.15:3306 หรือ https://…", "Cannot read this address. Use 10.20.4.15:3306 or https://…"] };
  }
  if (scheme && !SCHEMES[scheme]) {
    return { error: [`ยังไม่รองรับ ${scheme}:// ใส่แบบ host:port แทน`, `${scheme}:// is not supported. Enter host:port instead.`] };
  }
  const host = match[3]!.toLowerCase().replace(/\.$/, "");
  if (/^(localhost|127\.\d+\.\d+\.\d+|0\.0\.0\.0|\[::1?\])$/.test(host)) {
    return {
      error: ["ที่อยู่นี้คือเครื่องของคุณเอง ใส่ที่อยู่จริงของ DB ที่อยู่หลัง VPN", "This address is your own computer. Enter the database’s real address behind the VPN."],
    };
  }
  if (host.startsWith("[")) {
    return { error: ["VPN ในโปรแกรมนี้ใช้ได้เฉพาะ IPv4 ใส่ที่อยู่ IPv4 หรือชื่อเครื่อง", "VPNs in this app carry IPv4 only. Enter an IPv4 address or a name."] };
  }
  const given = match[4] ? Number(match[4]) : null;
  if (given !== null && !(given >= 1 && given <= 65535)) {
    return { error: ["พอร์ตต้องอยู่ระหว่าง 1 ถึง 65535", "Port must be between 1 and 65535"] };
  }
  const kind = SCHEMES[scheme] ?? kindOf(given);
  const isPlain = scheme ? scheme === "http" : given === 80 || given === 8080;
  const port = given ?? (kind === "web" ? (isPlain ? 80 : 443) : kind && DESTINATION_KINDS[kind].port);
  const url = `${isPlain ? "http" : "https"}://${host}${port === (isPlain ? 80 : 443) ? "" : `:${port}`}${match[5] ?? "/"}`;
  return { host, port, kind, url: kind === "web" ? url : null, hasPassword: /:./.test(match[2] ?? "") };
}

function kindOf(port: number | null): DestinationKind | null {
  if (port === null) return null;
  if (WEB_PORTS.includes(port)) return "web";
  const known = Object.entries(DESTINATION_KINDS).find(([, one]) => one.port === port);
  return (known?.[0] as DestinationKind | undefined) ?? "other";
}

function number(address: string): number | null {
  const parts = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(address)?.slice(1).map(Number);
  return parts?.every((part) => part <= 255) ? parts.reduce((all, part) => all * 256 + part, 0) : null;
}

/** Whether an address is in one of the ranges. `null` for a name, or when no range is known. */
export function isWithin(host: string, networks: string[]): boolean | null {
  const address = number(host);
  if (address === null || !networks.length) return null;
  return networks.some((network) => {
    const [base = "", prefix = "32"] = network.split("/");
    const start = number(base);
    const size = 2 ** (32 - Number(prefix));
    return start !== null && Math.floor(address / size) === Math.floor(start / size);
  });
}

/** The VPNs that can lead to an address. With only one VPN there is nothing to choose. */
export function vpnsFor(host: string, vpns: { id: string; networks: string[] }[]): string[] {
  if (vpns.length === 1) return [vpns[0]!.id];
  return vpns.filter(({ networks }) => isWithin(host, networks)).map(({ id }) => id);
}

/** A name that isn't taken. The same address is often behind more than one VPN. */
export function destinationName(kind: DestinationKind, host: string, port: number, vpn: string, taken: string[]): string {
  const name = kind === "web" ? host : `${DESTINATION_KINDS[kind].name} ${host}`;
  const names = [name, `${name}:${port}`, `${name} (${vpn})`, `${name}:${port} (${vpn})`];
  const used = new Set(taken.map((one) => one.toLowerCase()));
  return names.find((one) => !used.has(one.toLowerCase())) ?? name;
}

export function isDatabase(kind: DestinationKind): boolean {
  return kind !== "web" && kind !== "other";
}

export const LOCAL_HOST = "127.0.0.1";
