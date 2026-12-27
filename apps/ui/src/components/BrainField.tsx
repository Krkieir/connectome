import React, { memo, useEffect, useMemo, useRef } from "react";
import { TONES, type ThemeMode } from "../utils/palette";
import { getProviderLabel, getProviderTone } from "../utils/providers";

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
  /** Подсвечивает один чат или область тега */
  highlight?: BrainHighlight | null;
  onSelectChat?: (chatId: string) => void;
}

/** Больше узлов не помогает читаемости, но заметно дороже в отрисовке */
const MAX_CHATS = 600;
const TISSUE_POINTS = 620;
const LINKS_PER_POINT = 3;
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

  for (let i = 0; i < count; i++) {
    const p = samplePoint(rng);
    const d = randomDirection(rng);
    const spread = 1.8 + rng() * 1.6;
    for (let k = 0; k < 3; k++) {
      pos[i * 3 + k] = p[k];
      from[i * 3 + k] = d[k] * spread;
    }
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
  groups.forEach(([tag, members], g) => {
    const order: number[] = [];
    for (let i = 0; i < count; i++) {
      if (!taken[i]) order.push(i);
    }
    if (tag !== "") {
      const y = 1 - (2 * (g + 0.5)) / groups.length;
      const phi = g * 2.39996;
      const s = Math.sqrt(1 - y * y);
      const ax = Math.cos(phi) * s * 0.7;
      const ay = y * 0.6 + 0.05;
      const az = Math.sin(phi) * s;
      const dist = (i: number) =>
        (pos[i * 3] - ax) ** 2 + (pos[i * 3 + 1] - ay) ** 2 + (pos[i * 3 + 2] - az) ** 2;
      order.sort((a, b) => dist(a) - dist(b));
    }
    members.forEach((chatIndex, m) => {
      // Через одну точку: между чатами остаётся ткань, область не слипается
      const slot = order[Math.min(m * 2, order.length - 1 - (members.length - 1 - m))];
      taken[slot] = 1;
      chatOf[slot] = chatIndex;
    });
  });

  const adjacency: number[][] = Array.from({ length: count }, () => []);
  const links: number[] = [];
  for (let i = 0; i < count; i++) {
    const ix = pos[i * 3];
    const iy = pos[i * 3 + 1];
    const iz = pos[i * 3 + 2];
    const near: { j: number; d: number }[] = [];
    for (let j = 0; j < count; j++) {
      if (j === i) continue;
      const dx = ix - pos[j * 3];
      const dy = iy - pos[j * 3 + 1];
      const dz = iz - pos[j * 3 + 2];
      const dSq = dx * dx + dy * dy + dz * dz;
      if (dSq < MAX_LINK_SQ) near.push({ j, d: dSq });
    }
    near.sort((a, b) => a.d - b.d);
    const limit = Math.min(LINKS_PER_POINT, near.length);
    for (let n = 0; n < limit; n++) {
      const j = near[n].j;
      if (adjacency[i].includes(j)) continue;
      adjacency[i].push(j);
      adjacency[j].push(i);
      links.push(i, j);
    }
  }

  return { count, pos, from, links: Uint16Array.from(links), adjacency, chatOf };
}

