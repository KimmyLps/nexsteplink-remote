// Writes an unsigned MSIX: a zip with a block map, which holds a hash of every 64 KB, and a list
// of content types. Microsoft describes both parts under "App package block map" and in the Open
// Packaging Conventions. The Store checks the package and signs it.
import { createHash } from "node:crypto";
import { constants, crc32, deflateRawSync } from "node:zlib";

const BLOCK = 64 * 1024;
const CONTENT_TYPES = {
  dll: "application/x-msdownload",
  exe: "application/x-msdownload",
  png: "image/png",
  txt: "text/plain",
  xml: "application/vnd.ms-appx.manifest+xml",
};
const XML = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>\n';

/** @param {{ name: string, data: Buffer }[]} files with `/` in names and the manifest last */
export function packMsix(files) {
  const entries = files.map(({ name, data }) => {
    if (!/^[\w./-]+$/.test(name)) throw new Error(`Unsupported file name: ${name}`);
    return entry(name, data, !name.endsWith(".png"));
  });
  const extensions = [...new Set(files.map(({ name }) => name.split(".").pop()))];
  const types = extensions.map((extension) => {
    const type = CONTENT_TYPES[extension];
    if (!type) throw new Error(`No content type for .${extension}`);
    return `<Default Extension="${extension}" ContentType="${type}"/>`;
  });
  const contentTypes =
    `${XML}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">${types.join("")}` +
    '<Override PartName="/AppxBlockMap.xml" ContentType="application/vnd.ms-appx.blockmap+xml"/></Types>';
  return zip([
    ...entries,
    entry("AppxBlockMap.xml", Buffer.from(blockMap(entries)), true),
    entry("[Content_Types].xml", Buffer.from(contentTypes), true),
  ]);
}

/** Every block is compressed so that it can be read without the ones before it. */
function entry(name, data, compress) {
  const blocks = [];
  const parts = [];
  for (let start = 0; start < data.length; start += BLOCK) {
    const block = data.subarray(start, start + BLOCK);
    const stored = compress ? deflateRawSync(block, { level: 9, finishFlush: constants.Z_FULL_FLUSH }) : block;
    parts.push(stored);
    blocks.push({ hash: createHash("sha256").update(block).digest("base64"), size: stored.length });
  }
  // An empty last block ends the stream. The block map does not count it.
  if (compress) parts.push(Buffer.from([3, 0]));
  return { name, size: data.length, crc: crc32(data), compress, blocks, body: Buffer.concat(parts) };
}

function blockMap(entries) {
  const files = entries.map(({ name, size, compress, blocks }) => {
    const hashes = blocks.map((block) => `<Block Hash="${block.hash}"${compress ? ` Size="${block.size}"` : ""}/>`);
    const path = name.replaceAll("/", "\\");
    return `<File Name="${path}" Size="${size}" LfhSize="${30 + name.length}">${hashes.join("")}</File>`;
  });
  return (
    `${XML}<BlockMap xmlns="http://schemas.microsoft.com/appx/2010/blockmap" ` +
    `HashMethod="http://www.w3.org/2001/04/xmlenc#sha256">${files.join("")}</BlockMap>`
  );
}

function zip(entries) {
  const parts = [];
  const directory = [];
  let offset = 0;
  for (const { name, size, crc, compress, body } of entries) {
    // Shared by both headers: version, flags, method, time, date, checksum, sizes, name length.
    const common = Buffer.alloc(26);
    common.writeUInt16LE(20, 0);
    common.writeUInt16LE(compress ? 8 : 0, 4);
    common.writeUInt16LE(0x21, 8); // 1980-01-01, so the same input gives the same package
    common.writeUInt32LE(crc, 10);
    common.writeUInt32LE(body.length, 14);
    common.writeUInt32LE(size, 18);
    common.writeUInt16LE(name.length, 22);
    const file = Buffer.concat([Buffer.from("PK\x03\x04"), common, Buffer.from(name), body]);
    const tail = Buffer.alloc(14);
    tail.writeUInt32LE(offset, 10);
    directory.push(Buffer.from("PK\x01\x02\x14\x00"), common, tail, Buffer.from(name));
    parts.push(file);
    offset += file.length;
  }
  const list = Buffer.concat(directory);
  const end = Buffer.alloc(22);
  end.write("PK\x05\x06");
  end.writeUInt16LE(entries.length, 8);
  end.writeUInt16LE(entries.length, 10);
  end.writeUInt32LE(list.length, 12);
  end.writeUInt32LE(offset, 16);
  return Buffer.concat([...parts, list, end]);
}
