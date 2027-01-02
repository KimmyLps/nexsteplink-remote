import type { Tunnel } from "../ipc/bindings/Tunnel";
import type { TunnelRoute } from "../ipc/bindings/TunnelRoute";

/** Common services: name, their port, and the port to offer on this computer. */
export const SERVICES: [string, number, number][] = [
  ["PostgreSQL", 5432, 5433],
  ["MySQL", 3306, 3307],
  ["Redis", 6379, 6380],
  ["HTTP", 80, 8080],
];

export function address(host: string, port: number | string): string {
  return `${host.includes(":") ? `[${host}]` : host}:${port}`;
}

/** What programs connect to: on the server for a remote tunnel, otherwise on this computer. */
export function entrance({ listenPort }: Pick<TunnelRoute, "listenPort">): string {
  return address("localhost", listenPort);
}

/** The route in one line, with `server` for the end that is on the server. */
export function routeText(route: TunnelRoute, server: string): string {
  if (!route.target) return `SOCKS ${entrance(route)}`;
  const target = address(route.target.host, route.target.port);
  return `${route.kind === "remote" ? address(server, route.listenPort) : entrance(route)} → ${target}`;
}

/** The saved tunnel that already listens on this port of this computer. */
export function sharesPort(tunnels: Tunnel[], port: number, except: string | null): Tunnel | undefined {
  return tunnels.find((tunnel) => tunnel.id !== except && tunnel.kind !== "remote" && tunnel.listenPort === port);
}

/** The first port from `port` on that no saved tunnel listens on, nor anything else of the app. */
export function freePort(tunnels: Tunnel[], port: number, except: string | null, others: (number | null)[] = []): number {
  let free = port;
  while (free < 65535 && (sharesPort(tunnels, free, except) || others.includes(free))) free++;
  return free;
}

export function parsePort(text: string): number | null {
  const port = /^\d{1,5}$/.test(text.trim()) ? Number(text) : 0;
  return port >= 1 && port <= 65535 ? port : null;
}
