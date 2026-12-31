/** Zero-dependency WebGL 1 renderer for BrainField (locked 120fps on mobile GPUs). */

export interface BrainSceneData {
  count: number;
  pos: Float32Array;
  from: Float32Array;
  links: Uint16Array;
  chatOf: Int16Array;
}

export interface BrainRenderFrame {
  width: number;
  height: number;
  dpr: number;
  scale: number;
  cx: number;
  cy: number;
  cosY: number;
  sinY: number;
  cosP: number;
  sinP: number;
  introT: number;
  introDone: boolean;
  dimmed: boolean;
  isDark: boolean;
  showPulses: boolean;
  pulseBoost: number;
  bass: number;
  mid: number;
  high: number;
  midPhase: number;
  wave1Pos: number;
  wave1Amp: number;
  wave2Pos: number;
  wave2Amp: number;
  pulseLineVerts: Float32Array;
  pulseLineCount: number;
  pulseHeadVerts: Float32Array;
  pulseHeadCount: number;
}

export interface BrainWebGLRenderer {
  setTheme(isDark: boolean, linkRgb: readonly [number, number, number], chatColorsRgb: Float32Array): void;
  setActive(activeMask: Float32Array): void;
  setFlare(flareValues: Float32Array): void;
  render(frame: BrainRenderFrame): void;
  dispose(): void;
}

const NODE_PROJ_GLSL = `
vec3 sampleBrainPos(vec3 pos, vec3 from, float delay, float introT, float introDone) {
  if (introDone > 0.5) return pos;
  float raw = clamp((introT - delay * 0.45) / 0.85, 0.0, 1.0);
  float inv = 1.0 - raw;
  float inv2 = inv * inv;
  float k = 1.0 - inv2 * inv2;
  return mix(from, pos, k);
}

float introFactor(float delay, float introT, float introDone) {
  if (introDone > 0.5) return 1.0;
  float raw = clamp((introT - delay * 0.45) / 0.85, 0.0, 1.0);
  float inv = 1.0 - raw;
  float inv2 = inv * inv;
  return 1.0 - inv2 * inv2;
}

struct AudioField {
  vec3 pos;
  float waveHit;
  float midHit;
  float sparkle;
};

// Maps each frequency band to a distinct 3D physical motion:
// - Beats (wave1/wave2): dual expanding radial shockwaves from center to cortex.
// - Bass: deep slow cortical breathing along lateral/vertical volume.
// - Mids (vocals/synths): smooth travelling neural tide sweeping front-to-back & lifting gyri.
// - Highs (hi-hats/cymbals): crisp outer-cortex surface shimmer without bloating nodes.
AudioField applyAudioField(
  vec3 p,
  float delay,
  float bass,
  float mid,
  float high,
  float midPhase,
  float wave1Pos,
  float wave1Amp,
  float wave2Pos,
  float wave2Amp
) {
  AudioField res;
  float dist = length(p);

  float hit1 = 0.0;
  if (wave1Amp > 0.001) {
    float d1 = dist - wave1Pos;
    hit1 = wave1Amp * exp(-d1 * d1 * 28.0);
  }
  float hit2 = 0.0;
  if (wave2Amp > 0.001) {
    float d2 = dist - wave2Pos;
    hit2 = wave2Amp * exp(-d2 * d2 * 28.0);
  }
  float waveHit = min(1.2, hit1 + hit2);

  // Flowing front-to-back cortical wave driven by mids (vocals, guitars, synths).
  float zWave = sin(p.z * 3.8 - midPhase);
  float midHit = mid * (0.5 + 0.5 * zWave);
  float tideLift = zWave * mid * 0.055;

  // Deep bass breathing stretches the hemispheres subtly sideways and slightly taller.
  vec3 breath = vec3(1.0 + bass * 0.065, 1.0 + bass * 0.045, 1.0 + bass * 0.03);
  vec3 outPos = p * breath * (1.0 + waveHit * 0.16);
  outPos.y += tideLift;

  // Crisp outer-shell twinkle driven by high frequencies (hi-hats, cymbals).
  float outerShell = smoothstep(0.55, 0.96, dist);
  float twinkle = 0.5 + 0.5 * sin(delay * 61.3 + midPhase * 2.8);
  float sparkle = high * outerShell * twinkle * twinkle;

  res.pos = outPos;
  res.waveHit = waveHit;
  res.midHit = midHit;
  res.sparkle = sparkle;
  return res;
}

vec4 projectBrain(vec3 p, float k, vec2 res, vec2 center, float scale, float cosY, float sinY, float cosP, float sinP, out float depth) {
  float rx = p.x * cosY + p.z * sinY;
  float rz = p.z * cosY - p.x * sinY;
  float ry = p.y * cosP - rz * sinP;
  float rd = rz * cosP + p.y * sinP;
  float persp = 3.4 / (3.4 - rd);
  vec2 px = vec2(center.x + rx * scale * persp, center.y - ry * scale * persp);
  vec2 ndc = (px / res) * 2.0 - 1.0;
  depth = clamp((rd + 1.1) / 2.2, 0.0, 1.0) * k;
  return vec4(ndc.x, -ndc.y, 0.0, 1.0);
}
`;

