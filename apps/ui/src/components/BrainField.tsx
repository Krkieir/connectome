import React, { memo, useEffect, useMemo, useRef } from "react";
import type { ApiClient } from "../api/client";
import type { AudioPulseFrame } from "../api/types";
import { createTranslator, useTranslator } from "../i18n";
import { coreDict } from "../i18n/locales/core";
import { createBrainWebGLRenderer, hexToRgb01 } from "./brainWebgl";

const tCore = createTranslator(coreDict);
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
  /** Клиент API для подписки на пульсацию звука */
  client?: ApiClient;
  /** Включает пульсацию мозга в такт системному аудио / медиа */
  musicPulse?: boolean;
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
  client,
  musicPulse = true,
  onSelectChat,
}) => {
  const t = useTranslator(coreDict);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const labelRef = useRef<HTMLDivElement | null>(null);
  const yawRef = useRef(-1.05);
  const pitchRef = useRef(0.16);
  const introDoneRef = useRef(false);
  const introStartRef = useRef<number | null>(null);
  const spriteCacheRef = useRef<Map<string, HTMLCanvasElement>>(new Map());
  const startLoopRef = useRef<(() => void) | null>(null);
  const themeRef = useRef<ThemeMode>(theme);
  themeRef.current = theme;

  const visible = useMemo(() => chats.slice(0, MAX_CHATS), [chats]);
  const scene = useMemo(() => (waiting ? null : buildScene(visible)), [waiting, visible]);

  // Кадр читает свежие значения из ref, чтобы не пересоздавать цикл отрисовки
  const live = useRef({ isSyncing, paused, highlight, musicPulse, onSelectChat });
  live.current = { isSyncing, paused, highlight, musicPulse, onSelectChat };

  const audioTargetRef = useRef<AudioPulseFrame>({
    bass: 0,
    mid: 0,
    high: 0,
    level: 0,
    beat: 0,
    active: false,
  });
  const audioStateRef = useRef({
    bass: 0,
    mid: 0,
    high: 0,
    prevHigh: 0,
    level: 0,
    beat: 0,
    midPhase: 0,
    wave1Pos: 0,
    wave1Amp: 0,
    wave2Pos: 0,
    wave2Amp: 0,
    nextWaveSlot: 0,
    lastFrameAt: 0,
    lastBurstAt: 0,
    lastSparkAt: 0,
    pendingBurst: 0,
  });

  useEffect(() => {
    const zero: AudioPulseFrame = { bass: 0, mid: 0, high: 0, level: 0, beat: 0, active: false };
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (!client || !musicPulse || paused || reduced) {
      audioTargetRef.current = zero;
      if (client) void client.setAudioPulseEnabled(false);
      return;
    }

    let disposed = false;
    let unlisten: (() => void) | null = null;
    let activeCapture = false;

    const syncCapture = () => {
      const want = !disposed && !document.hidden;
      if (want === activeCapture) return;
      activeCapture = want;
      if (!want) {
        audioTargetRef.current = zero;
      }
      void client.setAudioPulseEnabled(want);
    };

    void client
      .onAudioPulse((frame) => {
        if (disposed || !live.current.musicPulse || live.current.paused || document.hidden) return;
        const now = performance.now();
        audioTargetRef.current = frame;
        audioStateRef.current.lastFrameAt = now;
        if (frame.beat > 0.35 && now - audioStateRef.current.lastBurstAt > 110) {
          audioStateRef.current.lastBurstAt = now;
          audioStateRef.current.pendingBurst = Math.max(
            audioStateRef.current.pendingBurst,
            frame.beat,
          );
        }
      })
      .then((fn) => {
        if (disposed) fn();
        else unlisten = fn;
      });

    syncCapture();
    document.addEventListener("visibilitychange", syncCapture);

    return () => {
      disposed = true;
      document.removeEventListener("visibilitychange", syncCapture);
      unlisten?.();
      audioTargetRef.current = zero;
      if (activeCapture) {
        activeCapture = false;
        void client.setAudioPulseEnabled(false);
      }
    };
  }, [client, musicPulse, paused]);

  const applyThemeRef = useRef<((mode: ThemeMode) => void) | null>(null);

  useEffect(() => {
    applyThemeRef.current?.(theme);
  }, [theme]);

  useEffect(() => {
    if (!paused) startLoopRef.current?.();
  }, [paused]);

  useEffect(() => {
    const canvas = canvasRef.current;
    const label = labelRef.current;
    if (!canvas || !label || !scene) return;

    const mobile = isMobileViewport();
    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const { count, pos, from, links, adjacency, chatOf } = scene;

    const chatNodes: number[] = [];
    for (let i = 0; i < count; i++) {
      if (chatOf[i] >= 0) chatNodes.push(i);
    }
    const chatCount = chatNodes.length;
    const chatNodeIdx = Int32Array.from(chatNodes);
    const chatToneIdx = new Uint8Array(chatCount);
    const chatBaseRadius = new Float32Array(chatCount);
    const chatColorsRgb = new Float32Array(chatCount * 3);
    const nodeToChatSlot = new Int16Array(count).fill(-1);
    for (let ci = 0; ci < chatCount; ci++) {
      const ni = chatNodeIdx[ci];
      nodeToChatSlot[ni] = ci;
      const chat = visible[chatOf[ni]];
      chatToneIdx[ci] = getProviderToneIndex(chat.provider);
      chatBaseRadius[ci] = 1.5 + Math.min(3, Math.sqrt(chat.message_count) * 0.55);
    }

    const computePalette = (mode: ThemeMode) => {
      const tones = TONES[mode];
      const tonesRgb = tones.map(hexToRgb01);
      for (let ci = 0; ci < chatCount; ci++) {
        const rgb = tonesRgb[chatToneIdx[ci]];
        const b = ci * 3;
        chatColorsRgb[b] = rgb[0];
        chatColorsRgb[b + 1] = rgb[1];
        chatColorsRgb[b + 2] = rgb[2];
      }
      const linkRgb: [number, number, number] =
        mode === "dark" ? [176 / 255, 178 / 255, 182 / 255] : [34 / 255, 35 / 255, 37 / 255];
      return { tones, tonesRgb, linkRgb };
    };

    let currentMode: ThemeMode = themeRef.current;
    let isDark = currentMode === "dark";
    let { tones, tonesRgb, linkRgb } = computePalette(currentMode);

    // Primary path: hardware-accelerated WebGL (5 draw calls/frame -> locked 120fps on mobile GPUs).
    const webgl = createBrainWebGLRenderer(
      canvas,
      scene,
      chatNodeIdx,
      chatBaseRadius,
      chatColorsRgb,
      linkRgb,
      isDark ? [1, 1, 1] : [15 / 255, 16 / 255, 17 / 255],
      PULSE_COUNT,
    );
    const ctx = webgl ? null : canvas.getContext("2d");
    if (!webgl && !ctx) return;

    const maxDpr = webgl ? 2 : mobile ? 1.5 : 2;
    const spriteSize = mobile ? 32 : 64;
    const spriteFor = (color: string) => {
      const key = `${spriteSize}:${color}`;
      let sprite = spriteCacheRef.current.get(key);
      if (!sprite) {
        sprite = createGlowSprite(color, spriteSize);
        spriteCacheRef.current.set(key, sprite);
      }
      return sprite;
    };
    let toneSprites = webgl ? [] : tones.map(spriteFor);

    const activeMask = new Float32Array(chatCount);
    const flare = new Float32Array(count);
    const chatFlare = new Float32Array(chatCount);
    const pulseLineVerts = new Float32Array(PULSE_COUNT * 2 * 6);
    const pulseHeadVerts = new Float32Array(PULSE_COUNT * 6);

    // Canvas 2D fallback buffers (only allocated when WebGL is unavailable).
    const sx = new Float32Array(count);
    const sy = new Float32Array(count);
    const depth = new Float32Array(count);
    const chatRadius = new Float32Array(webgl ? 0 : chatCount);
    const chatGlow = new Float32Array(webgl ? 0 : chatCount);
    const chatAlpha = new Float32Array(webgl ? 0 : chatCount);
    const linkBuckets: number[][] = webgl ? [] : Array.from({ length: DEPTH_BUCKETS }, () => []);
    const nodeBuckets: number[][] = webgl ? [] : Array.from({ length: DEPTH_BUCKETS }, () => []);
    const chatGlowBuckets: number[][] = webgl ? [] : Array.from({ length: tones.length }, () => []);
    const chatDotBuckets: number[][] = webgl
      ? []
      : Array.from({ length: DEPTH_BUCKETS * tones.length }, () => []);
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

    let width = 0;
    let height = 0;
    let dpr = 1;
    let raf = 0;
    let last = performance.now();
    if (introStartRef.current === null) introStartRef.current = last;
    let spin = 0;
    let hovered = -1;
    let lastHovered = -1;
    let pointer: { x: number; y: number } | null = null;
    let drag: { x: number; y: number; t: number; moved: boolean } | null = null;
    let scrubbing = false;
    let longPressTimer: number | null = null;
    let pressStart: { x: number; y: number } | null = null;
    let lastHighlight: BrainHighlight | null | undefined = undefined;
    let hasHighlight = false;
    let activeDirty = true;
    let flareWasActive = false;

    const litMask = new Uint8Array(chatCount);

    const clearLongPress = () => {
      if (longPressTimer !== null) {
        window.clearTimeout(longPressTimer);
        longPressTimer = null;
      }
      pressStart = null;
    };

    const projectSingle = (
      i: number,
      scale: number,
      cx: number,
      cy: number,
      cosY: number,
      sinY: number,
      cosP: number,
      sinP: number,
      introT: number,
      introDone: boolean,
    ): [number, number, number] => {
      const base = i * 3;
      let x = pos[base];
      let y = pos[base + 1];
      let z = pos[base + 2];
      let k = 1;
      if (!introDone) {
        const delay = (i % 97) / 97;
        const raw = Math.min(1, Math.max(0, (introT - delay * 0.45) / 0.85));
        const inv = 1 - raw;
        const inv2 = inv * inv;
        k = 1 - inv2 * inv2;
        x = from[base] + (x - from[base]) * k;
        y = from[base + 1] + (y - from[base + 1]) * k;
        z = from[base + 2] + (z - from[base + 2]) * k;
      }
      const audio = audioStateRef.current;
      if (!reduced && (audio.wave1Amp > 0.001 || audio.wave2Amp > 0.001 || audio.bass > 0.005 || audio.mid > 0.005)) {
        const dist = Math.hypot(x, y, z);
        let waveHit = 0;
        if (audio.wave1Amp > 0.001) {
          const d1 = dist - audio.wave1Pos;
          waveHit += audio.wave1Amp * Math.exp(-d1 * d1 * 28);
        }
        if (audio.wave2Amp > 0.001) {
          const d2 = dist - audio.wave2Pos;
          waveHit += audio.wave2Amp * Math.exp(-d2 * d2 * 28);
        }
        waveHit = Math.min(1.2, waveHit);
        const zWave = Math.sin(z * 3.8 - audio.midPhase);
        const push = 1 + waveHit * 0.16;
        x = x * (1 + audio.bass * 0.065) * push;
        y = y * (1 + audio.bass * 0.045) * push + zWave * audio.mid * 0.055;
        z = z * (1 + audio.bass * 0.03) * push;
      }
      const rx = x * cosY + z * sinY;
      const rz = z * cosY - x * sinY;
      const ry = y * cosP - rz * sinP;
      const rd = rz * cosP + y * sinP;
      const persp = 3.4 / (3.4 - rd);
      return [
        cx + rx * scale * persp,
        cy - ry * scale * persp,
        Math.min(1, Math.max(0, (rd + 1.1) / 2.2)) * k,
      ];
    };

    const syncHighlight = () => {
      const h = live.current.highlight;
      if (h !== lastHighlight) {
        lastHighlight = h;
        hasHighlight = h !== null;
        if (!h) {
          litMask.fill(0);
        } else {
          for (let ci = 0; ci < chatCount; ci++) {
            const chat = visible[chatOf[chatNodeIdx[ci]]];
            litMask[ci] = (
              h.chatId ? chat.chat_id === h.chatId : Boolean(h.tag && chat.tags.includes(h.tag))
            )
              ? 1
              : 0;
          }
        }
        activeDirty = true;
      }
    };

    const syncActiveMask = () => {
      if (!activeDirty && hovered === lastHovered) return;
      activeDirty = false;
      lastHovered = hovered;
      for (let ci = 0; ci < chatCount; ci++) {
        const i = chatNodeIdx[ci];
        activeMask[ci] = i === hovered || (hasHighlight && litMask[ci] === 1) ? 1 : 0;
      }
      webgl?.setActive(activeMask);
    };

    const updateHover = (
      scale: number,
      cx: number,
      cy: number,
      cosY: number,
      sinY: number,
      cosP: number,
      sinP: number,
      introT: number,
      introDone: boolean,
    ) => {
      if (!pointer && hovered === -1) return;
      let best = -1;
      const radius = scrubbing ? HIT_RADIUS * 1.45 : HIT_RADIUS;
      if (pointer && (scrubbing || !drag?.moved)) {
        let bestScore = radius;
        for (let ci = 0; ci < chatCount; ci++) {
          const i = chatNodeIdx[ci];
          let x: number;
          let y: number;
          let d: number;
          if (webgl) {
            [x, y, d] = projectSingle(i, scale, cx, cy, cosY, sinY, cosP, sinP, introT, introDone);
          } else {
            x = sx[i];
            y = sy[i];
            d = depth[i];
          }
          const dx = x - pointer.x;
          const dy = y - pointer.y;
          if (Math.abs(dx) > radius || Math.abs(dy) > radius) continue;
          const score = Math.sqrt(dx * dx + dy * dy) + (1 - d) * 6;
          if (score < bestScore) {
            bestScore = score;
            best = i;
          }
        }
      }
      if (best !== hovered) {
        hovered = best;
        activeDirty = true;
        canvas.style.cursor = best >= 0 ? "pointer" : "grab";
        if (best >= 0) {
          const chat = visible[chatOf[best]];
          label.replaceChildren();
          const title = document.createElement("strong");
          title.textContent = chat.custom_title ?? chat.title;
          const meta = document.createElement("span");
          meta.textContent = `${getProviderLabel(chat.provider)} · ${tCore("messagesShort", { count: chat.message_count })}`;
          label.append(title, meta);
        }
        label.dataset.visible = String(best >= 0);
      }
      if (hovered >= 0) {
        const [hx, hy] = webgl
          ? projectSingle(hovered, scale, cx, cy, cosY, sinY, cosP, sinP, introT, introDone)
          : [sx[hovered], sy[hovered]];
        const x = Math.min(Math.max(hx, 140), Math.max(140, width - 140));
        const lift = scrubbing ? 42 : 18;
        label.style.transform = `translate3d(${x}px, ${Math.max(44, hy - lift)}px, 0) translate(-50%, -100%)`;
      }
    };

    const drawWebGL = (now: number) => {
      if (!webgl || width <= 0 || height <= 0) return;
      const audio = audioStateRef.current;
      // Gentle, weighty thump on beats; bass breathing and mid tide happen inside the 3D shader.
      const pulseScale = reduced
        ? 1
        : Math.min(1.12, 1 + audio.beat * 0.075 + audio.bass * 0.045);
      const pulseBoost = reduced
        ? 0
        : Math.min(1, audio.beat * 0.7 + audio.mid * 0.45 + audio.high * 0.25);
      const scale = Math.min(width * 0.4, height * 0.45) * pulseScale;
      const cx = width / 2;
      const cy = height * 0.47;
      const cosY = Math.cos(yawRef.current);
      const sinY = Math.sin(yawRef.current);
      const cosP = Math.cos(pitchRef.current);
      const sinP = Math.sin(pitchRef.current);
      const introStart = introStartRef.current ?? now;
      const elapsed = reduced || introDoneRef.current ? INTRO_MS * 2 : now - introStart;
      if (elapsed >= INTRO_MS * 1.5) introDoneRef.current = true;
      const introDone = introDoneRef.current || reduced;
      const introT = elapsed / INTRO_MS;

      syncHighlight();
      updateHover(scale, cx, cy, cosY, sinY, cosP, sinP, introT, introDone);
      syncActiveMask();

      let anyFlare = false;
      for (let ci = 0; ci < chatCount; ci++) {
        const fv = flare[chatNodeIdx[ci]];
        chatFlare[ci] = fv;
        if (fv > 0.004) anyFlare = true;
      }
      if (anyFlare || flareWasActive) {
        flareWasActive = anyFlare;
        webgl.setFlare(chatFlare);
      }

      let lineVerts = 0;
      let headVerts = 0;
      if (!reduced) {
        for (let pi = 0; pi < pulses.length; pi++) {
          const p = pulses[pi];
          const [ax, ay, ad] = projectSingle(p.a, scale, cx, cy, cosY, sinY, cosP, sinP, introT, introDone);
          const [bx, by, bd] = projectSingle(p.b, scale, cx, cy, cosY, sinY, cosP, sinP, introT, introDone);
          const dx = bx - ax;
          const dy = by - ay;
          const hx = ax + dx * p.t;
          const hy = ay + dy * p.t;
          const tail = Math.max(0, p.t - 0.55);
          const tx = ax + dx * tail;
          const ty = ay + dy * tail;
          const d = (ad + bd) * 0.5;
          const alpha = 0.25 + d * 0.75;
          const rgb = tonesRgb[p.toneIdx];

          let o = lineVerts * 6;
          pulseLineVerts[o] = tx;
          pulseLineVerts[o + 1] = ty;
          pulseLineVerts[o + 2] = rgb[0];
          pulseLineVerts[o + 3] = rgb[1];
          pulseLineVerts[o + 4] = rgb[2];
          pulseLineVerts[o + 5] = alpha * 0.55;
          lineVerts++;

          o = lineVerts * 6;
          pulseLineVerts[o] = hx;
          pulseLineVerts[o + 1] = hy;
          pulseLineVerts[o + 2] = rgb[0];
          pulseLineVerts[o + 3] = rgb[1];
          pulseLineVerts[o + 4] = rgb[2];
          pulseLineVerts[o + 5] = alpha;
          lineVerts++;

          const ho = headVerts * 6;
          pulseHeadVerts[ho] = hx;
          pulseHeadVerts[ho + 1] = hy;
          pulseHeadVerts[ho + 2] = rgb[0];
          pulseHeadVerts[ho + 3] = rgb[1];
          pulseHeadVerts[ho + 4] = rgb[2];
          pulseHeadVerts[ho + 5] = alpha;
          headVerts++;
        }
      }

      webgl.render({
        width,
        height,
        dpr,
        scale,
        cx,
        cy,
        cosY,
        sinY,
        cosP,
        sinP,
        introT,
        introDone,
        dimmed: hasHighlight || hovered >= 0,
        isDark,
        showPulses: !reduced,
        pulseBoost,
        bass: reduced ? 0 : audio.bass,
        mid: reduced ? 0 : audio.mid,
        high: reduced ? 0 : audio.high,
        midPhase: reduced ? 0 : audio.midPhase,
        wave1Pos: reduced ? 0 : audio.wave1Pos,
        wave1Amp: reduced ? 0 : audio.wave1Amp,
        wave2Pos: reduced ? 0 : audio.wave2Pos,
        wave2Amp: reduced ? 0 : audio.wave2Amp,
        pulseLineVerts,
        pulseLineCount: lineVerts,
        pulseHeadVerts,
        pulseHeadCount: headVerts,
      });
    };

    const draw2D = (now: number) => {
      if (!ctx || width <= 0 || height <= 0) return;
      const audio = audioStateRef.current;
      const pulseScale = reduced
        ? 1
        : Math.min(1.12, 1 + audio.beat * 0.075 + audio.bass * 0.045);
      const pulseBoost = reduced
        ? 0
        : Math.min(1, audio.beat * 0.7 + audio.mid * 0.45 + audio.high * 0.25);
      const scale = Math.min(width * 0.4, height * 0.45) * pulseScale;
      const cx = width / 2;
      const cy = height * 0.47;
      const cosY = Math.cos(yawRef.current);
      const sinY = Math.sin(yawRef.current);
      const cosP = Math.cos(pitchRef.current);
      const sinP = Math.sin(pitchRef.current);
      const introStart = introStartRef.current ?? now;
      const elapsed = reduced || introDoneRef.current ? INTRO_MS * 2 : now - introStart;
      if (elapsed >= INTRO_MS * 1.5) introDoneRef.current = true;
      const introDone = introDoneRef.current || reduced;
      const introT = elapsed / INTRO_MS;

      for (let i = 0; i < count; i++) {
        const [x, y, d] = projectSingle(i, scale, cx, cy, cosY, sinY, cosP, sinP, introT, introDone);
        sx[i] = x;
        sy[i] = y;
        depth[i] = d;
      }

      syncHighlight();
      updateHover(scale, cx, cy, cosY, sinY, cosP, sinP, introT, introDone);

      const linkColor = isDark ? "176, 178, 182" : "34, 35, 37";
      ctx.clearRect(0, 0, width, height);
      ctx.globalCompositeOperation = isDark ? "lighter" : "source-over";
      const dimmed = hasHighlight || hovered >= 0;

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

      ctx.lineWidth = isDark ? 0.8 : 0.9;
      for (let bucket = 0; bucket < DEPTH_BUCKETS; bucket++) {
        const list = linkBuckets[bucket];
        if (list.length === 0) continue;
        ctx.beginPath();
        for (let k = 0; k < list.length; k++) {
          const l = list[k];
          ctx.moveTo(sx[links[l]], sy[links[l]]);
          ctx.lineTo(sx[links[l + 1]], sy[links[l + 1]]);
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
          const x = ax + (bx - ax) * p.t;
          const y = ay + (by - ay) * p.t;
          const tail = Math.max(0, p.t - 0.55);
          ctx.globalAlpha = 0.25 + ((depth[p.a] + depth[p.b]) * 0.5) * 0.75;
          ctx.strokeStyle = p.color;
          ctx.beginPath();
          ctx.moveTo(ax + (bx - ax) * tail, ay + (by - ay) * tail);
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
            ctx.globalAlpha = 0.25 + ((depth[p.a] + depth[p.b]) * 0.5) * 0.75;
            ctx.drawImage(sprite, x - 6, y - 6, 12, 12);
          }
        }
      }

      for (let t = 0; t < tones.length; t++) chatGlowBuckets[t].length = 0;
      for (let b = 0; b < chatDotBuckets.length; b++) chatDotBuckets[b].length = 0;
      activeChats.length = 0;
      const glowScale = isDark ? 1 : 0.7;
      const glowDim = dimmed ? 0.3 : 1;
      const dotDim = dimmed ? 0.35 : 1;

      for (let ci = 0; ci < chatCount; ci++) {
        const i = chatNodeIdx[ci];
        const near = depth[i];
        const active = i === hovered || (hasHighlight && litMask[ci] === 1);
        const boost = active ? 1 : Math.min(1, Math.max(flare[i] * 0.85, pulseBoost * 0.32));
        const r = chatBaseRadius[ci] * (0.55 + near * 0.75) * (1 + boost * 0.34);
        const glow = r * (active ? 8.2 : 4.5 + boost * 1.9);
        chatRadius[ci] = r;
        chatGlow[ci] = glow;
        if (active) {
          activeChats.push(ci);
          continue;
        }
        const t = chatToneIdx[ci];
        chatAlpha[ci] = (0.2 + near * 0.8) * glowDim * glowScale;
        chatGlowBuckets[t].push(ci);
        const b = Math.min(DEPTH_BUCKETS - 1, Math.floor(near * DEPTH_BUCKETS));
        chatDotBuckets[b * tones.length + t].push(ci);
      }

      for (let t = 0; t < tones.length; t++) {
        const list = chatGlowBuckets[t];
        const sprite = toneSprites[t];
        for (let k = 0; k < list.length; k++) {
          const ci = list[k];
          const i = chatNodeIdx[ci];
          const half = chatGlow[ci] * 0.5;
          ctx.globalAlpha = chatAlpha[ci];
          ctx.drawImage(sprite, sx[i] - half, sy[i] - half, chatGlow[ci], chatGlow[ci]);
        }
      }
      if (activeChats.length > 0) {
        ctx.globalAlpha = glowScale;
        for (let k = 0; k < activeChats.length; k++) {
          const ci = activeChats[k];
          const i = chatNodeIdx[ci];
          const half = chatGlow[ci] * 0.5;
          ctx.drawImage(toneSprites[0], sx[i] - half, sy[i] - half, chatGlow[ci], chatGlow[ci]);
        }
      }
      for (let b = 0; b < DEPTH_BUCKETS; b++) {
        ctx.globalAlpha = (0.3 + ((b + 0.5) / DEPTH_BUCKETS) * 0.7) * dotDim;
        for (let t = 0; t < tones.length; t++) {
          const list = chatDotBuckets[b * tones.length + t];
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

    const draw = webgl ? drawWebGL : draw2D;

    applyThemeRef.current = (mode: ThemeMode) => {
      if (mode === currentMode) return;
      currentMode = mode;
      isDark = mode === "dark";
      const next = computePalette(mode);
      tones = next.tones;
      tonesRgb = next.tonesRgb;
      linkRgb = next.linkRgb;
      for (let pi = 0; pi < pulses.length; pi++) {
        pulses[pi].color = tones[pulses[pi].toneIdx];
      }
      if (webgl) {
        webgl.setTheme(isDark, linkRgb, chatColorsRgb);
      } else {
        toneSprites = tones.map(spriteFor);
      }
      if (width > 0 && height > 0) draw(performance.now());
    };

    const resize = () => {
      const rect = canvas.getBoundingClientRect();
      const nextDpr = Math.min(window.devicePixelRatio || 1, maxDpr);
      const nextWidth = rect.width;
      const nextHeight = rect.height;
      const pw = Math.round(nextWidth * nextDpr);
      const ph = Math.round(nextHeight * nextDpr);
      if (
        nextWidth === width &&
        nextHeight === height &&
        nextDpr === dpr &&
        canvas.width === pw &&
        canvas.height === ph
      ) {
        return;
      }
      width = nextWidth;
      height = nextHeight;
      dpr = nextDpr;
      canvas.width = pw;
      canvas.height = ph;
      if (ctx) ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      if (width > 0 && height > 0) draw(performance.now());
    };

    const step = (dt: number) => {
      const audio = audioStateRef.current;
      const target = audioTargetRef.current;
      const stale = performance.now() - audio.lastFrameAt > 400;
      const tBass = stale || !live.current.musicPulse ? 0 : target.bass;
      const tMid = stale || !live.current.musicPulse ? 0 : target.mid;
      const tHigh = stale || !live.current.musicPulse ? 0 : target.high;
      const tLevel = stale || !live.current.musicPulse ? 0 : target.level;
      const tBeat = stale || !live.current.musicPulse ? 0 : target.beat;

      const smoothEnv = (cur: number, dst: number, attack: number, release: number) => {
        const k = 1 - Math.exp(-dt * (dst > cur ? attack : release));
        const next = cur + (dst - cur) * k;
        return next < 0.003 ? 0 : next;
      };
      audio.bass = smoothEnv(audio.bass, tBass, 24, 6.2);
      audio.mid = smoothEnv(audio.mid, tMid, 20, 6.8);
      audio.high = smoothEnv(audio.high, tHigh, 48, 14);
      audio.level = smoothEnv(audio.level, tLevel, 24, 7);
      audio.beat = smoothEnv(audio.beat, tBeat, 55, 10);

      // Advance the front-to-back cortical tide faster when vocals/mids swell.
      audio.midPhase += dt * (1.8 + audio.mid * 5.8 + audio.high * 2.4);

      if (audio.pendingBurst > 0 && live.current.musicPulse && chatCount > 0) {
        const strength = audio.pendingBurst;
        audio.pendingBurst = 0;
        // Dual-ring radial shockwave: rapid kicks overlap smoothly instead of resetting mid-flight.
        const amp = Math.min(1, 0.58 + strength * 0.42);
        if (audio.nextWaveSlot === 0) {
          audio.wave1Pos = 0.0;
          audio.wave1Amp = amp;
        } else {
          audio.wave2Pos = 0.0;
          audio.wave2Amp = amp;
        }
        audio.nextWaveSlot = 1 - audio.nextWaveSlot;
        const burstCount = Math.min(chatCount, Math.max(5, Math.round(5 + strength * 10)));
        for (let k = 0; k < burstCount; k++) {
          const ni = chatNodeIdx[Math.floor(rng() * chatCount)];
          const nextFlare = Math.min(0.95, 0.5 + strength * 0.45);
          if (nextFlare > flare[ni]) flare[ni] = nextFlare;
        }
      }
      if (audio.wave1Amp > 0.001) {
        audio.wave1Pos += dt * 3.1;
        audio.wave1Amp *= Math.exp(-dt * 3.5);
        if (audio.wave1Pos > 1.8 || audio.wave1Amp < 0.015) audio.wave1Amp = 0;
      }
      if (audio.wave2Amp > 0.001) {
        audio.wave2Pos += dt * 3.1;
        audio.wave2Amp *= Math.exp(-dt * 3.5);
        if (audio.wave2Pos > 1.8 || audio.wave2Amp < 0.015) audio.wave2Amp = 0;
      }

      // Hi-hat / high-frequency spikes ignite quick crystalline sparkles across random nodes.
      const highJump = audio.high - audio.prevHigh;
      const nowMs = performance.now();
      if (
        live.current.musicPulse &&
        chatCount > 0 &&
        audio.high > 0.38 &&
        highJump > 0.08 &&
        nowMs - audio.lastSparkAt > 75
      ) {
        audio.lastSparkAt = nowMs;
        const sparks = Math.min(chatCount, Math.max(3, Math.round(3 + audio.high * 7)));
        for (let k = 0; k < sparks; k++) {
          const ni = chatNodeIdx[Math.floor(rng() * chatCount)];
          if (0.78 > flare[ni]) flare[ni] = 0.78;
        }
      }
      audio.prevHigh = audio.high;

      if (!drag && !scrubbing) {
        const cruise = pointer && hovered >= 0 ? 0 : 0.08 + audio.level * 0.11 + audio.beat * 0.16;
        yawRef.current += (cruise + spin) * dt;
        spin *= Math.exp(-dt * 2.4);
        // Subtle pitch nod driven by heavy bass vs. idle horizon.
        const targetPitch = 0.16 + audio.bass * 0.065;
        pitchRef.current += (targetPitch - pitchRef.current) * Math.min(1, dt * 1.8);
      }
      // Mids and highs drive neural signal traffic along edges so melodies feel alive.
      const rate = (live.current.isSyncing ? 4 : 1) * (1 + audio.mid * 3.2 + audio.high * 1.6 + audio.beat * 1.8);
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
      for (let i = 0; i < count; i++) {
        if (flare[i] > 0.002) flare[i] *= fade;
        else flare[i] = 0;
      }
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
      const now = performance.now();
      pointer = p;
      scrubbing = false;
      clearLongPress();
      drag = { ...p, t: now, moved: false };
      spin = 0;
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
          redrawIfStill();
        }, 280);
      }
    };
    const onMove = (e: PointerEvent) => {
      const p = toLocal(e);
      const now = performance.now();
      if (scrubbing) {
        pointer = p;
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
          const moveDt = Math.max(0.004, (now - drag.t) / 1000);
          const dYaw = dx * 0.0065;
          yawRef.current += dYaw;
          pitchRef.current = Math.max(-0.7, Math.min(0.9, pitchRef.current + dy * 0.0055));
          // Framerate-independent angular velocity so flicks feel crisp at 60/90/120 Hz.
          const vel = Math.max(-8, Math.min(8, dYaw / moveDt));
          spin = spin * 0.35 + vel * 0.65;
          drag = { ...p, t: now, moved: true };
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
          activeDirty = true;
          label.dataset.visible = "false";
        }
        redrawIfStill();
        return;
      }
      const wasClick = drag !== null && !drag.moved;
      drag = null;
      canvas.style.cursor = hovered >= 0 ? "pointer" : "grab";
      if (wasClick) {
        const now = performance.now();
        draw(now);
        if (hovered >= 0) {
          live.current.onSelectChat?.(visible[chatOf[hovered]].chat_id);
        }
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
      applyThemeRef.current = null;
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
      webgl?.dispose();
    };
  }, [scene, visible]);

  return (
    <div className="ct-brain">
      <canvas
        ref={canvasRef}
        className="ct-brain-canvas"
        role="img"
        aria-label={t("brainCanvasAria")}
      />
      <div ref={labelRef} className="ct-brain-label" data-visible="false" aria-hidden="true" />
    </div>
  );
});
