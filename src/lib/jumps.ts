import type { ServerView } from "../ipc/bindings/ServerView";

type Hop = Pick<ServerView, "id" | "jumpServerId">;

/** The servers passed on the way, from the first one this computer connects to, to the server itself. */
export function wayTo<T extends Hop>(servers: T[], id: string | null): T[] {
  const way: T[] = [];
  let next = servers.find((server) => server.id === id);
  while (next && !way.includes(next)) {
    way.unshift(next);
    const { jumpServerId } = next;
    next = servers.find((server) => server.id === jumpServerId);
  }
  return way;
}

/** The servers that `id` could be reached through without going round in a circle. */
export function jumpChoices<T extends Hop>(servers: T[], id: string | null): T[] {
  return servers.filter((server) => id === null || !wayTo(servers, server.id).some((hop) => hop.id === id));
}

/** The names of the servers passed on the way, such as "bastion, lab-gw". Empty when it is reached directly. */
export function passedNames(servers: (Hop & Pick<ServerView, "name">)[], id: string | null): string {
  return wayTo(servers, id).slice(0, -1).map((server) => server.name).join(", ");
}