const LINK_VERT = `
attribute vec3 aPos;
attribute vec3 aFrom;
attribute float aDelay;

uniform vec2 uRes;
uniform vec2 uCenter;
uniform float uScale;
uniform float uCosY;
uniform float uSinY;
uniform float uCosP;
uniform float uSinP;
uniform float uIntroT;
uniform float uIntroDone;
uniform float uIsDark;
uniform float uDim;
uniform float uPulse;
uniform float uBass;
uniform float uMid;
uniform float uHigh;
uniform float uMidPhase;
uniform float uWave1Pos;
uniform float uWave1Amp;
uniform float uWave2Pos;
uniform float uWave2Amp;

varying float vAlpha;

${NODE_PROJ_GLSL}

void main() {
  float k = introFactor(aDelay, uIntroT, uIntroDone);
  vec3 p = sampleBrainPos(aPos, aFrom, aDelay, uIntroT, uIntroDone);
  AudioField af = applyAudioField(p, aDelay, uBass, uMid, uHigh, uMidPhase, uWave1Pos, uWave1Amp, uWave2Pos, uWave2Amp);
  float d;
  gl_Position = projectBrain(af.pos, k, uRes, uCenter, uScale, uCosY, uSinY, uCosP, uSinP, d);
  float baseAlpha = 0.05 + d * mix(0.34, 0.27, uIsDark);
  // Links carry the crisp 3D wave rings + sweeping mid tide without blowing out nodes.
  vAlpha = min(0.92, baseAlpha * mix(1.0, 0.6, uDim) * (1.0 + af.waveHit * 1.15 + af.midHit * 0.62 + af.sparkle * 0.55));
}
`;

const LINK_FRAG = `
precision mediump float;
uniform vec3 uColor;
varying float vAlpha;

void main() {
  gl_FragColor = vec4(uColor, vAlpha);
}
`;

const TISSUE_VERT = `
attribute vec3 aPos;
attribute vec3 aFrom;
attribute float aDelay;

uniform vec2 uRes;
uniform vec2 uCenter;
uniform float uScale;
uniform float uDpr;
uniform float uCosY;
uniform float uSinY;
uniform float uCosP;
uniform float uSinP;
uniform float uIntroT;
uniform float uIntroDone;
uniform float uMaxPointSize;
uniform float uPulse;
uniform float uBass;
uniform float uMid;
uniform float uHigh;
uniform float uMidPhase;
uniform float uWave1Pos;
uniform float uWave1Amp;
uniform float uWave2Pos;
uniform float uWave2Amp;

varying float vAlpha;
varying float vSize;

${NODE_PROJ_GLSL}

void main() {
  float k = introFactor(aDelay, uIntroT, uIntroDone);
  vec3 p = sampleBrainPos(aPos, aFrom, aDelay, uIntroT, uIntroDone);
  AudioField af = applyAudioField(p, aDelay, uBass, uMid, uHigh, uMidPhase, uWave1Pos, uWave1Amp, uWave2Pos, uWave2Amp);
  float d;
  gl_Position = projectBrain(af.pos, k, uRes, uCenter, uScale, uCosY, uSinY, uCosP, uSinP, d);
  float r = (0.6 + d * 0.9) * (1.0 + af.waveHit * 0.32 + af.sparkle * 0.42);
  float sz = min(uMaxPointSize, (r * 2.0 + 1.5) * uDpr);
  gl_PointSize = sz;
  vSize = sz;
  vAlpha = min(0.95, 0.12 + d * 0.58 + af.waveHit * 0.26 + af.midHit * 0.14 + af.sparkle * 0.45);
}
`;

const TISSUE_FRAG = `
precision mediump float;
uniform vec3 uColor;
varying float vAlpha;
varying float vSize;

void main() {
  float dist = length(gl_PointCoord - 0.5) * 2.0;
  float aa = max(0.12, 2.0 / max(1.0, vSize));
  float mask = 1.0 - smoothstep(0.75 - aa, 0.75 + aa, dist);
  if (mask <= 0.001) discard;
  gl_FragColor = vec4(uColor, vAlpha * mask);
}
`;

