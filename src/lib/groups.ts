import type { ServerGroup } from "../ipc/bindings/ServerGroup";
import type { ServerView } from "../ipc/bindings/ServerView";

/** Stands for "no group" where a key is needed: the ungrouped rows, a select option. */
export const NO_GROUP = "";

export type TableRow =
  | {
      kind: "group";
      /** `null` is the row for servers without a group. */
      group: ServerGroup | null;
      depth: number;
      open: boolean;
      /** Every server shown inside, at any level. */
      servers: ServerView[];
    }
  | { kind: "server"; server: ServerView; depth: number };

function childrenOf(groups: ServerGroup[]): Map<string | null, ServerGroup[]> {
  const children = new Map<string | null, ServerGroup[]>();
  for (const group of groups) {
    const siblings = children.get(group.parentId);
    if (siblings) siblings.push(group);
    else children.set(group.parentId, [group]);
  }
  return children;
}

/** Every group with its depth, each parent before its children. `skip` is left out with all it contains. */
export function groupTree(groups: ServerGroup[], skip?: string): { group: ServerGroup; depth: number }[] {
  const children = childrenOf(groups);
  const walk = (parentId: string | null, depth: number): { group: ServerGroup; depth: number }[] =>
    (children.get(parentId) ?? [])
      .filter((group) => group.id !== skip)
      .flatMap((group) => [{ group, depth }, ...walk(group.id, depth + 1)]);
  return walk(null, 0);
}

/** "Online shop / Databases", or nothing without a group. */
export function groupPath(groups: ServerGroup[], id: string | null): string {
  const names: string[] = [];
  let group = groups.find((group) => group.id === id);
  while (group) {
    names.unshift(group.name);
    const { parentId } = group;
    group = groups.find((other) => other.id === parentId);
  }
  return names.join(" / ");
}

/** Whether `id` is the group `ancestorId` or somewhere inside it. */
export function isWithin(groups: ServerGroup[], id: string | null, ancestorId: string): boolean {
  while (id !== null) {
    if (id === ancestorId) return true;
    const current = id;
    id = groups.find((group) => group.id === current)?.parentId ?? null;
  }
  return false;
}

/** Compares names the way the core does when it refuses duplicates. */
export function sameName(a: string, b: string): boolean {
  return a.trim().toLowerCase() === b.trim().toLowerCase();
}

/** The rows of the server table: subgroups before servers, ungrouped servers last. */
export function groupRows(
  groups: ServerGroup[],
  servers: ServerView[],
  collapsed: ReadonlySet<string>,
  show: { emptyGroups: boolean; ungrouped: boolean },
): TableRow[] {
  const children = childrenOf(groups);
  const members = new Map<string | null, ServerView[]>();
  for (const server of servers) {
    const others = members.get(server.groupId);
    if (others) others.push(server);
    else members.set(server.groupId, [server]);
  }
  const serverRows = (id: string | null, depth: number) =>
    (members.get(id) ?? []).map((server): TableRow => ({ kind: "server", server, depth }));

  const walk = (parentId: string | null, depth: number): { rows: TableRow[]; servers: ServerView[] } => {
    const all = { rows: [] as TableRow[], servers: [] as ServerView[] };
    for (const group of children.get(parentId) ?? []) {
      const inside = walk(group.id, depth + 1);
      const contents = [...inside.servers, ...(members.get(group.id) ?? [])];
      if (!contents.length && !show.emptyGroups) continue;
      const open = !collapsed.has(group.id);
      all.servers.push(...contents);
      all.rows.push({ kind: "group", group, depth, open, servers: contents });
      if (open) all.rows.push(...inside.rows, ...serverRows(group.id, depth + 1));
    }
    return all;
  };

  const { rows } = walk(null, 0);
  const loose = members.get(null) ?? [];
  if (loose.length || show.ungrouped) {
    const open = !collapsed.has(NO_GROUP);
    rows.push({ kind: "group", group: null, depth: 0, open, servers: loose });
    if (open) rows.push(...serverRows(null, 1));
  }
  return rows;
}
