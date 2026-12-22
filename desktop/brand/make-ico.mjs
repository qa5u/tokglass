// Build a multi-size .ico from PNG and BMP inputs.
//
//   node make-ico.mjs out.ico icon-256.png icon-48.bmp icon-32.bmp icon-16.bmp
//
// PNG entries are embedded as PNG (fine for 256px). BMP entries are stored as
// classic 32-bit DIBs, which the Windows taskbar's image lists handle more
// reliably than PNG-compressed small icons.
import { readFileSync, writeFileSync, mkdirSync } from "node:fs";
import { dirname } from "node:path";

const [outPath, ...inputs] = process.argv.slice(2);

function fromPng(data) {
  const w = data.readUInt32BE(16);
  const h = data.readUInt32BE(20);
  return { data, w, h };
}

function fromBmp(data) {
  // BITMAPFILEHEADER is 14 bytes; the DIB follows.
  const dib = Buffer.from(data.subarray(14));
  const w = dib.readInt32LE(4);
  const h = Math.abs(dib.readInt32LE(8));
  const bpp = dib.readUInt16LE(14);
  if (bpp !== 32) throw new Error(`BMP must be 32-bit, got ${bpp}`);
  // ICO stores XOR + AND heights together, so double the DIB height.
  dib.writeInt32LE(h * 2, 8);
  const maskRow = ((w + 31) >> 5) << 2;
  const mask = Buffer.alloc(maskRow * h);
  return { data: Buffer.concat([dib, mask]), w, h };
}

const images = inputs.map((p) => {
  const data = readFileSync(p);
  return p.toLowerCase().endsWith(".bmp") ? fromBmp(data) : fromPng(data);
});

const header = Buffer.alloc(6);
header.writeUInt16LE(0, 0);
header.writeUInt16LE(1, 2);
header.writeUInt16LE(images.length, 4);

const entries = [];
let offset = 6 + images.length * 16;
for (const image of images) {
  const entry = Buffer.alloc(16);
  entry.writeUInt8(image.w >= 256 ? 0 : image.w, 0);
  entry.writeUInt8(image.h >= 256 ? 0 : image.h, 1);
  entry.writeUInt8(0, 2); // palette
  entry.writeUInt8(0, 3); // reserved
  entry.writeUInt16LE(1, 4); // colour planes
  entry.writeUInt16LE(32, 6); // bits per pixel
  entry.writeUInt32LE(image.data.length, 8);
  entry.writeUInt32LE(offset, 12);
  offset += image.data.length;
  entries.push({ entry, data: image.data });
}

mkdirSync(dirname(outPath), { recursive: true });
writeFileSync(
  outPath,
  Buffer.concat([header, ...entries.map((e) => e.entry), ...entries.map((e) => e.data)])
);
console.log(`wrote ${outPath} with ${entries.length} sizes`);