const CHAT_VERT = `
attribute vec3 aPos;
attribute vec3 aFrom;
attribute float aDelay;
attribute float aBaseRadius;
attribute vec3 aColor;
attribute float aFlare;
attribute float aActive;

uniform vec2 uRes;
uniform vec2 uCenter;
uniform float uScale;
uniform float uDpr;
uniform float uCosY;
uniform float uSinY;
uniform float uCosP;
uniform float uSinP;
uniform float uIntroT;
uniform float uIntroDone;
uniform float uIsDark;
uniform float uDim;
uniform vec3 uActiveColor;
uniform float uMaxPointSize;
uniform float uPulse;
uniform float uBass;
uniform float uMid;
uniform float uHigh;
uniform float uMidPhase;
uniform float uWave1Pos;
uniform float uWave1Amp;
uniform float uWave2Pos;
uniform float uWave2Amp;

varying vec3 vColor;
varying float vGlowAlpha;
varying float vCoreAlpha;
varying float vCoreRatio;
varying float vSize;

${NODE_PROJ_GLSL}

void main() {
  float k = introFactor(aDelay, uIntroT, uIntroDone);
  vec3 p = sampleBrainPos(aPos, aFrom, aDelay, uIntroT, uIntroDone);
  AudioField af = applyAudioField(p, aDelay, uBass, uMid, uHigh, uMidPhase, uWave1Pos, uWave1Amp, uWave2Pos, uWave2Amp);
  float d;
  gl_Position = projectBrain(af.pos, k, uRes, uCenter, uScale, uCosY, uSinY, uCosP, uSinP, d);

  float isAct = step(0.5, aActive);
  // Keep chat nodes crisp and star-like: waves lift brightness & gentle radius without whiteout.
  float audioLift = max(af.waveHit * 0.65, max(af.midHit * 0.38, af.sparkle * 0.9));
  float boost = mix(clamp(max(aFlare * 0.82, audioLift), 0.0, 1.0), 1.0, isAct);
  float r = aBaseRadius * (0.55 + d * 0.75) * (1.0 + boost * 0.30);
  float glowDiam = r * mix(4.3 + boost * 1.7, 8.0, isAct);
  float sz = min(uMaxPointSize, max(1.0, glowDiam * uDpr));
  gl_PointSize = sz;

  vSize = sz;
  vCoreRatio = clamp((r * 2.0) / max(1.0, glowDiam), 0.02, 0.9);
  vec3 tint = mix(aColor, vec3(1.0), af.sparkle * 0.35 * uIsDark);
  vColor = mix(tint, uActiveColor, isAct);

  float glowScale = mix(0.68, 0.74, uIsDark);
  float glowBase = mix((0.18 + d * 0.60) * mix(1.0, 0.3, uDim), 1.0, isAct);
  vGlowAlpha = min(0.92, glowBase * glowScale * (1.0 + af.waveHit * 0.36 + af.midHit * 0.22 + af.sparkle * 0.42 + aFlare * 0.22));
  vCoreAlpha = min(1.0, mix((0.35 + d * 0.65) * mix(1.0, 0.35, uDim), 1.0, isAct) * (1.0 + af.waveHit * 0.16 + af.sparkle * 0.25));
}
`;

const CHAT_FRAG = `
precision mediump float;
varying vec3 vColor;
varying float vGlowAlpha;
varying float vCoreAlpha;
varying float vCoreRatio;
varying float vSize;

void main() {
  float dist = length(gl_PointCoord - 0.5) * 2.0;
  if (dist > 1.0) discard;

  float glow = dist < 0.25
    ? mix(0.8, 0.3333, dist * 4.0)
    : mix(0.3333, 0.0, (dist - 0.25) / 0.75);
  float ga = glow * vGlowAlpha;

  float aa = max(0.03, 2.0 / max(1.0, vSize));
  float core = (1.0 - smoothstep(vCoreRatio - aa, vCoreRatio + aa, dist)) * vCoreAlpha;

  float a = clamp(ga + core * (1.0 - ga), 0.0, 1.0);
  if (a <= 0.002) discard;
  gl_FragColor = vec4(vColor, a);
}
`;

const PULSE_LINE_VERT = `
attribute vec2 aScreen;
attribute vec3 aColor;
attribute float aAlpha;

uniform vec2 uRes;
varying vec3 vColor;
varying float vAlpha;

void main() {
  vec2 ndc = (aScreen / uRes) * 2.0 - 1.0;
  gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
  vColor = aColor;
  vAlpha = aAlpha;
}
`;

const PULSE_LINE_FRAG = `
precision mediump float;
varying vec3 vColor;
varying float vAlpha;

void main() {
  gl_FragColor = vec4(vColor, vAlpha);
}
`;

const PULSE_HEAD_VERT = `
attribute vec2 aScreen;
attribute vec3 aColor;
attribute float aAlpha;

uniform vec2 uRes;
uniform float uDpr;
uniform float uMaxPointSize;
uniform float uPulse;
varying vec3 vColor;
varying float vAlpha;

void main() {
  vec2 ndc = (aScreen / uRes) * 2.0 - 1.0;
  gl_Position = vec4(ndc.x, -ndc.y, 0.0, 1.0);
  gl_PointSize = min(uMaxPointSize, (12.0 + uPulse * 5.0) * uDpr);
  vColor = aColor;
  vAlpha = min(1.0, aAlpha * (1.0 + uPulse * 0.25));
}
`;

const PULSE_HEAD_FRAG = `
precision mediump float;
varying vec3 vColor;
varying float vAlpha;

void main() {
  float dist = length(gl_PointCoord - 0.5) * 2.0;
  if (dist > 1.0) discard;
  float glow = dist < 0.25
    ? mix(0.8, 0.3333, dist * 4.0)
    : mix(0.3333, 0.0, (dist - 0.25) / 0.75);
  float a = glow * vAlpha;
  if (a <= 0.002) discard;
  gl_FragColor = vec4(vColor, a);
}
`;

function compileShader(gl: WebGLRenderingContext, type: number, source: string): WebGLShader | null {
  const shader = gl.createShader(type);
  if (!shader) return null;
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    gl.deleteShader(shader);
    return null;
  }
  return shader;
}

function linkProgram(gl: WebGLRenderingContext, vsSrc: string, fsSrc: string): WebGLProgram | null {
  const vs = compileShader(gl, gl.VERTEX_SHADER, vsSrc);
  const fs = compileShader(gl, gl.FRAGMENT_SHADER, fsSrc);
  if (!vs || !fs) {
    if (vs) gl.deleteShader(vs);
    if (fs) gl.deleteShader(fs);
    return null;
  }
  const prog = gl.createProgram();
  if (!prog) {
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    return null;
  }
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    gl.deleteProgram(prog);
    return null;
  }
  return prog;
}

