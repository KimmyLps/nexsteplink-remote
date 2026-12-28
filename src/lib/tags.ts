import type { ServerTag } from "../ipc/bindings/ServerTag";

/** Thai name, English name and value. Chosen to stay visible on both themes. */
export const TAG_COLORS: [string, string, string][] = [
  ["แดง", "Red", "#E0675C"],
  ["ส้ม", "Orange", "#D9822B"],
  ["เหลือง", "Yellow", "#BC9A10"],
  ["เขียว", "Green", "#46A364"],
  ["เขียวน้ำทะเล", "Sea green", "#2C9C9C"],
  ["น้ำเงิน", "Blue", "#4C8BE0"],
  ["ม่วง", "Purple", "#9A6FE0"],
  ["ชมพู", "Pink", "#D062A6"],
];

/** The first colour no tag has yet, or the next in turn once all are taken. */
export function nextTagColor(tags: ServerTag[]): string {
  const values = TAG_COLORS.map(([, , value]) => value);
  return values.find((value) => tags.every((tag) => tag.color !== value)) ?? values[tags.length % values.length]!;
}

/** How many of the servers have the tag. */
export function tagState(servers: { tagIds: string[] }[], tagId: string): "all" | "some" | "none" {
  const tagged = servers.filter((server) => server.tagIds.includes(tagId)).length;
  if (!tagged) return "none";
  return tagged === servers.length ? "all" : "some";
}
