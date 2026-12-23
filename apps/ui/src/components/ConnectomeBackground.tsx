import React, { useEffect, useRef } from "react";
import "./connectome.css";

export interface ConnectomeBackgroundProps {
  /** Усиливает и ускоряет бегущие импульсы во время синхронизации */
  isSyncing?: boolean;
  /** Включает лёгкий параллакс сети при движении курсора (по умолчанию true) */
  enableParallax?: boolean;
}

const VIEW_W = 520;
const VIEW_H = 900;
const CELL = 64;
const MAX_LINK = 104;

interface NetNode {
  x: number;
  y: number;
  r: number;
  hub: boolean;
  /** 1 у края экрана, 0 на внутренней границе сети */
  fade: number;
}

interface NetLink {
  a: number;
  b: number;
  cx: number;
  cy: number;
}

interface Network {
  nodes: NetNode[];
  links: NetLink[];
  pulses: string[];
}

/** Детерминированный ГПСЧ (mulberry32): узор одинаков при каждом рендере */
function createRng(seed: number): () => number {
  let state = seed;
  return () => {
    state = (state + 0x6d2b79f5) | 0;
    let t = Math.imul(state ^ (state >>> 15), 1 | state);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function buildNetwork(seed: number): Network {
  const rng = createRng(seed);
  const nodes: NetNode[] = [];

  // Узлы на сетке со случайным сдвигом; сеть сужается к середине высоты,
  // оставляя место центральному блоку
  for (let row = 0; row * CELL <= VIEW_H + CELL; row++) {
    for (let col = 0; col * CELL <= VIEW_W; col++) {
      const x = (col + (row % 2) * 0.5 + (rng() - 0.5) * 0.75) * CELL;
      const y = (row + (rng() - 0.5) * 0.75) * CELL;
      const bend = (y - VIEW_H / 2) / (VIEW_H / 2);
      const fade = Math.min(1, 1 - x / (250 + 230 * bend * bend));
      const keep = rng() < 0.4 + fade;
      const hub = rng() < 0.16;
      const r = hub ? 3.6 + rng() * 1.6 : 1.3 + rng() * 1.1;
      if (fade > 0.04 && keep) nodes.push({ x, y, r, hub, fade });
    }
  }

  // Каждый узел соединяется с ближайшими соседями, хабы — с большим числом
  const links: NetLink[] = [];
  const seen = new Set<string>();
  nodes.forEach((node, i) => {
    nodes
      .map((other, j) => ({ j, d: Math.hypot(other.x - node.x, other.y - node.y) }))
      .filter(({ j, d }) => j !== i && d < MAX_LINK)
      .sort((p, q) => p.d - q.d)
      .slice(0, node.hub ? 5 : 2)
      .forEach(({ j }) => {
        const a = Math.min(i, j);
        const b = Math.max(i, j);
        const key = `${a}-${b}`;
        if (seen.has(key)) return;
        seen.add(key);
        const bow = (rng() - 0.5) * 0.45;
        const from = nodes[a];
        const to = nodes[b];
        links.push({
          a,
          b,
          cx: (from.x + to.x) / 2 - (to.y - from.y) * bow,
          cy: (from.y + to.y) / 2 + (to.x - from.x) * bow,
        });
      });
  });

  // Маршруты импульсов: обход связей от хабов без повторного захода в узел
  const pulses = nodes
    .flatMap((node, i) => (node.hub ? [i] : []))
    .map((start) => {
      const visited = new Set([start]);
      let current = start;
      let d = `M${nodes[start].x.toFixed(1)},${nodes[start].y.toFixed(1)}`;
      while (visited.size < 10) {
        const options = links.filter(
          (l) =>
            (l.a === current && !visited.has(l.b)) ||
            (l.b === current && !visited.has(l.a))
        );
        if (options.length === 0) break;
        const link = options[Math.floor(rng() * options.length)];
        current = link.a === current ? link.b : link.a;
        visited.add(current);
        d += ` Q${link.cx.toFixed(1)},${link.cy.toFixed(1)} ${nodes[current].x.toFixed(1)},${nodes[current].y.toFixed(1)}`;
      }
      return { d, length: visited.size };
    })
    .sort((p, q) => q.length - p.length)
    .slice(0, 5)
    .map(({ d }) => d);

  return { nodes, links, pulses };
}

const NETWORKS = { left: buildNetwork(7), right: buildNetwork(42) };

const NeuralSvg: React.FC<{ side: "left" | "right" }> = ({ side }) => {
  const { nodes, links, pulses } = NETWORKS[side];
  return (
    <svg
      className={`ct-mesh ct-mesh--${side}`}
      viewBox={`0 0 ${VIEW_W} ${VIEW_H}`}
      preserveAspectRatio="xMinYMid slice"
      aria-hidden="true"
    >
      {/* Связи (аксоны) */}
      {links.map(({ a, b, cx, cy }) => (
        <path
          key={`${a}-${b}`}
          className="ct-net-link"
          d={`M${nodes[a].x.toFixed(1)},${nodes[a].y.toFixed(1)} Q${cx.toFixed(1)},${cy.toFixed(1)} ${nodes[b].x.toFixed(1)},${nodes[b].y.toFixed(1)}`}
          opacity={(0.2 + 0.8 * Math.min(nodes[a].fade, nodes[b].fade)).toFixed(2)}
        />
      ))}

      {/* Импульсы, бегущие от хабов по связям */}
      {pulses.map((d, i) => (
        <path
          key={d}
          className="ct-pulse-path"
          d={d}
          pathLength={100}
          style={{ animationDelay: `${i * -2.7}s` }}
        />
      ))}

      {/* Узлы (нейроны); у хабов — дополнительный контур */}
      {nodes.map(({ x, y, r, hub, fade }, i) => (
        <g key={i} opacity={(0.3 + 0.7 * fade).toFixed(2)}>
          {hub && <circle className="ct-net-ring" cx={x} cy={y} r={r + 5} />}
          <circle className="ct-net-node" cx={x} cy={y} r={r} />
        </g>
      ))}
    </svg>
  );
};

export const ConnectomeBackground: React.FC<ConnectomeBackgroundProps> = ({
  isSyncing = false,
  enableParallax = true,
}) => {
  const layerRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!enableParallax) return;

    const prefersReduced = window.matchMedia(
      "(prefers-reduced-motion: reduce)"
    ).matches;
    const isTouchDevice = window.matchMedia(
      "(hover: none), (pointer: coarse)"
    ).matches;
    if (prefersReduced || isTouchDevice) return;

    let rafId = 0;

    const handleMouseMove = (event: MouseEvent) => {
      cancelAnimationFrame(rafId);
      rafId = requestAnimationFrame(() => {
        if (!layerRef.current) return;
        const nx = event.clientX / window.innerWidth - 0.5;
        const ny = event.clientY / window.innerHeight - 0.5;
        const tx = (-nx * 14).toFixed(2);
        const ty = (-ny * 10).toFixed(2);
        layerRef.current.style.transform = `translate3d(${tx}px, ${ty}px, 0)`;
      });
    };

    window.addEventListener("mousemove", handleMouseMove, { passive: true });
    return () => {
      cancelAnimationFrame(rafId);
      window.removeEventListener("mousemove", handleMouseMove);
    };
  }, [enableParallax]);

  return (
    <div
      className={`ct-bg-root ${isSyncing ? "ct-bg-root--syncing" : ""}`}
      aria-hidden="true"
    >
      <div ref={layerRef} className="ct-mesh-layer">
        <NeuralSvg side="left" />
        <NeuralSvg side="right" />
      </div>
      <div className="ct-grain" />
    </div>
  );
};
