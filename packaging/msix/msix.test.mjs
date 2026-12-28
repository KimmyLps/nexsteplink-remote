// @vitest-environment node
import { createHash } from "node:crypto";
import { inflateRawSync, constants } from "node:zlib";
import { expect, it } from "vitest";
import { packMsix } from "./msix.mjs";

it("describes every compressed block so that Windows can check it", () => {
  const program = Buffer.alloc(150_000, "nex remote ");
  const msix = packMsix([
    { name: "nex-remote.exe", data: program },
    { name: "AppxManifest.xml", data: Buffer.from("<Package/>") },
  ]);

  const nameLength = msix.readUInt16LE(26);
  let offset = 30 + nameLength;
  const mapStart = msix.indexOf("AppxBlockMap.xml") + "AppxBlockMap.xml".length;
  const map = inflateRawSync(msix.subarray(mapStart), { finishFlush: constants.Z_SYNC_FLUSH }).toString();
  const file = /<File Name="nex-remote.exe" Size="150000" LfhSize="(\d+)">(.*?)<\/File>/.exec(map);
  expect(Number(file[1])).toBe(offset);

  const blocks = [...file[2].matchAll(/Hash="(.+?)" Size="(\d+)"/g)];
  expect(blocks).toHaveLength(3);
  const read = blocks.map(([, hash, size]) => {
    const body = msix.subarray(offset, offset + Number(size));
    const block = inflateRawSync(body, { finishFlush: constants.Z_SYNC_FLUSH });
    expect(createHash("sha256").update(block).digest("base64")).toBe(hash);
    offset += Number(size);
    return block;
  });
  expect(Buffer.concat(read).equals(program)).toBe(true);
});

it("refuses a file whose type the package can't declare", () => {
  expect(() => packMsix([{ name: "notes.txt", data: Buffer.from("x") }])).toThrow(".txt");
});