export function hexToRgb01(hex: string): [number, number, number] {
  const clean = hex.startsWith("#") ? hex.slice(1) : hex;
  const n = Number.parseInt(clean, 16);
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

export function createBrainWebGLRenderer(
  canvas: HTMLCanvasElement,
  scene: BrainSceneData,
  chatNodeIdx: Int32Array,
  chatBaseRadius: Float32Array,
  initialChatColors: Float32Array,
  initialLinkRgb: readonly [number, number, number],
  activeRgb: readonly [number, number, number],
  maxPulses: number,
): BrainWebGLRenderer | null {
  const gl = canvas.getContext("webgl", {
    alpha: true,
    antialias: true,
    depth: false,
    stencil: false,
    premultipliedAlpha: true,
    preserveDrawingBuffer: false,
    powerPreference: "high-performance",
  });
  if (!gl) return null;

  const linkProg = linkProgram(gl, LINK_VERT, LINK_FRAG);
  const tissueProg = linkProgram(gl, TISSUE_VERT, TISSUE_FRAG);
  const chatProg = linkProgram(gl, CHAT_VERT, CHAT_FRAG);
  const pulseLineProg = linkProgram(gl, PULSE_LINE_VERT, PULSE_LINE_FRAG);
  const pulseHeadProg = linkProgram(gl, PULSE_HEAD_VERT, PULSE_HEAD_FRAG);

  if (!linkProg || !tissueProg || !chatProg || !pulseLineProg || !pulseHeadProg) {
    if (linkProg) gl.deleteProgram(linkProg);
    if (tissueProg) gl.deleteProgram(tissueProg);
    if (chatProg) gl.deleteProgram(chatProg);
    if (pulseLineProg) gl.deleteProgram(pulseLineProg);
    if (pulseHeadProg) gl.deleteProgram(pulseHeadProg);
    return null;
  }

  const range = gl.getParameter(gl.ALIASED_POINT_SIZE_RANGE) as Float32Array | null;
  const maxPointSize = range && range.length >= 2 ? range[1] : 64;

  const { count, pos, from, links, chatOf } = scene;
  const delays = new Float32Array(count);
  for (let i = 0; i < count; i++) delays[i] = (i % 97) / 97;

  const makeBuffer = (data: Float32Array, usage: number) => {
    const buf = gl.createBuffer();
    if (!buf) return null;
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.bufferData(gl.ARRAY_BUFFER, data, usage);
    return buf;
  };

  // Expand link vertices once on setup (WebGL 1 lacks vertex indexing over >65k or non-interleaved easily, and 4630 verts is tiny ~128 KB).
  const linkVertCount = links.length;
  const linkPosData = new Float32Array(linkVertCount * 3);
  const linkFromData = new Float32Array(linkVertCount * 3);
  const linkDelayData = new Float32Array(linkVertCount);
  for (let l = 0; l < linkVertCount; l++) {
    const ni = links[l];
    const sb = ni * 3;
    const db = l * 3;
    linkPosData[db] = pos[sb];
    linkPosData[db + 1] = pos[sb + 1];
    linkPosData[db + 2] = pos[sb + 2];
    linkFromData[db] = from[sb];
    linkFromData[db + 1] = from[sb + 1];
    linkFromData[db + 2] = from[sb + 2];
    linkDelayData[l] = delays[ni];
  }

  let tissueCount = 0;
  for (let i = 0; i < count; i++) {
    if (chatOf[i] < 0) tissueCount++;
  }
  const tissuePosData = new Float32Array(tissueCount * 3);
  const tissueFromData = new Float32Array(tissueCount * 3);
  const tissueDelayData = new Float32Array(tissueCount);
  let tw = 0;
  for (let i = 0; i < count; i++) {
    if (chatOf[i] >= 0) continue;
    const sb = i * 3;
    const db = tw * 3;
    tissuePosData[db] = pos[sb];
    tissuePosData[db + 1] = pos[sb + 1];
    tissuePosData[db + 2] = pos[sb + 2];
    tissueFromData[db] = from[sb];
    tissueFromData[db + 1] = from[sb + 1];
    tissueFromData[db + 2] = from[sb + 2];
    tissueDelayData[tw] = delays[i];
    tw++;
  }

  const chatCount = chatNodeIdx.length;
  const chatPosData = new Float32Array(chatCount * 3);
  const chatFromData = new Float32Array(chatCount * 3);
  const chatDelayData = new Float32Array(chatCount);
  for (let ci = 0; ci < chatCount; ci++) {
    const ni = chatNodeIdx[ci];
    const sb = ni * 3;
    const db = ci * 3;
    chatPosData[db] = pos[sb];
    chatPosData[db + 1] = pos[sb + 1];
    chatPosData[db + 2] = pos[sb + 2];
    chatFromData[db] = from[sb];
    chatFromData[db + 1] = from[sb + 1];
    chatFromData[db + 2] = from[sb + 2];
    chatDelayData[ci] = delays[ni];
  }

  const buffers = {
    linkPos: makeBuffer(linkPosData, gl.STATIC_DRAW),
    linkFrom: makeBuffer(linkFromData, gl.STATIC_DRAW),
    linkDelay: makeBuffer(linkDelayData, gl.STATIC_DRAW),
    tissuePos: makeBuffer(tissuePosData, gl.STATIC_DRAW),
    tissueFrom: makeBuffer(tissueFromData, gl.STATIC_DRAW),
    tissueDelay: makeBuffer(tissueDelayData, gl.STATIC_DRAW),
    chatPos: makeBuffer(chatPosData, gl.STATIC_DRAW),
    chatFrom: makeBuffer(chatFromData, gl.STATIC_DRAW),
    chatDelay: makeBuffer(chatDelayData, gl.STATIC_DRAW),
    chatRadius: makeBuffer(chatBaseRadius, gl.STATIC_DRAW),
    chatColor: makeBuffer(initialChatColors, gl.DYNAMIC_DRAW),
    chatFlare: makeBuffer(new Float32Array(chatCount), gl.DYNAMIC_DRAW),
    chatActive: makeBuffer(new Float32Array(chatCount), gl.DYNAMIC_DRAW),
    pulseLine: makeBuffer(new Float32Array(maxPulses * 2 * 6), gl.DYNAMIC_DRAW),
    pulseHead: makeBuffer(new Float32Array(maxPulses * 6), gl.DYNAMIC_DRAW),
  };

  let linkRgb: readonly [number, number, number] = initialLinkRgb;
  let activeColorRgb: readonly [number, number, number] = activeRgb;

  const loc = {
    link: {
      aPos: gl.getAttribLocation(linkProg, "aPos"),
      aFrom: gl.getAttribLocation(linkProg, "aFrom"),
      aDelay: gl.getAttribLocation(linkProg, "aDelay"),
      uRes: gl.getUniformLocation(linkProg, "uRes"),
      uCenter: gl.getUniformLocation(linkProg, "uCenter"),
      uScale: gl.getUniformLocation(linkProg, "uScale"),
      uCosY: gl.getUniformLocation(linkProg, "uCosY"),
      uSinY: gl.getUniformLocation(linkProg, "uSinY"),
      uCosP: gl.getUniformLocation(linkProg, "uCosP"),
      uSinP: gl.getUniformLocation(linkProg, "uSinP"),
      uIntroT: gl.getUniformLocation(linkProg, "uIntroT"),
      uIntroDone: gl.getUniformLocation(linkProg, "uIntroDone"),
      uIsDark: gl.getUniformLocation(linkProg, "uIsDark"),
      uDim: gl.getUniformLocation(linkProg, "uDim"),
      uPulse: gl.getUniformLocation(linkProg, "uPulse"),
      uBass: gl.getUniformLocation(linkProg, "uBass"),
      uMid: gl.getUniformLocation(linkProg, "uMid"),
      uHigh: gl.getUniformLocation(linkProg, "uHigh"),
      uMidPhase: gl.getUniformLocation(linkProg, "uMidPhase"),
      uWave1Pos: gl.getUniformLocation(linkProg, "uWave1Pos"),
      uWave1Amp: gl.getUniformLocation(linkProg, "uWave1Amp"),
      uWave2Pos: gl.getUniformLocation(linkProg, "uWave2Pos"),
      uWave2Amp: gl.getUniformLocation(linkProg, "uWave2Amp"),
      uColor: gl.getUniformLocation(linkProg, "uColor"),
    },
    tissue: {
      aPos: gl.getAttribLocation(tissueProg, "aPos"),
      aFrom: gl.getAttribLocation(tissueProg, "aFrom"),
      aDelay: gl.getAttribLocation(tissueProg, "aDelay"),
      uRes: gl.getUniformLocation(tissueProg, "uRes"),
      uCenter: gl.getUniformLocation(tissueProg, "uCenter"),
      uScale: gl.getUniformLocation(tissueProg, "uScale"),
      uDpr: gl.getUniformLocation(tissueProg, "uDpr"),
      uCosY: gl.getUniformLocation(tissueProg, "uCosY"),
      uSinY: gl.getUniformLocation(tissueProg, "uSinY"),
      uCosP: gl.getUniformLocation(tissueProg, "uCosP"),
      uSinP: gl.getUniformLocation(tissueProg, "uSinP"),
      uIntroT: gl.getUniformLocation(tissueProg, "uIntroT"),
      uIntroDone: gl.getUniformLocation(tissueProg, "uIntroDone"),
      uColor: gl.getUniformLocation(tissueProg, "uColor"),
      uMaxPointSize: gl.getUniformLocation(tissueProg, "uMaxPointSize"),
      uPulse: gl.getUniformLocation(tissueProg, "uPulse"),
      uBass: gl.getUniformLocation(tissueProg, "uBass"),
      uMid: gl.getUniformLocation(tissueProg, "uMid"),
      uHigh: gl.getUniformLocation(tissueProg, "uHigh"),
      uMidPhase: gl.getUniformLocation(tissueProg, "uMidPhase"),
      uWave1Pos: gl.getUniformLocation(tissueProg, "uWave1Pos"),
      uWave1Amp: gl.getUniformLocation(tissueProg, "uWave1Amp"),
      uWave2Pos: gl.getUniformLocation(tissueProg, "uWave2Pos"),
      uWave2Amp: gl.getUniformLocation(tissueProg, "uWave2Amp"),
    },
    chat: {
      aPos: gl.getAttribLocation(chatProg, "aPos"),
      aFrom: gl.getAttribLocation(chatProg, "aFrom"),
      aDelay: gl.getAttribLocation(chatProg, "aDelay"),
      aBaseRadius: gl.getAttribLocation(chatProg, "aBaseRadius"),
      aColor: gl.getAttribLocation(chatProg, "aColor"),
      aFlare: gl.getAttribLocation(chatProg, "aFlare"),
      aActive: gl.getAttribLocation(chatProg, "aActive"),
      uRes: gl.getUniformLocation(chatProg, "uRes"),
      uCenter: gl.getUniformLocation(chatProg, "uCenter"),
      uScale: gl.getUniformLocation(chatProg, "uScale"),
      uDpr: gl.getUniformLocation(chatProg, "uDpr"),
      uCosY: gl.getUniformLocation(chatProg, "uCosY"),
      uSinY: gl.getUniformLocation(chatProg, "uSinY"),
      uCosP: gl.getUniformLocation(chatProg, "uCosP"),
      uSinP: gl.getUniformLocation(chatProg, "uSinP"),
      uIntroT: gl.getUniformLocation(chatProg, "uIntroT"),
      uIntroDone: gl.getUniformLocation(chatProg, "uIntroDone"),
      uIsDark: gl.getUniformLocation(chatProg, "uIsDark"),
      uDim: gl.getUniformLocation(chatProg, "uDim"),
      uActiveColor: gl.getUniformLocation(chatProg, "uActiveColor"),
      uMaxPointSize: gl.getUniformLocation(chatProg, "uMaxPointSize"),
      uPulse: gl.getUniformLocation(chatProg, "uPulse"),
      uBass: gl.getUniformLocation(chatProg, "uBass"),
      uMid: gl.getUniformLocation(chatProg, "uMid"),
      uHigh: gl.getUniformLocation(chatProg, "uHigh"),
      uMidPhase: gl.getUniformLocation(chatProg, "uMidPhase"),
      uWave1Pos: gl.getUniformLocation(chatProg, "uWave1Pos"),
      uWave1Amp: gl.getUniformLocation(chatProg, "uWave1Amp"),
      uWave2Pos: gl.getUniformLocation(chatProg, "uWave2Pos"),
      uWave2Amp: gl.getUniformLocation(chatProg, "uWave2Amp"),
    },
    pulseLine: {
      aScreen: gl.getAttribLocation(pulseLineProg, "aScreen"),
      aColor: gl.getAttribLocation(pulseLineProg, "aColor"),
      aAlpha: gl.getAttribLocation(pulseLineProg, "aAlpha"),
      uRes: gl.getUniformLocation(pulseLineProg, "uRes"),
    },
    pulseHead: {
      aScreen: gl.getAttribLocation(pulseHeadProg, "aScreen"),
      aColor: gl.getAttribLocation(pulseHeadProg, "aColor"),
      aAlpha: gl.getAttribLocation(pulseHeadProg, "aAlpha"),
      uRes: gl.getUniformLocation(pulseHeadProg, "uRes"),
      uDpr: gl.getUniformLocation(pulseHeadProg, "uDpr"),
      uMaxPointSize: gl.getUniformLocation(pulseHeadProg, "uMaxPointSize"),
      uPulse: gl.getUniformLocation(pulseHeadProg, "uPulse"),
    },
  };

  const bindAttr = (attr: number, buf: WebGLBuffer | null, size: number) => {
    if (attr < 0 || !buf) return;
    gl.bindBuffer(gl.ARRAY_BUFFER, buf);
    gl.enableVertexAttribArray(attr);
    gl.vertexAttribPointer(attr, size, gl.FLOAT, false, 0, 0);
  };

  const disableAttr = (attr: number) => {
    if (attr >= 0) gl.disableVertexAttribArray(attr);
  };

  gl.disable(gl.DEPTH_TEST);
  gl.enable(gl.BLEND);
  gl.clearColor(0, 0, 0, 0);

  return {
    setTheme(isDark, nextLinkRgb, chatColorsRgb) {
      linkRgb = nextLinkRgb;
      activeColorRgb = isDark ? [1, 1, 1] : [15 / 255, 16 / 255, 17 / 255];
      if (buffers.chatColor && chatCount > 0) {
        gl.bindBuffer(gl.ARRAY_BUFFER, buffers.chatColor);
        gl.bufferSubData(gl.ARRAY_BUFFER, 0, chatColorsRgb);
      }
    },
    setActive(activeMask) {
      if (buffers.chatActive && chatCount > 0) {
        gl.bindBuffer(gl.ARRAY_BUFFER, buffers.chatActive);
        gl.bufferSubData(gl.ARRAY_BUFFER, 0, activeMask);
      }
    },
    setFlare(flareValues) {
      if (buffers.chatFlare && chatCount > 0) {
        gl.bindBuffer(gl.ARRAY_BUFFER, buffers.chatFlare);
        gl.bufferSubData(gl.ARRAY_BUFFER, 0, flareValues);
      }
    },
    render(f) {
      const pw = canvas.width;
      const ph = canvas.height;
      if (pw <= 0 || ph <= 0 || f.width <= 0 || f.height <= 0) return;

      gl.viewport(0, 0, pw, ph);
      gl.clear(gl.COLOR_BUFFER_BIT);
      if (f.isDark) {
        gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      } else {
        gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
      }

      const introDoneF = f.introDone ? 1 : 0;
      const isDarkF = f.isDark ? 1 : 0;
      const dimF = f.dimmed ? 1 : 0;

      // 1. Links (single draw call)
      if (linkVertCount > 0) {
        gl.useProgram(linkProg);
        bindAttr(loc.link.aPos, buffers.linkPos, 3);
        bindAttr(loc.link.aFrom, buffers.linkFrom, 3);
        bindAttr(loc.link.aDelay, buffers.linkDelay, 1);
        gl.uniform2f(loc.link.uRes, f.width, f.height);
        gl.uniform2f(loc.link.uCenter, f.cx, f.cy);
        gl.uniform1f(loc.link.uScale, f.scale);
        gl.uniform1f(loc.link.uCosY, f.cosY);
        gl.uniform1f(loc.link.uSinY, f.sinY);
        gl.uniform1f(loc.link.uCosP, f.cosP);
        gl.uniform1f(loc.link.uSinP, f.sinP);
        gl.uniform1f(loc.link.uIntroT, f.introT);
        gl.uniform1f(loc.link.uIntroDone, introDoneF);
        gl.uniform1f(loc.link.uIsDark, isDarkF);
        gl.uniform1f(loc.link.uDim, dimF);
        gl.uniform1f(loc.link.uPulse, f.pulseBoost);
        gl.uniform1f(loc.link.uBass, f.bass);
        gl.uniform1f(loc.link.uMid, f.mid);
        gl.uniform1f(loc.link.uHigh, f.high);
        gl.uniform1f(loc.link.uMidPhase, f.midPhase);
        gl.uniform1f(loc.link.uWave1Pos, f.wave1Pos);
        gl.uniform1f(loc.link.uWave1Amp, f.wave1Amp);
        gl.uniform1f(loc.link.uWave2Pos, f.wave2Pos);
        gl.uniform1f(loc.link.uWave2Amp, f.wave2Amp);
        gl.uniform3f(loc.link.uColor, linkRgb[0], linkRgb[1], linkRgb[2]);
        gl.lineWidth(1.0);
        gl.drawArrays(gl.LINES, 0, linkVertCount);
        disableAttr(loc.link.aPos);
        disableAttr(loc.link.aFrom);
        disableAttr(loc.link.aDelay);
      }

      // 2. Tissue dots (single draw call)
      if (tissueCount > 0) {
        gl.useProgram(tissueProg);
        bindAttr(loc.tissue.aPos, buffers.tissuePos, 3);
        bindAttr(loc.tissue.aFrom, buffers.tissueFrom, 3);
        bindAttr(loc.tissue.aDelay, buffers.tissueDelay, 1);
        gl.uniform2f(loc.tissue.uRes, f.width, f.height);
        gl.uniform2f(loc.tissue.uCenter, f.cx, f.cy);
        gl.uniform1f(loc.tissue.uScale, f.scale);
        gl.uniform1f(loc.tissue.uDpr, f.dpr);
        gl.uniform1f(loc.tissue.uCosY, f.cosY);
        gl.uniform1f(loc.tissue.uSinY, f.sinY);
        gl.uniform1f(loc.tissue.uCosP, f.cosP);
        gl.uniform1f(loc.tissue.uSinP, f.sinP);
        gl.uniform1f(loc.tissue.uIntroT, f.introT);
        gl.uniform1f(loc.tissue.uIntroDone, introDoneF);
        gl.uniform3f(loc.tissue.uColor, linkRgb[0], linkRgb[1], linkRgb[2]);
        gl.uniform1f(loc.tissue.uMaxPointSize, maxPointSize);
        gl.uniform1f(loc.tissue.uPulse, f.pulseBoost);
        gl.uniform1f(loc.tissue.uBass, f.bass);
        gl.uniform1f(loc.tissue.uMid, f.mid);
        gl.uniform1f(loc.tissue.uHigh, f.high);
        gl.uniform1f(loc.tissue.uMidPhase, f.midPhase);
        gl.uniform1f(loc.tissue.uWave1Pos, f.wave1Pos);
        gl.uniform1f(loc.tissue.uWave1Amp, f.wave1Amp);
        gl.uniform1f(loc.tissue.uWave2Pos, f.wave2Pos);
        gl.uniform1f(loc.tissue.uWave2Amp, f.wave2Amp);
        gl.drawArrays(gl.POINTS, 0, tissueCount);
        disableAttr(loc.tissue.aPos);
        disableAttr(loc.tissue.aFrom);
        disableAttr(loc.tissue.aDelay);
      }

      // 3. Pulses (lines + glow heads = 2 tiny draw calls)
      if (f.showPulses && f.pulseLineCount > 0 && buffers.pulseLine && buffers.pulseHead) {
        const stride = 6 * 4;
        gl.useProgram(pulseLineProg);
        gl.bindBuffer(gl.ARRAY_BUFFER, buffers.pulseLine);
        gl.bufferSubData(gl.ARRAY_BUFFER, 0, f.pulseLineVerts.subarray(0, f.pulseLineCount * 6));
        if (loc.pulseLine.aScreen >= 0) {
          gl.enableVertexAttribArray(loc.pulseLine.aScreen);
          gl.vertexAttribPointer(loc.pulseLine.aScreen, 2, gl.FLOAT, false, stride, 0);
        }
        if (loc.pulseLine.aColor >= 0) {
          gl.enableVertexAttribArray(loc.pulseLine.aColor);
          gl.vertexAttribPointer(loc.pulseLine.aColor, 3, gl.FLOAT, false, stride, 8);
        }
        if (loc.pulseLine.aAlpha >= 0) {
          gl.enableVertexAttribArray(loc.pulseLine.aAlpha);
          gl.vertexAttribPointer(loc.pulseLine.aAlpha, 1, gl.FLOAT, false, stride, 20);
        }
        gl.uniform2f(loc.pulseLine.uRes, f.width, f.height);
        gl.drawArrays(gl.LINES, 0, f.pulseLineCount);
        disableAttr(loc.pulseLine.aScreen);
        disableAttr(loc.pulseLine.aColor);
        disableAttr(loc.pulseLine.aAlpha);

        gl.useProgram(pulseHeadProg);
        gl.bindBuffer(gl.ARRAY_BUFFER, buffers.pulseHead);
        gl.bufferSubData(gl.ARRAY_BUFFER, 0, f.pulseHeadVerts.subarray(0, f.pulseHeadCount * 6));
        if (loc.pulseHead.aScreen >= 0) {
          gl.enableVertexAttribArray(loc.pulseHead.aScreen);
          gl.vertexAttribPointer(loc.pulseHead.aScreen, 2, gl.FLOAT, false, stride, 0);
        }
        if (loc.pulseHead.aColor >= 0) {
          gl.enableVertexAttribArray(loc.pulseHead.aColor);
          gl.vertexAttribPointer(loc.pulseHead.aColor, 3, gl.FLOAT, false, stride, 8);
        }
        if (loc.pulseHead.aAlpha >= 0) {
          gl.enableVertexAttribArray(loc.pulseHead.aAlpha);
          gl.vertexAttribPointer(loc.pulseHead.aAlpha, 1, gl.FLOAT, false, stride, 20);
        }
        gl.uniform2f(loc.pulseHead.uRes, f.width, f.height);
        gl.uniform1f(loc.pulseHead.uDpr, f.dpr);
        gl.uniform1f(loc.pulseHead.uMaxPointSize, maxPointSize);
        gl.uniform1f(loc.pulseHead.uPulse, f.pulseBoost);
        gl.drawArrays(gl.POINTS, 0, f.pulseHeadCount);
        disableAttr(loc.pulseHead.aScreen);
        disableAttr(loc.pulseHead.aColor);
        disableAttr(loc.pulseHead.aAlpha);
      }

      // 4. Chat nodes: radial glow halo + crisp core disc in ONE draw call
      if (chatCount > 0) {
        gl.useProgram(chatProg);
        bindAttr(loc.chat.aPos, buffers.chatPos, 3);
        bindAttr(loc.chat.aFrom, buffers.chatFrom, 3);
        bindAttr(loc.chat.aDelay, buffers.chatDelay, 1);
        bindAttr(loc.chat.aBaseRadius, buffers.chatRadius, 1);
        bindAttr(loc.chat.aColor, buffers.chatColor, 3);
        bindAttr(loc.chat.aFlare, buffers.chatFlare, 1);
        bindAttr(loc.chat.aActive, buffers.chatActive, 1);
        gl.uniform2f(loc.chat.uRes, f.width, f.height);
        gl.uniform2f(loc.chat.uCenter, f.cx, f.cy);
        gl.uniform1f(loc.chat.uScale, f.scale);
        gl.uniform1f(loc.chat.uDpr, f.dpr);
        gl.uniform1f(loc.chat.uCosY, f.cosY);
        gl.uniform1f(loc.chat.uSinY, f.sinY);
        gl.uniform1f(loc.chat.uCosP, f.cosP);
        gl.uniform1f(loc.chat.uSinP, f.sinP);
        gl.uniform1f(loc.chat.uIntroT, f.introT);
        gl.uniform1f(loc.chat.uIntroDone, introDoneF);
        gl.uniform1f(loc.chat.uIsDark, isDarkF);
        gl.uniform1f(loc.chat.uDim, dimF);
        gl.uniform3f(loc.chat.uActiveColor, activeColorRgb[0], activeColorRgb[1], activeColorRgb[2]);
        gl.uniform1f(loc.chat.uMaxPointSize, maxPointSize);
        gl.uniform1f(loc.chat.uPulse, f.pulseBoost);
        gl.uniform1f(loc.chat.uBass, f.bass);
        gl.uniform1f(loc.chat.uMid, f.mid);
        gl.uniform1f(loc.chat.uHigh, f.high);
        gl.uniform1f(loc.chat.uMidPhase, f.midPhase);
        gl.uniform1f(loc.chat.uWave1Pos, f.wave1Pos);
        gl.uniform1f(loc.chat.uWave1Amp, f.wave1Amp);
        gl.uniform1f(loc.chat.uWave2Pos, f.wave2Pos);
        gl.uniform1f(loc.chat.uWave2Amp, f.wave2Amp);
        gl.drawArrays(gl.POINTS, 0, chatCount);
        disableAttr(loc.chat.aPos);
        disableAttr(loc.chat.aFrom);
        disableAttr(loc.chat.aDelay);
        disableAttr(loc.chat.aBaseRadius);
        disableAttr(loc.chat.aColor);
        disableAttr(loc.chat.aFlare);
        disableAttr(loc.chat.aActive);
      }
    },
    dispose() {
      Object.values(buffers).forEach((b) => {
        if (b) gl.deleteBuffer(b);
      });
      gl.deleteProgram(linkProg);
      gl.deleteProgram(tissueProg);
      gl.deleteProgram(chatProg);
      gl.deleteProgram(pulseLineProg);
      gl.deleteProgram(pulseHeadProg);
    },
  };
}
