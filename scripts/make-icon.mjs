// 生成应用图标源图（1024x1024 PNG）：三路来源汇聚到一个出口。
// 用法：node scripts/make-icon.mjs [输出路径]
// 不依赖任何第三方包，随后由 `tauri icon` 派生各尺寸图标。
import { deflateSync, crc32 } from 'node:zlib';
import { mkdirSync, writeFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const SIZE = 1024;
const here = dirname(fileURLToPath(import.meta.url));
const out = resolve(process.argv[2] ?? resolve(here, '../src-tauri/app-icon.png'));

const clamp01 = (v) => (v < 0 ? 0 : v > 1 ? 1 : v);
// 用 1.5px 的平滑带做抗锯齿：d 为有符号距离，负数在图形内部。
const cover = (d) => clamp01(0.5 - d / 1.5);

function sdRoundRect(x, y, cx, cy, half, r) {
  const qx = Math.abs(x - cx) - (half - r);
  const qy = Math.abs(y - cy) - (half - r);
  const ax = Math.max(qx, 0);
  const ay = Math.max(qy, 0);
  return Math.hypot(ax, ay) + Math.min(Math.max(qx, qy), 0) - r;
}

function sdSegment(px, py, ax, ay, bx, by) {
  const abx = bx - ax;
  const aby = by - ay;
  const apx = px - ax;
  const apy = py - ay;
  const t = clamp01((apx * abx + apy * aby) / (abx * abx + aby * aby));
  return Math.hypot(apx - abx * t, apy - aby * t);
}

const lerp = (a, b, t) => a + (b - a) * t;
const BG_A = [15, 23, 42];
const BG_B = [8, 12, 24];
const LINE = [45, 212, 191];
const NODE = [241, 245, 249];

// macOS 图标规范：1024 画布上圆角方块约占 824（四周各留 ~100px 透明留白），
// 满幅图标在程序坞里会比相邻应用显大一圈。内部图形按同一比例缩放。
const TILE_HALF = 412; // 824 / 2
const TILE_R = 185; // 224 * (824 / 1024)
const ART_SCALE = 0.805;
const layout = (v) => 512 + (v - 512) * ART_SCALE;

const sources = [
  [layout(270), layout(282)],
  [layout(270), layout(512)],
  [layout(270), layout(742)],
];
const target = [layout(760), layout(512)];
const SOURCE_R = 66 * ART_SCALE;
const TARGET_R = 104 * ART_SCALE;
const LINE_HALF = 17 * ART_SCALE;

const raw = Buffer.alloc((SIZE * 4 + 1) * SIZE);
const rgba = Buffer.alloc(SIZE * SIZE * 4);

for (let y = 0; y < SIZE; y++) {
  raw[y * (SIZE * 4 + 1)] = 0; // 过滤器类型：None
  for (let x = 0; x < SIZE; x++) {
    const i = (y * SIZE + x) * 4;
    const bgCover = cover(sdRoundRect(x + 0.5, y + 0.5, 512, 512, TILE_HALF, TILE_R));
    if (bgCover <= 0) {
      continue; // 透明
    }
    const diag = (x + y) / (2 * SIZE);
    const dt = Math.hypot(x + 0.5 - target[0], y + 0.5 - target[1]);
    // 连线止于出口圆环外沿，不压进环内。
    const outsideTarget = clamp01((dt - TARGET_R) / 1.5);
    let r = lerp(BG_A[0], BG_B[0], diag);
    let g = lerp(BG_A[1], BG_B[1], diag);
    let b = lerp(BG_A[2], BG_B[2], diag);
    let a = bgCover;

    for (const [sx, sy] of sources) {
      const c =
        cover(sdSegment(x + 0.5, y + 0.5, sx, sy, target[0], target[1]) - LINE_HALF) *
        0.9 *
        outsideTarget;
      if (c > 0) {
        r = lerp(r, LINE[0], c);
        g = lerp(g, LINE[1], c);
        b = lerp(b, LINE[2], c);
      }
    }
    for (const [sx, sy] of sources) {
      const c = cover(Math.hypot(x + 0.5 - sx, y + 0.5 - sy) - SOURCE_R);
      if (c > 0) {
        r = lerp(r, NODE[0], c);
        g = lerp(g, NODE[1], c);
        b = lerp(b, NODE[2], c);
      }
    }
    // 出口节点：浅色圆环 + 青色实心，表达"统一出口"。
    const ring = cover(Math.abs(dt - (TARGET_R - 14)) - 14);
    const core = cover(dt - (TARGET_R - 42));
    if (ring > 0) {
      r = lerp(r, NODE[0], ring);
      g = lerp(g, NODE[1], ring);
      b = lerp(b, NODE[2], ring);
    }
    if (core > 0) {
      r = lerp(r, LINE[0], core);
      g = lerp(g, LINE[1], core);
      b = lerp(b, LINE[2], core);
    }

    rgba[i] = Math.round(r);
    rgba[i + 1] = Math.round(g);
    rgba[i + 2] = Math.round(b);
    rgba[i + 3] = Math.round(a * 255);
    raw[y * (SIZE * 4 + 1) + 1 + x * 4] = rgba[i];
    raw[y * (SIZE * 4 + 1) + 2 + x * 4] = rgba[i + 1];
    raw[y * (SIZE * 4 + 1) + 3 + x * 4] = rgba[i + 2];
    raw[y * (SIZE * 4 + 1) + 4 + x * 4] = rgba[i + 3];
  }
}

function chunk(type, data) {
  const len = Buffer.alloc(4);
  len.writeUInt32BE(data.length);
  const body = Buffer.concat([Buffer.from(type, 'ascii'), data]);
  const crc = Buffer.alloc(4);
  crc.writeUInt32BE(crc32(body) >>> 0);
  return Buffer.concat([len, body, crc]);
}

const ihdr = Buffer.alloc(13);
ihdr.writeUInt32BE(SIZE, 0);
ihdr.writeUInt32BE(SIZE, 4);
ihdr[8] = 8; // 位深
ihdr[9] = 6; // 颜色类型：RGBA
const png = Buffer.concat([
  Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
  chunk('IHDR', ihdr),
  chunk('IDAT', deflateSync(raw, { level: 9 })),
  chunk('IEND', Buffer.alloc(0)),
]);

mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, png);
console.log(`wrote ${out} (${png.length} bytes)`);