function createGlowSprite(color: string): HTMLCanvasElement {
  const size = 64;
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
  highlight = null,
  onSelectChat,
}) => {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const labelRef = useRef<HTMLDivElement | null>(null);
  const yawRef = useRef(-1.05);
  const introDoneRef = useRef(false);

  const visible = useMemo(() => chats.slice(0, MAX_CHATS), [chats]);
  const scene = useMemo(() => buildScene(visible), [visible]);

  // Кадр читает свежие значения из ref, чтобы не пересоздавать цикл отрисовки
  const live = useRef({ isSyncing, paused, highlight, onSelectChat });
  live.current = { isSyncing, paused, highlight, onSelectChat };

  useEffect(() => {
    const canvas = canvasRef.current;
    const label = labelRef.current;
    const ctx = canvas?.getContext("2d");
    if (!canvas || !label || !ctx) return;

    const reduced = window.matchMedia("(prefers-reduced-motion: reduce)").matches;
    const isDark = theme === "dark";
    const tones = TONES[theme];
    const linkColor = isDark ? "176, 178, 182" : "34, 35, 37";
    const { count, pos, from, links, adjacency, chatOf } = scene;
    const chatNodes = Array.from({ length: count }, (_, i) => i).filter((i) => chatOf[i] >= 0);

    const sprites = new Map<string, HTMLCanvasElement>();
    const spriteFor = (color: string) => {
      let sprite = sprites.get(color);
      if (!sprite) {
        sprite = createGlowSprite(color);
        sprites.set(color, sprite);
      }
      return sprite;
    };

    let width = 0;
    let height = 0;
    let raf = 0;
    let last = performance.now();
    const started = last;
    let pitch = 0.16;
    let spin = 0;
    let hovered = -1;
    let pointer: { x: number; y: number } | null = null;
    let drag: { x: number; y: number; moved: boolean } | null = null;
    let scrubbing = false;
    let longPressTimer: number | null = null;
    let pressStart: { x: number; y: number } | null = null;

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

    const rng = createRng(99);
    const pulses = Array.from({ length: PULSE_COUNT }, (_, i) => {
      const a = Math.floor(rng() * count);
      return { a, b: adjacency[a][0] ?? a, t: rng(), speed: 0.9 + rng() * 1.5, color: tones[i % 3] };
    });

    const resize = () => {
      const rect = canvas.getBoundingClientRect();
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      width = rect.width;
      height = rect.height;
      canvas.width = Math.round(width * dpr);
      canvas.height = Math.round(height * dpr);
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
      const elapsed = reduced || introDoneRef.current ? INTRO_MS * 2 : now - started;
      if (elapsed >= INTRO_MS * 1.5) introDoneRef.current = true;

      for (let i = 0; i < count; i++) {
        const delay = (i % 97) / 97;
        const raw = Math.min(1, Math.max(0, (elapsed / INTRO_MS - delay * 0.45) / 0.85));
        const k = 1 - Math.pow(1 - raw, 4);
        const x = from[i * 3] + (pos[i * 3] - from[i * 3]) * k;
        const y = from[i * 3 + 1] + (pos[i * 3 + 1] - from[i * 3 + 1]) * k;
        const z = from[i * 3 + 2] + (pos[i * 3 + 2] - from[i * 3 + 2]) * k;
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

    const isLit = (chat: BrainFieldChat): boolean => {
      const h = live.current.highlight;
      if (!h) return false;
      return h.chatId ? chat.chat_id === h.chatId : Boolean(h.tag && chat.tags.includes(h.tag));
    };

    const updateHover = () => {
      if (!pointer && hovered === -1) return;
      let best = -1;
      const radius = scrubbing ? HIT_RADIUS * 1.45 : HIT_RADIUS;
      if (pointer && (scrubbing || !drag?.moved)) {
        let bestScore = radius;
        for (const i of chatNodes) {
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
      updateHover();
      ctx.clearRect(0, 0, width, height);
      ctx.globalCompositeOperation = isDark ? "lighter" : "source-over";
      const dimmed = live.current.highlight !== null || hovered >= 0;

      // Один проход раскладывает связи и точки ткани по корзинам глубины
      for (let b = 0; b < DEPTH_BUCKETS; b++) {
        linkBuckets[b].length = 0;
        nodeBuckets[b].length = 0;
      }
      for (let l = 0; l < links.length; l += 2) {
        const d = (depth[links[l]] + depth[links[l + 1]]) * 0.5;
        const b = Math.min(DEPTH_BUCKETS - 1, Math.floor(d * DEPTH_BUCKETS));
        linkBuckets[b].push(l);
      }
      for (let i = 0; i < count; i++) {
        if (chatOf[i] >= 0) continue;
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

      if (!reduced) {
        for (const p of pulses) {
          const x = sx[p.a] + (sx[p.b] - sx[p.a]) * p.t;
          const y = sy[p.a] + (sy[p.b] - sy[p.a]) * p.t;
          const tail = Math.max(0, p.t - 0.55);
          const d = (depth[p.a] + depth[p.b]) * 0.5;
          ctx.globalAlpha = 0.25 + d * 0.75;
          ctx.strokeStyle = p.color;
          ctx.lineWidth = 1.4;
          ctx.beginPath();
          ctx.moveTo(sx[p.a] + (sx[p.b] - sx[p.a]) * tail, sy[p.a] + (sy[p.b] - sy[p.a]) * tail);
          ctx.lineTo(x, y);
          ctx.stroke();
          ctx.drawImage(spriteFor(p.color), x - 6, y - 6, 12, 12);
        }
      }

      for (const i of chatNodes) {
        const chat = visible[chatOf[i]];
        const active = i === hovered || isLit(chat);
        const color = active ? tones[0] : getProviderTone(chat.provider, theme);
        const near = depth[i];
        const boost = active ? 1 : flare[i];
        const r = (1.5 + Math.min(3, Math.sqrt(chat.message_count) * 0.55)) * (0.55 + near * 0.75) * (1 + boost * 0.55);
        const glow = r * (active ? 9 : 5 + boost * 3);
        ctx.globalAlpha = (active ? 1 : (0.2 + near * 0.8) * (dimmed ? 0.3 : 1)) * (isDark ? 1 : 0.7);
        ctx.drawImage(spriteFor(color), sx[i] - glow / 2, sy[i] - glow / 2, glow, glow);
        ctx.globalAlpha = active ? 1 : (0.3 + near * 0.7) * (dimmed ? 0.35 : 1);
        ctx.fillStyle = color;
        ctx.beginPath();
        ctx.arc(sx[i], sy[i], r, 0, Math.PI * 2);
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
      for (const p of pulses) {
        p.t += p.speed * rate * dt;
        if (p.t < 1) continue;
        const next = adjacency[p.b].filter((j) => j !== p.a);
        flare[p.b] = 1;
        const from = p.b;
        p.b = next.length > 0 ? next[Math.floor(rng() * next.length)] : p.a;
        p.a = from;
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
  }, [scene, theme, visible, paused]);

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
