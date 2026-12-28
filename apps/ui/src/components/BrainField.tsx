import React, { memo, useEffect, useMemo, useRef } from "react";
import { isMobileViewport } from "../utils/mobile";
import { TONES, type ThemeMode } from "../utils/palette";
import { getProviderLabel, getProviderToneIndex } from "../utils/providers";

export interface BrainFieldChat {
  chat_id: string;
  title: string;
  custom_title?: string | null;
  provider: string;
  message_count: number;
  tags: string[];
}

export interface BrainHighlight {
  chatId?: string;
  tag?: string;
}

export interface BrainFieldProps {
  chats: BrainFieldChat[];
  theme: ThemeMode;
  /** Ускоряет импульсы во время синхронизации */
  isSyncing?: boolean;
  /** Останавливает цикл отрисовки, когда главная скрыта под меню или окном */
  paused?: boolean;
  /** Откладывает сборку сцены и вступление до первой загрузки чатов */
  waiting?: boolean;
  /** Подсвечивает один чат или область тега */
  highlight?: BrainHighlight | null;
  onSelectChat?: (chatId: string) => void;
}

/** Больше узлов не помогает читаемости, но заметно дороже в отрисовке */
const MAX_CHATS = 600;
const TISSUE_POINTS = 620;
const MAX_LINK = 0.34;
const MAX_LINK_SQ = MAX_LINK * MAX_LINK;
export const DEPTH_BUCKETS = 5;
const PULSE_COUNT = 46;
const INTRO_MS = 1700;
const HIT_RADIUS = 18;

interface Scene {
  count: number;
  /** x, y, z подряд */
  pos: Float32Array;
  /** Откуда точка прилетает при появлении */
  from: Float32Array;
  links: Uint16Array;
  adjacency: number[][];
  /** Индекс чата или -1 для «ткани» */
  chatOf: Int16Array;
}

