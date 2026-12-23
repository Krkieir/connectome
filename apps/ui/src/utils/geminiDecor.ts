import type { GeminiPaneDecor } from "../api/types";
import { buildScene, createRng, DEPTH_BUCKETS } from "../components/BrainField";
import { TONES, type ThemeMode } from "./palette";

const WIDTH = 1000;
const HEIGHT = 760;
const YAW = -1.05;
const PITCH = 0.16;
const PULSES = 36;

/** The home screen's brain as a still SVG with running pulses. Holds no chats: Google sees it. */
function brainSvg(theme: ThemeMode): string {
  const { count, pos, links } = buildScene([]);
  const isDark = theme === "dark";
  const rgb = isDark ? "176,178,182" : "34,35,37";
  const scale = Math.min(WIDTH * 0.4, HEIGHT * 0.45);
  const x: string[] = [];
  const y: string[] = [];
  const depth: number[] = [];
  for (let i = 0; i < count; i++) {
    const [px, py, pz] = [pos[i * 3], pos[i * 3 + 1], pos[i * 3 + 2]];
    const rx = px * Math.cos(YAW) + pz * Math.sin(YAW);
    const rz = pz * Math.cos(YAW) - px * Math.sin(YAW);
    const ry = py * Math.cos(PITCH) - rz * Math.sin(PITCH);
    const rd = rz * Math.cos(PITCH) + py * Math.sin(PITCH);
    const persp = 3.4 / (3.4 - rd);
    x.push((WIDTH / 2 + rx * scale * persp).toFixed(1));
    y.push((HEIGHT * 0.47 - ry * scale * persp).toFixed(1));
    depth.push(Math.min(1, Math.max(0, (rd + 1.1) / 2.2)));
  }

  const bucketOf = (d: number) => Math.min(DEPTH_BUCKETS - 1, Math.floor(d * DEPTH_BUCKETS));
  const segment = (l: number) =>
    `M${x[links[l]]} ${y[links[l]]}L${x[links[l + 1]]} ${y[links[l + 1]]}`;
  const lines = Array.from({ length: DEPTH_BUCKETS }, () => "");
  for (let l = 0; l < links.length; l += 2) {
    lines[bucketOf((depth[links[l]] + depth[links[l + 1]]) / 2)] += segment(l);
  }
  // A zero-length segment with round caps is a dot
  const dots = Array.from({ length: DEPTH_BUCKETS }, () => "");
  for (let i = 0; i < count; i++) dots[bucketOf(depth[i])] += `M${x[i]} ${y[i]}h0`;

  let body = "";
  for (let b = 0; b < DEPTH_BUCKETS; b++) {
    const alpha = 0.05 + (b / (DEPTH_BUCKETS - 1)) * (isDark ? 0.27 : 0.34);
    body += `<path d="${lines[b]}" stroke="rgba(${rgb},${alpha.toFixed(3)})" stroke-width="1"/>`;
    body += `<path d="${dots[b]}" stroke="rgba(${rgb},${(0.12 + b * 0.12).toFixed(2)})" stroke-width="${(1.6 + b * 0.5).toFixed(1)}"/>`;
  }

  const rng = createRng(99);
  for (let p = 0; p < PULSES; p++) {
    const node = Math.floor(rng() * count);
    const r = (1.6 + depth[node] * 2.6).toFixed(1);
    const opacity = (0.3 + depth[node] * 0.7).toFixed(2);
    body += `<circle cx="${x[node]}" cy="${y[node]}" r="${r}" fill="${TONES[theme][p % 3]}" fill-opacity="${opacity}"/>`;
    const link = Math.floor(rng() * (links.length / 2)) * 2;
    body +=
      `<path class="p" pathLength="1" d="${segment(link)}" stroke="${TONES[theme][p % 3]}" ` +
      `style="animation-delay:-${(rng() * 5).toFixed(1)}s"/>`;
  }

  return (
    `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${WIDTH} ${HEIGHT}" fill="none" stroke-linecap="round">` +
    "<style>.p{stroke-width:1.8;stroke-dasharray:.45 2;stroke-dashoffset:.5;animation:r 5s linear infinite}" +
    "@keyframes r{30%,to{stroke-dashoffset:-1.1}}" +
    "@media(prefers-reduced-motion:reduce){.p{display:none}}</style>" +
    `${body}</svg>`
  );
}

const svgUri = (svg: string) => `data:image/svg+xml,${encodeURIComponent(svg)}`;

let cached: GeminiPaneDecor | null = null;

/** Start-screen artwork handed to the Gemini page so both screens look the same. */
export function geminiPaneDecor(): GeminiPaneDecor {
  cached ??= { brain_dark: svgUri(brainSvg("dark")), brain_light: svgUri(brainSvg("light")) };
  return cached;
}