/** Детерминированный ГПСЧ (mulberry32): форма одинакова при каждом запуске */
export function createRng(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function randomDirection(rng: () => number): [number, number, number] {
  const u = rng() * 2 - 1;
  const phi = rng() * Math.PI * 2;
  const s = Math.sqrt(1 - u * u);
  return [s * Math.cos(phi), u, s * Math.sin(phi)];
}

/** Точка мозга: x — вбок, y — вверх, z — вперёд */
function samplePoint(rng: () => number): [number, number, number] {
  const part = rng();
  const [dx, dy, dz] = randomDirection(rng);

  if (part > 0.96) {
    const t = rng();
    return [dx * 0.07, -0.46 - t * 0.46, -0.2 - t * 0.14 + dz * 0.07];
  }
  if (part > 0.83) {
    return [dx * 0.42, -0.5 + dy * 0.19, -0.66 + dz * 0.27];
  }

  // Полушария: извилины модулируют радиус, часть точек уходит вглубь
  const fold =
    1 + 0.05 * Math.sin(8 * dz + 4 * Math.sin(5 * dy + 2 * dx)) * (0.4 + Math.abs(dx));
  const depth = rng() < 0.76 ? 1 : 0.5 + rng() * 0.45;
  const r = fold * depth;
  const taper = 1 - 0.14 * dz * dz * Math.sign(dz);
  const x = dx * 0.7 * r * taper;
  const y = dy * r * (dy < 0 ? 0.46 : 0.74) + 0.06;
  return [x + Math.sign(dx) * 0.045, y, dz * r];
}

export function buildScene(chats: BrainFieldChat[]): Scene {
  const rng = createRng(20);
  const count = TISSUE_POINTS + chats.length;
  const pos = new Float32Array(count * 3);
  const from = new Float32Array(count * 3);
  const chatOf = new Int16Array(count).fill(-1);

  let minX = Infinity;
  let minY = Infinity;
  let minZ = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  let maxZ = -Infinity;

  for (let i = 0; i < count; i++) {
    const p = samplePoint(rng);
    const d = randomDirection(rng);
    const spread = 1.8 + rng() * 1.6;
    const base = i * 3;
    pos[base] = p[0];
    pos[base + 1] = p[1];
    pos[base + 2] = p[2];
    from[base] = d[0] * spread;
    from[base + 1] = d[1] * spread;
    from[base + 2] = d[2] * spread;
    if (p[0] < minX) minX = p[0];
    if (p[0] > maxX) maxX = p[0];
    if (p[1] < minY) minY = p[1];
    if (p[1] > maxY) maxY = p[1];
    if (p[2] < minZ) minZ = p[2];
    if (p[2] > maxZ) maxZ = p[2];
  }

  // Чаты с общим тегом занимают соседние точки, поэтому тема становится областью
  const byTag = new Map<string, number[]>();
  chats.forEach((chat, i) => {
    const key = chat.tags[0] ?? "";
    const list = byTag.get(key);
    if (list) list.push(i);
    else byTag.set(key, [i]);
  });
  const groups = Array.from(byTag.entries()).sort((a, b) => b[1].length - a[1].length);
  const taken = new Uint8Array(count);
  const free = Array.from({ length: count }, (_, i) => i);
  const distArr = new Float32Array(count);
  const topIdx: number[] = [];
  const topDist: number[] = [];

  groups.forEach(([tag, members], g) => {
    const totalFree = free.length;
    const need = Math.min(totalFree, members.length * 2);
    let order: number[];

    if (tag === "") {
      order = free;
    } else {
      const y = 1 - (2 * (g + 0.5)) / groups.length;
      const phi = g * 2.39996;
      const s = Math.sqrt(1 - y * y);
      const ax = Math.cos(phi) * s * 0.7;
      const ay = y * 0.6 + 0.05;
      const az = Math.sin(phi) * s;

      if (need <= 24 && totalFree > 64) {
        // Для маленьких групп не сортируем весь массив точек, а держим только need ближайших
        topIdx.length = 0;
        topDist.length = 0;
        for (let f = 0; f < totalFree; f++) {
          const i = free[f];
          const base = i * 3;
          const dx = pos[base] - ax;
          const dy = pos[base + 1] - ay;
          const dz = pos[base + 2] - az;
          const d = dx * dx + dy * dy + dz * dz;
          let len = topDist.length;
          if (len === need && d >= topDist[len - 1]) continue;
          if (len < need) {
            topIdx.push(i);
            topDist.push(d);
            len++;
          } else {
            topIdx[len - 1] = i;
            topDist[len - 1] = d;
          }
          let k = len - 1;
          while (k > 0 && topDist[k] < topDist[k - 1]) {
            const td = topDist[k];
            topDist[k] = topDist[k - 1];
            topDist[k - 1] = td;
            const ti = topIdx[k];
            topIdx[k] = topIdx[k - 1];
            topIdx[k - 1] = ti;
            k--;
          }
        }
        order = topIdx;
      } else {
        order = free.slice();
        for (let f = 0; f < totalFree; f++) {
          const i = order[f];
          const base = i * 3;
          const dx = pos[base] - ax;
          const dy = pos[base + 1] - ay;
          const dz = pos[base + 2] - az;
          distArr[i] = dx * dx + dy * dy + dz * dz;
        }
        order.sort((a, b) => distArr[a] - distArr[b] || a - b);
      }
    }

    members.forEach((chatIndex, m) => {
      // Через одну точку: между чатами остаётся ткань, область не слипается
      const slot = order[Math.min(m * 2, totalFree - 1 - (members.length - 1 - m))];
      taken[slot] = 1;
      chatOf[slot] = chatIndex;
    });

    let write = 0;
    for (let f = 0; f < totalFree; f++) {
      const i = free[f];
      if (!taken[i]) free[write++] = i;
    }
    free.length = write;
  });

  // Пространственная сетка с шагом MAX_LINK: ищем только в 27 соседних ячейках
  const invCell = 1 / (MAX_LINK + 1e-6);
  const nx = Math.max(1, Math.floor((maxX - minX) * invCell) + 1);
  const ny = Math.max(1, Math.floor((maxY - minY) * invCell) + 1);
  const nz = Math.max(1, Math.floor((maxZ - minZ) * invCell) + 1);
  const cellHead = new Int32Array(nx * ny * nz).fill(-1);
  const cellNext = new Int32Array(count);
  const cellX = new Int16Array(count);
  const cellY = new Int16Array(count);
  const cellZ = new Int16Array(count);

  for (let i = 0; i < count; i++) {
    const base = i * 3;
    const cx = Math.floor((pos[base] - minX) * invCell);
    const cy = Math.floor((pos[base + 1] - minY) * invCell);
    const cz = Math.floor((pos[base + 2] - minZ) * invCell);
    cellX[i] = cx;
    cellY[i] = cy;
    cellZ[i] = cz;
    const c = (cz * ny + cy) * nx + cx;
    cellNext[i] = cellHead[c];
    cellHead[c] = i;
  }

  const adjacency: number[][] = Array.from({ length: count }, () => []);
  const links: number[] = [];
  for (let i = 0; i < count; i++) {
    const base = i * 3;
    const ix = pos[base];
    const iy = pos[base + 1];
    const iz = pos[base + 2];
    const cx = cellX[i];
    const cy = cellY[i];
    const cz = cellZ[i];
    const x0 = cx > 0 ? cx - 1 : 0;
    const x1 = cx + 1 < nx ? cx + 1 : nx - 1;
    const y0 = cy > 0 ? cy - 1 : 0;
    const y1 = cy + 1 < ny ? cy + 1 : ny - 1;
    const z0 = cz > 0 ? cz - 1 : 0;
    const z1 = cz + 1 < nz ? cz + 1 : nz - 1;

    let j0 = -1;
    let j1 = -1;
    let j2 = -1;
    let d0 = MAX_LINK_SQ;
    let d1 = MAX_LINK_SQ;
    let d2 = MAX_LINK_SQ;

    for (let z = z0; z <= z1; z++) {
      const zOff = z * ny;
      for (let y = y0; y <= y1; y++) {
        const yOff = (zOff + y) * nx;
        for (let x = x0; x <= x1; x++) {
          for (let j = cellHead[yOff + x]; j !== -1; j = cellNext[j]) {
            if (j === i) continue;
            const jb = j * 3;
            const dx = ix - pos[jb];
            const dy = iy - pos[jb + 1];
            const dz = iz - pos[jb + 2];
            const dSq = dx * dx + dy * dy + dz * dz;
            if (dSq >= MAX_LINK_SQ || (j2 !== -1 && (dSq > d2 || (dSq === d2 && j > j2)))) continue;
            if (j0 === -1 || dSq < d0 || (dSq === d0 && j < j0)) {
              j2 = j1;
              d2 = d1;
              j1 = j0;
              d1 = d0;
              j0 = j;
              d0 = dSq;
            } else if (j1 === -1 || dSq < d1 || (dSq === d1 && j < j1)) {
              j2 = j1;
              d2 = d1;
              j1 = j;
              d1 = dSq;
            } else {
              j2 = j;
              d2 = dSq;
            }
          }
        }
      }
    }

    if (j0 !== -1 && !adjacency[i].includes(j0)) {
      adjacency[i].push(j0);
      adjacency[j0].push(i);
      links.push(i, j0);
    }
    if (j1 !== -1 && !adjacency[i].includes(j1)) {
      adjacency[i].push(j1);
      adjacency[j1].push(i);
      links.push(i, j1);
    }
    if (j2 !== -1 && !adjacency[i].includes(j2)) {
      adjacency[i].push(j2);
      adjacency[j2].push(i);
      links.push(i, j2);
    }
  }

  return { count, pos, from, links: Uint16Array.from(links), adjacency, chatOf };
}

function createGlowSprite(color: string, size: number): HTMLCanvasElement {
  const sprite = document.createElement("canvas");
  sprite.width = size;
  sprite.height = size;
  const ctx = sprite.getContext("2d");
  if (ctx) {
    const g = ctx.createRadialGradient(size / 2, size / 2, 0, size / 2, size / 2, size / 2);
    g.addColorStop(0, `${color}cc`);
    g.addColorStop(0.25, `${color}55`);
    g.addColorStop(1, `${color}00`);
    ctx.fillStyle = g;
    ctx.fillRect(0, 0, size, size);
  }
  return sprite;
}

export const BrainField: React.FC<BrainFieldProps> = memo(({
  chats,
  theme,
  isSyncing = false,
  paused = false,
  waiting = false,
  highlight = null,
  onSelectChat,
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const labelRef = useRef<HTMLDivElement | null>(null);
  const yawRef = useRef(-1.05);
  const introDoneRef = useRef(false);
  const introStartRef = useRef<number | null>(null);
  const spriteCacheRef = useRef<Map<string, HTMLCanvasElement>>(new Map());
  const startLoopRef = useRef<(() => void) | null>(null);

  const visible = useMemo(() => chats.slice(0, MAX_CHATS), [chats]);
  const scene = useMemo(() => (waiting ? null : buildScene(visible)), [waiting, visible]);

  // Кадр читает свежие значения из ref, чтобы не пересоздавать цикл отрисовки
  const live = useRef({ isSyncing, paused, highlight, onSelectChat });
  live.current = { isSyncing, paused, highlight, onSelectChat };

  useEffect(() => {
    if (!paused) startLoopRef.current?.();
  }, [paused]);

  useEffect(() => {
    const canvas = canvasRef.current;
    const label = labelRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !label || !ctx || !scene) return;

    const mobile = isMobileViewport();
    const maxDpr = mobile ? 1.5 : 2;
    const spriteSize = mobile ? 32 : 64;
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const isDark = theme === "dark";
    const tones = TONES[theme];
    const toneCount = tones.length;
    const linkColor = isDark ? "176, 178, 182" : "34, 35, 37";
    const { count, pos, from, links, adjacency, chatOf } = scene;

    const spriteFor = (color: string) => {
      const key = `${spriteSize}:${color}`;
      let sprite = spriteCacheRef.current.get(key);
      if (!sprite) {
        sprite = createGlowSprite(color, spriteSize);
        spriteCacheRef.current.set(key, sprite);
      }
      return sprite;
    };
    const toneSprites = tones.map(spriteFor);

    const chatNodes: number[] = [];
    for (let i = 0; i < count; i++) {
      if (chatOf[i] >= 0) chatNodes.push(i);
    }
    const chatCount = chatNodes.length;
    const chatNodeIdx = Int32Array.from(chatNodes);
    const chatToneIdx = new Uint8Array(chatCount);
    const chatBaseRadius = new Float32Array(chatCount);
    const chatRadius = new Float32Array(chatCount);
    const chatGlow = new Float32Array(chatCount);
    const chatAlpha = new Float32Array(chatCount);
    const litMask = new Uint8Array(chatCount);
    for (let ci = 0; ci < chatCount; ci++) {
      const chat = visible[chatOf[chatNodeIdx[ci]]];
      chatToneIdx[ci] = getProviderToneIndex(chat.provider);
      chatBaseRadius[ci] = 1.5 + Math.min(3, Math.sqrt(chat.message_count) * 0.55);
    }

    let width = 0;
    let height = 0;
    let raf = 0;
    let last = performance.now();
    if (introStartRef.current === null) introStartRef.current = last;
    let pitch = 0.16;
    let spin = 0;
    let hovered = -1;
    let pointer: { x: number; y: number } | null = null;
    let drag: { x: number; y: number; moved: boolean } | null = null;
    let scrubbing = false;
    let longPressTimer: number | null = null;
    let pressStart: { x: number; y: number } | null = null;
    let lastHighlight: BrainHighlight | null | undefined = undefined;
    let hasHighlight = false;

    const clearLongPress = () => {
      if (longPressTimer !== null) {
        window.clearTimeout(longPressTimer);
        longPressTimer = null;
      }
      pressStart = null;
    };

    const sx = new Float32Array(count);
    const sy = new Float32Array(count);
    const depth = new Float32Array(count);
    const flare = new Float32Array(count);
    const linkBuckets: number[][] = Array.from({ length: DEPTH_BUCKETS }, () => []);
    const nodeBuckets: number[][] = Array.from({ length: DEPTH_BUCKETS }, () => []);
    const chatGlowBuckets: number[][] = Array.from({ length: toneCount }, () => []);
    const chatDotBuckets: number[][] = Array.from({ length: DEPTH_BUCKETS * toneCount }, () => []);
    const activeChats: number[] = [];
    const pulseToneBuckets: number[][] = [[], [], []];

    const rng = createRng(99);
    const pulses = Array.from({ length: PULSE_COUNT }, (_, i) => {
      const a = Math.floor(rng() * count);
      const toneIdx = i % 3;
      return {
        a,
        b: adjacency[a][0] ?? a,
        t: rng(),
        speed: 0.9 + rng() * 1.5,
        toneIdx,
        color: tones[toneIdx],
      };
    });

    const resize = () => {
      const rect = canvas.getBoundingClientRect();
      const dpr = Math.min(window.devicePixelRatio || 1, maxDpr);
      const nextWidth = rect.width;
      const nextHeight = rect.height;
      const pw = Math.round(nextWidth * dpr);
      const ph = Math.round(nextHeight * dpr);
      if (
        nextWidth === width &&
        nextHeight === height &&
        canvas.width === pw &&
        canvas.height === ph
      ) {
        return;
      }
      width = nextWidth;
      height = nextHeight;
      canvas.width = pw;
      canvas.height = ph;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      if (width > 0 && height > 0) draw(performance.now());
    };

    const project = (now: number) => {
      const scale = Math.min(width * 0.4, height * 0.45);
      const cx = width / 2;
      const cy = height * 0.47;
      const cosY = Math.cos(yawRef.current);
      const sinY = Math.sin(yawRef.current);
      const cosP = Math.cos(pitch);
      const sinP = Math.sin(pitch);
      const introStart = introStartRef.current ?? now;
      const elapsed = reduced || introDoneRef.current ? INTRO_MS * 2 : now - introStart;
      if (elapsed >= INTRO_MS * 1.5) introDoneRef.current = true;
      const done = introDoneRef.current || reduced;
      const introT = elapsed / INTRO_MS;

      for (let i = 0; i < count; i++) {
        const base = i * 3;
        let x = pos[base];
        let y = pos[base + 1];
        let z = pos[base + 2];
        let k = 1;
        if (!done) {
          const delay = (i % 97) / 97;
          const raw = Math.min(1, Math.max(0, (introT - delay * 0.45) / 0.85));
          const inv = 1 - raw;
          const inv2 = inv * inv;
          k = 1 - inv2 * inv2;
          x = from[base] + (x - from[base]) * k;
          y = from[base + 1] + (y - from[base + 1]) * k;
          z = from[base + 2] + (z - from[base + 2]) * k;
        }
        const rx = x * cosY + z * sinY;
        const rz = z * cosY - x * sinY;
        const ry = y * cosP - rz * sinP;
        const rd = rz * cosP + y * sinP;
        const persp = 3.4 / (3.4 - rd);
        sx[i] = cx + rx * scale * persp;
        sy[i] = cy - ry * scale * persp;
        depth[i] = Math.min(1, Math.max(0, (rd + 1.1) / 2.2)) * k;
      }
    };

    const syncHighlight = () => {
      const h = live.current.highlight;
      if (h === lastHighlight) return;
      lastHighlight = h;
      hasHighlight = h !== null;
      if (!h) {
        litMask.fill(0);
        return;
      }
      for (let ci = 0; ci < chatCount; ci++) {
        const chat = visible[chatOf[chatNodeIdx[ci]]];
        litMask[ci] = (h.chatId ? chat.chat_id === h.chatId : Boolean(h.tag && chat.tags.includes(h.tag))) ? 1 : 0;
      }
    };

    const updateHover = () => {
      if (!pointer && hovered === -1) return;
      let best = -1;
      const radius = scrubbing ? HIT_RADIUS * 1.45 : HIT_RADIUS;
      if (pointer && (scrubbing || !drag?.moved)) {
        let bestScore = radius;
        for (let ci = 0; ci < chatCount; ci++) {
          const i = chatNodeIdx[ci];
          const dx = sx[i] - pointer.x;
          const dy = sy[i] - pointer.y;
          if (Math.abs(dx) > radius || Math.abs(dy) > radius) continue;
          const score = Math.sqrt(dx * dx + dy * dy) + (1 - depth[i]) * 6;
          if (score < bestScore) {
            bestScore = score;
            best = i;
          }
        }
      }
      if (best !== hovered) {
        hovered = best;
        canvas.style.cursor = best >= 0 ? "pointer" : "grab";
        if (best >= 0) {
          const chat = visible[chatOf[best]];
          label.replaceChildren();
          const title = document.createElement("strong");
          title.textContent = chat.custom_title ?? chat.title;
          const meta = document.createElement("span");
          meta.textContent = `${getProviderLabel(chat.provider)} · ${chat.message_count} сообщ.`;
          label.append(title, meta);
        }
        label.dataset.visible = String(best >= 0);
      }
      if (hovered >= 0) {
        const x = Math.min(Math.max(sx[hovered], 140), Math.max(140, width - 140));
        const lift = scrubbing ? 42 : 18;
        label.style.transform = `translate3d(${x}px, ${Math.max(44, sy[hovered] - lift)}px, 0) translate(-50%, -100%)`;
      }
    };

    const draw = (now: number) => {
      if (width <= 0 || height <= 0) return;
      project(now);
      syncHighlight();
      updateHover();
      ctx.clearRect(0, 0, width, height);
      ctx.globalCompositeOperation = isDark ? "lighter" : "source-over";
      const dimmed = hasHighlight || hovered >= 0;

      // Один проход раскладывает связи и точки ткани по корзинам глубины
      for (let b = 0; b < DEPTH_BUCKETS; b++) {
        linkBuckets[b].length = 0;
        nodeBuckets[b].length = 0;
      }
      for (let l = 0; l < links.length; l += 2) {
        const a = links[l];
        const bIdx = links[l + 1];
        const x1 = sx[a];
        const y1 = sy[a];
        const x2 = sx[bIdx];
        const y2 = sy[bIdx];
        if ((x1 < 0 && x2 < 0) || (x1 > width && x2 > width) || (y1 < 0 && y2 < 0) || (y1 > height && y2 > height)) {
          continue;
        }
        const d = (depth[a] + depth[bIdx]) * 0.5;
        const b = Math.min(DEPTH_BUCKETS - 1, Math.floor(d * DEPTH_BUCKETS));
        linkBuckets[b].push(l);
      }
      for (let i = 0; i < count; i++) {
        if (chatOf[i] >= 0) continue;
        const x = sx[i];
        const y = sy[i];
        if (x < -2 || x > width + 2 || y < -2 || y > height + 2) continue;
        const b = Math.min(DEPTH_BUCKETS - 1, Math.floor(depth[i] * DEPTH_BUCKETS));
        nodeBuckets[b].push(i);
      }

      // Связи рисуются пачками по глубине: один stroke на группу
      ctx.lineWidth = isDark ? 0.8 : 0.9;
      for (let bucket = 0; bucket < DEPTH_BUCKETS; bucket++) {
        const list = linkBuckets[bucket];
        if (list.length === 0) continue;
        ctx.beginPath();
        for (let k = 0; k < list.length; k++) {
          const l = list[k];
          const a = links[l];
          const b = links[l + 1];
          ctx.moveTo(sx[a], sy[a]);
          ctx.lineTo(sx[b], sy[b]);
        }
        const alpha = 0.05 + (bucket / (DEPTH_BUCKETS - 1)) * (isDark ? 0.27 : 0.34);
        ctx.strokeStyle = `rgba(${linkColor}, ${(dimmed ? alpha * 0.6 : alpha).toFixed(3)})`;
        ctx.stroke();
      }

      for (let bucket = 0; bucket < DEPTH_BUCKETS; bucket++) {
        const list = nodeBuckets[bucket];
        if (list.length === 0) continue;
        ctx.beginPath();
        for (let k = 0; k < list.length; k++) {
          const i = list[k];
          const r = 0.6 + depth[i] * 0.9;
          ctx.moveTo(sx[i] + r, sy[i]);
          ctx.arc(sx[i], sy[i], r, 0, Math.PI * 2);
        }
        ctx.fillStyle = `rgba(${linkColor}, ${(0.12 + bucket * 0.12).toFixed(2)})`;
        ctx.fill();
      }

      // Разносим хвосты (векторы) и головы (спрайты) импульсов в разные проходы,
      // чтобы Skia/WebView не сбрасывал пакет отрисовки на каждом импульсе
      if (!reduced) {
        pulseToneBuckets[0].length = 0;
        pulseToneBuckets[1].length = 0;
        pulseToneBuckets[2].length = 0;
        ctx.lineWidth = 1.4;
        for (let pi = 0; pi < pulses.length; pi++) {
          const p = pulses[pi];
          const ax = sx[p.a];
          const ay = sy[p.a];
          const bx = sx[p.b];
          const by = sy[p.b];
          const dx = bx - ax;
          const dy = by - ay;
          const x = ax + dx * p.t;
          const y = ay + dy * p.t;
          if (x < -12 || x > width + 12 || y < -12 || y > height + 12) continue;
          const tail = Math.max(0, p.t - 0.55);
          const d = (depth[p.a] + depth[p.b]) * 0.5;
          ctx.globalAlpha = 0.25 + d * 0.75;
          ctx.strokeStyle = p.color;
          ctx.beginPath();
          ctx.moveTo(ax + dx * tail, ay + dy * tail);
          ctx.lineTo(x, y);
          ctx.stroke();
          pulseToneBuckets[p.toneIdx].push(pi);
        }
        for (let t = 0; t < 3; t++) {
          const list = pulseToneBuckets[t];
          if (list.length === 0) continue;
          const sprite = toneSprites[t];
          for (let k = 0; k < list.length; k++) {
            const p = pulses[list[k]];
            const x = sx[p.a] + (sx[p.b] - sx[p.a]) * p.t;
            const y = sy[p.a] + (sy[p.b] - sy[p.a]) * p.t;
            const d = (depth[p.a] + depth[p.b]) * 0.5;
            ctx.globalAlpha = 0.25 + d * 0.75;
            ctx.drawImage(sprite, x - 6, y - 6, 12, 12);
          }
        }
      }

      // Раскладываем чаты по корзинам: сначала все спрайты свечения (по тонам),
      // затем все ядра точек пачками по (глубина, тон), и поверх — активные
      for (let t = 0; t < toneCount; t++) chatGlowBuckets[t].length = 0;
      for (let b = 0; b < chatDotBuckets.length; b++) chatDotBuckets[b].length = 0;
      activeChats.length = 0;

      const glowScale = isDark ? 1 : 0.7;
      const glowDim = dimmed ? 0.3 : 1;
      const dotDim = dimmed ? 0.35 : 1;

      for (let ci = 0; ci < chatCount; ci++) {
        const i = chatNodeIdx[ci];
        const near = depth[i];
        const active = i === hovered || (hasHighlight && litMask[ci] === 1);
        const boost = active ? 1 : flare[i];
        const r = chatBaseRadius[ci] * (0.55 + near * 0.75) * (1 + boost * 0.55);
        const glow = r * (active ? 9 : 5 + boost * 3);
        const halfGlow = glow * 0.5;
        const x = sx[i];
        const y = sy[i];
        if (x + halfGlow < 0 || x - halfGlow > width || y + halfGlow < 0 || y - halfGlow > height) {
          continue;
        }
        chatRadius[ci] = r;
        chatGlow[ci] = glow;
        if (active) {
          activeChats.push(ci);
          continue;
        }
        const t = chatToneIdx[ci];
        chatAlpha[ci] = (0.2 + near * 0.8) * glowDim * glowScale;
        chatGlowBuckets[t].push(ci);
        if (x + r >= 0 && x - r <= width && y + r >= 0 && y - r <= height) {
          const b = Math.min(DEPTH_BUCKETS - 1, Math.floor(near * DEPTH_BUCKETS));
          chatDotBuckets[b * toneCount + t].push(ci);
        }
      }

      for (let t = 0; t < toneCount; t++) {
        const list = chatGlowBuckets[t];
        if (list.length === 0) continue;
        const sprite = toneSprites[t];
        for (let k = 0; k < list.length; k++) {
          const ci = list[k];
          const i = chatNodeIdx[ci];
          const glow = chatGlow[ci];
          const half = glow * 0.5;
          ctx.globalAlpha = chatAlpha[ci];
          ctx.drawImage(sprite, sx[i] - half, sy[i] - half, glow, glow);
        }
      }

      if (activeChats.length > 0) {
        const activeSprite = toneSprites[0];
        ctx.globalAlpha = glowScale;
        for (let k = 0; k < activeChats.length; k++) {
          const ci = activeChats[k];
          const i = chatNodeIdx[ci];
          const glow = chatGlow[ci];
          const half = glow * 0.5;
          ctx.drawImage(activeSprite, sx[i] - half, sy[i] - half, glow, glow);
        }
      }

      for (let b = 0; b < DEPTH_BUCKETS; b++) {
        const nearMid = (b + 0.5) / DEPTH_BUCKETS;
        ctx.globalAlpha = (0.3 + nearMid * 0.7) * dotDim;
        for (let t = 0; t < toneCount; t++) {
          const list = chatDotBuckets[b * toneCount + t];
          if (list.length === 0) continue;
          ctx.fillStyle = tones[t];
          ctx.beginPath();
          for (let k = 0; k < list.length; k++) {
            const ci = list[k];
            const i = chatNodeIdx[ci];
            const r = chatRadius[ci];
            ctx.moveTo(sx[i] + r, sy[i]);
            ctx.arc(sx[i], sy[i], r, 0, Math.PI * 2);
          }
          ctx.fill();
        }
      }

      if (activeChats.length > 0) {
        ctx.globalAlpha = 1;
        ctx.fillStyle = tones[0];
        ctx.beginPath();
        for (let k = 0; k < activeChats.length; k++) {
          const ci = activeChats[k];
          const i = chatNodeIdx[ci];
          const r = chatRadius[ci];
          ctx.moveTo(sx[i] + r, sy[i]);
          ctx.arc(sx[i], sy[i], r, 0, Math.PI * 2);
        }
        ctx.fill();
      }

      ctx.globalAlpha = 1;
    };

    const step = (dt: number) => {
      if (!drag && !scrubbing) {
        const cruise = pointer && hovered >= 0 ? 0 : 0.09;
        yawRef.current += (cruise + spin) * dt;
        spin *= Math.exp(-dt * 2.4);
        pitch += (0.16 - pitch) * Math.min(1, dt * 0.8);
      }
      const rate = live.current.isSyncing ? 4 : 1;
      for (let pi = 0; pi < pulses.length; pi++) {
        const p = pulses[pi];
        p.t += p.speed * rate * dt;
        if (p.t < 1) continue;
        const adj = adjacency[p.b];
        const prev = p.a;
        flare[p.b] = 1;
        p.a = p.b;
        const len = adj.length;
        if (len === 0) {
          p.b = prev;
        } else if (len === 1) {
          p.b = adj[0];
        } else {
          let next = adj[Math.floor(rng() * len)];
          if (next === prev) {
            next = adj[(Math.floor(rng() * (len - 1)) + adj.indexOf(prev) + 1) % len];
          }
          p.b = next;
        }
        p.t = 0;
      }
      const fade = Math.exp(-dt * 2.2);
      for (let i = 0; i < count; i++) flare[i] *= fade;
    };

    const loop = (now: number) => {
      raf = 0;
      if (document.hidden || live.current.paused) return;
      const dt = Math.min(0.05, (now - last) / 1000);
      last = now;
      step(dt);
      draw(now);
      raf = requestAnimationFrame(loop);
    };

    const startLoop = () => {
      if (reduced || raf || document.hidden || live.current.paused) return;
      last = performance.now();
      raf = requestAnimationFrame(loop);
    };
    startLoopRef.current = startLoop;

    const onVisibility = () => {
      if (document.hidden) {
        if (raf) {
          cancelAnimationFrame(raf);
          raf = 0;
        }
      } else {
        startLoop();
      }
    };

    const toLocal = (e: PointerEvent) => {
      const rect = canvas.getBoundingClientRect();
      return { x: e.clientX - rect.left, y: e.clientY - rect.top };
    };
    const redrawIfStill = () => {
      if (reduced) draw(performance.now());
    };
    const onContextMenu = (e: MouseEvent) => e.preventDefault();
    const onDown = (e: PointerEvent) => {
      const p = toLocal(e);
      pointer = p;
      scrubbing = false;
      clearLongPress();
      updateHover();
      drag = { ...p, moved: false };
      canvas.setPointerCapture(e.pointerId);
      if (e.pointerType === "touch" || e.pointerType === "pen") {
        pressStart = p;
        longPressTimer = window.setTimeout(() => {
          longPressTimer = null;
          if (!drag || drag.moved) return;
          scrubbing = true;
          drag = null;
          spin = 0;
          try {
            navigator.vibrate?.(12);
          } catch {
            // ignore unsupported vibration
          }
          updateHover();
          redrawIfStill();
        }, 280);
      }
    };
    const onMove = (e: PointerEvent) => {
      const p = toLocal(e);
      if (scrubbing) {
        pointer = p;
        updateHover();
        redrawIfStill();
        return;
      }
      if (pressStart && Math.hypot(p.x - pressStart.x, p.y - pressStart.y) > 8) {
        clearLongPress();
      }
      if (drag) {
        const dx = p.x - drag.x;
        const dy = p.y - drag.y;
        if (drag.moved || Math.hypot(dx, dy) > 4) {
          clearLongPress();
          yawRef.current += dx * 0.006;
          pitch = Math.max(-0.7, Math.min(0.9, pitch + dy * 0.005));
          spin = dx * 0.12;
          drag = { ...p, moved: true };
          canvas.style.cursor = "grabbing";
        }
      }
      pointer = p;
      redrawIfStill();
    };
    const onUp = () => {
      clearLongPress();
      if (scrubbing) {
        const picked = hovered;
        scrubbing = false;
        pointer = null;
        if (picked >= 0) {
          live.current.onSelectChat?.(visible[chatOf[picked]].chat_id);
        } else {
          hovered = -1;
          label.dataset.visible = "false";
        }
        redrawIfStill();
        return;
      }
      const wasClick = drag !== null && !drag.moved;
      drag = null;
      canvas.style.cursor = hovered >= 0 ? "pointer" : "grab";
      if (wasClick && hovered >= 0) {
        live.current.onSelectChat?.(visible[chatOf[hovered]].chat_id);
      }
    };
    const onLeave = () => {
      clearLongPress();
      scrubbing = false;
      pointer = null;
      drag = null;
      redrawIfStill();
    };

    const observer = new ResizeObserver(resize);
    observer.observe(canvas);
    resize();
    document.addEventListener("visibilitychange", onVisibility);
    canvas.addEventListener("contextmenu", onContextMenu);
    canvas.addEventListener("pointerdown", onDown);
    canvas.addEventListener("pointermove", onMove);
    canvas.addEventListener("pointerup", onUp);
    canvas.addEventListener("pointercancel", onLeave);
    canvas.addEventListener("pointerleave", onLeave);
    startLoop();

    return () => {
      startLoopRef.current = null;
      clearLongPress();
      if (raf) cancelAnimationFrame(raf);
      observer.disconnect();
      document.removeEventListener("visibilitychange", onVisibility);
      canvas.removeEventListener("contextmenu", onContextMenu);
      canvas.removeEventListener("pointerdown", onDown);
      canvas.removeEventListener("pointermove", onMove);
      canvas.removeEventListener("pointerup", onUp);
      canvas.removeEventListener("pointercancel", onLeave);
      canvas.removeEventListener("pointerleave", onLeave);
      label.dataset.visible = "false";
    };
  }, [scene, theme, visible]);

  return (
    <div className="ct-brain">
      <canvas
        ref={canvasRef}
        className="ct-brain-canvas"
        role="img"
        aria-label="Трёхмерная карта чатов: каждая крупная точка — один разговор"
      />
      <div ref={labelRef} className="ct-brain-label" data-visible="false" aria-hidden="true" />
    </div>
  );
});
