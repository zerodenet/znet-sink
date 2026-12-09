import type { ConnectionDogStyle } from './state.svelte';

export interface Point2D {
  x: number;
  y: number;
}

export type CubicSegment = readonly [Point2D, Point2D, Point2D, Point2D];

export interface SkinnedLegPaths {
  fill: string;
  stroke: string;
  crease: string;
  toe: string;
  maxY: number;
}

export interface DogStrideFrame {
  legs: {
    ff: SkinnedLegPaths;
    bf: SkinnedLegPaths;
    fh: SkinnedLegPaths;
    bh: SkinnedLegPaths;
  };
  bodyTransform: string;
  headTransform: string;
  earTransform: string;
  tailTransform: string;
  shadowRx: string;
  shadowOpacity: string;
}

export type CrabWalkPose = 'idle' | 'walk1' | 'walk2';

export interface CrabFrameState {
  pose: CrabWalkPose;
  hasCup: boolean;
}

export type StageAnimationPhase = 'outbound' | 'waiting' | 'returning';

export interface StageAnimationFrame {
  phase: StageAnimationPhase;
  dashOffset: string;
  showDog: boolean;
  opacity: number;
  hasMeat: boolean;
  actorTransform: string;
  facing: 1 | -1;
  slopeDir: number;
  stride: DogStrideFrame | null;
  crab: CrabFrameState | null;
  stationGlows: number[];
  /** Current gait phase (radians) driving dog leg articulation and crab walk pose cycling. */
  gaitPhaseRad: number;
  /** True when the current leg ('outbound' or 'returning') reached progress >= 1. Never true in 'waiting'. */
  phaseDone: boolean;
  /** True only when the current outbound -> return cycle has finished ('returning' reached progress >= 1). */
  done: boolean;
}

interface Normal2D {
  x: number;
  y: number;
  tx: number;
  ty: number;
  len: number;
}

type JoinResult =
  | { outer: true; p1: Point2D; ctrl: Point2D; p2: Point2D }
  | { outer: false; mid: Point2D };

type PlushJoinResult =
  | { outer: true; p1: Point2D; ctrl: Point2D; p2: Point2D }
  | { outer: false; p1: Point2D; ctrl: Point2D; p2: Point2D; mid: Point2D };

const DEG2RAD = Math.PI / 180;

function clamp(v: number, lo: number, hi: number): number {
  return Math.max(lo, Math.min(hi, v));
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t;
}

function f(n: number): string {
  return n.toFixed(2);
}

// Gait keyframe tables (verbatim from accepted connections-dog-braid-joints-xhigh preview):
// u=0 touch-down/reach, 0.25 mid-stance/support, 0.50 push-off, 0.75 mid-swing/folded lift
// Front leg: [a1 (shoulder), elbowBend (>0 forward), wristFlex (>0 bends paw backward), pawTilt]
const FRONT_FLAT: readonly (readonly [number, number, number, number])[] = [
  [18, 22, 10, -8],
  [-16, 28, 8, 0],
  [-38, 28, 36, 30],
  [14, 50, 72, 46],
];

const FRONT_UP: readonly (readonly [number, number, number, number])[] = [
  [28, 36, 24, -6],
  [-18, 46, 14, 0],
  [-44, 34, 40, 34],
  [22, 56, 78, 52],
];

const FRONT_DOWN: readonly (readonly [number, number, number, number])[] = [
  [30, 22, 10, -4],
  [-16, 48, 16, 0],
  [-28, 36, 44, 26],
  [18, 50, 68, 44],
];

// Hind leg: [a1 (thigh), kneeBend (>0 backward), hockBend (>0 forward), pawTilt]
const HIND_FLAT: readonly (readonly [number, number, number, number])[] = [
  [42, 82, 58, -6],
  [18, 66, 48, 0],
  [-24, 34, 28, 34],
  [48, 92, 76, 24],
];

const HIND_UP: readonly (readonly [number, number, number, number])[] = [
  [50, 92, 66, -6],
  [22, 80, 62, 0],
  [-32, 28, 24, 38],
  [54, 98, 80, 24],
];

const HIND_DOWN: readonly (readonly [number, number, number, number])[] = [
  [50, 92, 66, -6],
  [32, 88, 66, 0],
  [0, 64, 52, 20],
  [52, 96, 78, 22],
];

// Leg-fixed canine gait keyframes for third connection animation dog ('brown'),
// verbatim from finalized leg-fix/third-dog-letter.html:
const BROWN_FRONT_FLAT: readonly (readonly [number, number, number, number])[] = [
  [2, 28, 6, -5],
  [-22, 26, 4, 0],
  [-44, 22, 24, 22],
  [0, 44, 46, 30],
];

const BROWN_FRONT_UP: readonly (readonly [number, number, number, number])[] = [
  [6, 28, 8, -4],
  [-20, 30, 6, 0],
  [-46, 22, 26, 24],
  [4, 46, 48, 32],
];

const BROWN_FRONT_DOWN: readonly (readonly [number, number, number, number])[] = [
  [4, 24, 4, -2],
  [-18, 30, 6, 0],
  [-36, 24, 24, 18],
  [-2, 42, 42, 28],
];

const BROWN_HIND_FLAT: readonly (readonly [number, number, number, number])[] = [
  [28, 44, 28, -4],
  [8, 38, 30, 0],
  [-24, 22, 20, 20],
  [34, 54, 32, 18],
];

const BROWN_HIND_UP: readonly (readonly [number, number, number, number])[] = [
  [32, 48, 30, -4],
  [12, 44, 32, 0],
  [-26, 22, 20, 22],
  [36, 54, 32, 18],
];

const BROWN_HIND_DOWN: readonly (readonly [number, number, number, number])[] = [
  [28, 48, 30, -2],
  [14, 44, 32, 0],
  [-10, 32, 24, 14],
  [32, 54, 34, 16],
];

export function evalCubic(seg: CubicSegment, u: number): { x: number; y: number; deg: number } {
  const [p0, p1, p2, p3] = seg;
  const mu = 1 - u;
  const x =
    mu * mu * mu * p0.x + 3 * mu * mu * u * p1.x + 3 * mu * u * u * p2.x + u * u * u * p3.x;
  const y =
    mu * mu * mu * p0.y + 3 * mu * mu * u * p1.y + 3 * mu * u * u * p2.y + u * u * u * p3.y;
  const dx = 3 * mu * mu * (p1.x - p0.x) + 6 * mu * u * (p2.x - p1.x) + 3 * u * u * (p3.x - p2.x);
  const dy = 3 * mu * mu * (p1.y - p0.y) + 6 * mu * u * (p2.y - p1.y) + 3 * u * u * (p3.y - p2.y);
  return { x, y, deg: (Math.atan2(dy, dx) * 180) / Math.PI };
}

export function evalExtended(seg: CubicSegment, s: number): Point2D {
  const extSpan = Math.max(24, Math.abs(seg[3].x - seg[0].x));
  if (s <= 0) {
    const p0 = seg[0];
    return { x: p0.x + s * extSpan, y: p0.y };
  }
  if (s >= 1) {
    const p3 = seg[3];
    return { x: p3.x + (s - 1) * extSpan, y: p3.y };
  }
  const p = evalCubic(seg, s);
  return { x: p.x, y: p.y };
}

/**
 * Two-point wheelbase terrain sampling so front & hind paws track the sloped wire accurately.
 */
export function sampleSeg(
  seg: CubicSegment,
  s: number,
  facing: 1 | -1,
): { x: number; y: number; deg: number; slopeDir: number } {
  const segLen = Math.max(20, Math.hypot(seg[3].x - seg[0].x, seg[3].y - seg[0].y));
  const halfBase = clamp(6.1 / segLen, 0.08, 0.22);
  const pLeft = evalExtended(seg, s - halfBase);
  const pRight = evalExtended(seg, s + halfBase);
  const pMid = evalExtended(seg, s);
  const chordDeg = (Math.atan2(pRight.y - pLeft.y, pRight.x - pLeft.x) * 180) / Math.PI;
  const x = pMid.x;
  const y = pMid.y * 0.6 + (pLeft.y + pRight.y) * 0.5 * 0.4;
  const actorDeg = clamp(chordDeg * 0.92, -33, 33);
  const slopeDir = -chordDeg * facing;
  return { x, y, deg: actorDeg, slopeDir };
}

function sampleCycle(
  keys: readonly (readonly [number, number, number, number])[],
  uRaw: number,
): [number, number, number, number] {
  const u = ((uRaw % 1) + 1) % 1;
  const n = keys.length;
  const scaled = u * n;
  const i1 = Math.floor(scaled) % n;
  const t = scaled - Math.floor(scaled);
  const i0 = (i1 + n - 1) % n;
  const i2 = (i1 + 1) % n;
  const i3 = (i1 + 2) % n;
  const t2 = t * t;
  const t3 = t2 * t;
  const out: [number, number, number, number] = [0, 0, 0, 0];
  for (let k = 0; k < 4; k += 1) {
    const v0 = keys[i0][k];
    const v1 = keys[i1][k];
    const v2 = keys[i2][k];
    const v3 = keys[i3][k];
    out[k] =
      0.5 *
      (2 * v1 +
        (-v0 + v2) * t +
        (2 * v0 - 5 * v1 + 4 * v2 - v3) * t2 +
        (-v0 + 3 * v1 - 3 * v2 + v3) * t3);
  }
  return out;
}

function blendPose(
  flatKeys: readonly (readonly [number, number, number, number])[],
  upKeys: readonly (readonly [number, number, number, number])[],
  downKeys: readonly (readonly [number, number, number, number])[],
  slopeNorm: number,
  u: number,
): [number, number, number, number] {
  const pFlat = sampleCycle(flatKeys, u);
  if (slopeNorm >= 0) {
    const pUp = sampleCycle(upKeys, u);
    return [
      lerp(pFlat[0], pUp[0], slopeNorm),
      lerp(pFlat[1], pUp[1], slopeNorm),
      lerp(pFlat[2], pUp[2], slopeNorm),
      lerp(pFlat[3], pUp[3], slopeNorm),
    ];
  }
  const pDown = sampleCycle(downKeys, u);
  return [
    lerp(pFlat[0], pDown[0], -slopeNorm),
    lerp(pFlat[1], pDown[1], -slopeNorm),
    lerp(pFlat[2], pDown[2], -slopeNorm),
    lerp(pFlat[3], pDown[3], -slopeNorm),
  ];
}

function segNormal(a: Point2D, b: Point2D): Normal2D {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const len = Math.hypot(dx, dy) || 1;
  return { x: dy / len, y: -dx / len, tx: dx / len, ty: dy / len, len };
}

function offsetPoint(p: Point2D, n: Point2D, dist: number): Point2D {
  return { x: p.x + n.x * dist, y: p.y + n.y * dist };
}

function joinOffset(p: Point2D, n1: Normal2D, n2: Normal2D, r: number, sideSign: 1 | -1): JoinResult {
  const a = { x: n1.x * sideSign, y: n1.y * sideSign };
  const b = { x: n2.x * sideSign, y: n2.y * sideSign };
  const p1 = offsetPoint(p, a, r);
  const p2 = offsetPoint(p, b, r);
  const cross = n1.tx * n2.ty - n1.ty * n2.tx;
  const isOuter = cross * sideSign > 0;
  const bx = a.x + b.x;
  const by = a.y + b.y;
  const blen = Math.hypot(bx, by) || 1;
  const bis = { x: bx / blen, y: by / blen };
  const dot = clamp(bis.x * a.x + bis.y * a.y, 0.45, 1.0);
  if (isOuter) {
    const miter = clamp(r / dot, r, r * 1.38);
    return {
      outer: true,
      p1,
      ctrl: offsetPoint(p, bis, miter),
      p2,
    };
  }
  const innerDist = clamp(r / Math.max(0.7, dot), r * 0.85, r * 1.15);
  return {
    outer: false,
    mid: offsetPoint(p, bis, innerDist),
  };
}

function skinLeg(
  P0: Point2D,
  P1: Point2D,
  P2: Point2D,
  P3: Point2D,
  widths: readonly [number, number, number, number, number, number, number, number],
  pawTiltDeg: number,
  isHind: boolean,
): SkinnedLegPaths {
  const n01 = segNormal(P0, P1);
  const n12 = segNormal(P1, P2);
  const n23 = segNormal(P2, P3);

  const f0 = offsetPoint(P0, n01, widths[0]);
  const b0 = offsetPoint(P0, n01, -widths[1]);

  const jf1 = joinOffset(P1, n01, n12, widths[2], 1);
  const jb1 = joinOffset(P1, n01, n12, widths[3], -1);

  const jf2 = joinOffset(P2, n12, n23, widths[4], 1);
  const jb2 = joinOffset(P2, n12, n23, widths[5], -1);

  const f3 = offsetPoint(P3, n23, widths[6]);
  const b3 = offsetPoint(P3, n23, -widths[7]);

  const pRad = pawTiltDeg * DEG2RAD;
  const ux = Math.cos(pRad);
  const uy = Math.sin(pRad);
  const vx = -uy;
  const vy = ux;
  const pawPt = (lx: number, ly: number): Point2D => ({
    x: P3.x + lx * ux + ly * vx,
    y: P3.y + lx * uy + ly * vy,
  });

  const pawToeTop = pawPt(2.85, -0.45);
  const pawToeFront = pawPt(4.05, 0.5);
  const pawSoleFront = pawPt(3.6, 1.65);
  const pawSoleMid = pawPt(1.05, 1.74);
  const pawSoleBack = pawPt(-0.85, 1.66);
  const pawHeel = pawPt(-1.6, 1.48);
  const pawHeelBack = pawPt(-1.9, 0.35);

  const f1Anchor = jf1.outer ? jf1.p1 : jf1.mid;
  const b1Anchor = jb1.outer ? jb1.p1 : jb1.mid;
  const fStart = { x: lerp(f0.x, f1Anchor.x, 0.34), y: lerp(f0.y, f1Anchor.y, 0.34) };
  const bEnd = { x: lerp(b0.x, b1Anchor.x, 0.34), y: lerp(b0.y, b1Anchor.y, 0.34) };

  let dFrontBody = '';
  if (jf1.outer) {
    dFrontBody += ` L ${f(jf1.p1.x)} ${f(jf1.p1.y)} Q ${f(jf1.ctrl.x)} ${f(jf1.ctrl.y)}, ${f(jf1.p2.x)} ${f(jf1.p2.y)}`;
  } else {
    dFrontBody += ` L ${f(jf1.mid.x)} ${f(jf1.mid.y)}`;
  }
  if (jf2.outer) {
    dFrontBody += ` L ${f(jf2.p1.x)} ${f(jf2.p1.y)} Q ${f(jf2.ctrl.x)} ${f(jf2.ctrl.y)}, ${f(jf2.p2.x)} ${f(jf2.p2.y)}`;
  } else {
    dFrontBody += ` L ${f(jf2.mid.x)} ${f(jf2.mid.y)}`;
  }
  dFrontBody += ` L ${f(f3.x)} ${f(f3.y)}`;

  const dPaw = ` C ${f(pawToeTop.x)} ${f(pawToeTop.y)}, ${f(pawToeFront.x)} ${f(pawToeFront.y)}, ${f(pawSoleFront.x)} ${f(pawSoleFront.y)} C ${f(pawSoleMid.x)} ${f(pawSoleMid.y)}, ${f(pawSoleBack.x)} ${f(pawSoleBack.y)}, ${f(pawHeel.x)} ${f(pawHeel.y)} C ${f(pawHeelBack.x)} ${f(pawHeelBack.y)}, ${f(b3.x)} ${f(b3.y + 0.25)}, ${f(b3.x)} ${f(b3.y)}`;

  let dBackBody = '';
  if (jb2.outer) {
    dBackBody += ` L ${f(jb2.p2.x)} ${f(jb2.p2.y)} Q ${f(jb2.ctrl.x)} ${f(jb2.ctrl.y)}, ${f(jb2.p1.x)} ${f(jb2.p1.y)}`;
  } else {
    dBackBody += ` L ${f(jb2.mid.x)} ${f(jb2.mid.y)}`;
  }
  if (jb1.outer) {
    dBackBody += ` L ${f(jb1.p2.x)} ${f(jb1.p2.y)} Q ${f(jb1.ctrl.x)} ${f(jb1.ctrl.y)}, ${f(jb1.p1.x)} ${f(jb1.p1.y)}`;
  } else {
    dBackBody += ` L ${f(jb1.mid.x)} ${f(jb1.mid.y)}`;
  }

  const fill = `M ${f(f0.x)} ${f(f0.y)}${dFrontBody}${dPaw}${dBackBody} L ${f(b0.x)} ${f(b0.y)} Z`;
  const stroke = `M ${f(fStart.x)} ${f(fStart.y)}${dFrontBody}${dPaw}${dBackBody} L ${f(bEnd.x)} ${f(bEnd.y)}`;

  const c1 = isHind ? jb1 : jf1;
  const c2 = isHind ? jf2 : jb2;
  let crease = '';
  if (!c1.outer) {
    const m = c1.mid;
    const inDir = { x: (P1.x - m.x) * 0.42, y: (P1.y - m.y) * 0.42 };
    crease += `M ${f(m.x)} ${f(m.y)} L ${f(m.x + inDir.x)} ${f(m.y + inDir.y)}`;
  }
  if (!c2.outer) {
    const m = c2.mid;
    const inDir = { x: (P2.x - m.x) * 0.36, y: (P2.y - m.y) * 0.36 };
    crease += ` M ${f(m.x)} ${f(m.y)} L ${f(m.x + inDir.x)} ${f(m.y + inDir.y)}`;
  }

  const toeA = pawPt(2.35, 0.55);
  const toeB = pawPt(2.55, 1.5);
  const toe = `M ${f(toeA.x)} ${f(toeA.y)} L ${f(toeB.x)} ${f(toeB.y)}`;

  return {
    fill,
    stroke,
    crease: crease.trim(),
    toe,
    maxY: Math.max(pawSoleFront.y, pawHeel.y),
  };
}

function solveFrontLeg(
  P0: Point2D,
  pose: readonly [number, number, number, number],
  isFar: boolean,
): SkinnedLegPaths {
  const [a1Deg, elbowBend, wristFlex, pawTilt] = pose;
  const a1 = a1Deg * DEG2RAD;
  const a2 = (a1Deg + elbowBend) * DEG2RAD;
  const a3 = (a1Deg + elbowBend - wristFlex) * DEG2RAD;

  const L1 = isFar ? 6.3 : 6.6;
  const L2 = isFar ? 7.1 : 7.4;
  const L3 = isFar ? 2.5 : 2.6;

  const P1 = { x: P0.x + L1 * Math.sin(a1), y: P0.y + L1 * Math.cos(a1) };
  const P2 = { x: P1.x + L2 * Math.sin(a2), y: P1.y + L2 * Math.cos(a2) };
  const P3 = { x: P2.x + L3 * Math.sin(a3), y: P2.y + L3 * Math.cos(a3) };

  const w: readonly [number, number, number, number, number, number, number, number] = isFar
    ? [2.25, 2.35, 1.62, 1.82, 1.38, 1.42, 1.32, 1.36]
    : [2.45, 2.55, 1.74, 1.98, 1.48, 1.54, 1.42, 1.46];
  return skinLeg(P0, P1, P2, P3, w, pawTilt, false);
}

function solveHindLeg(
  P0: Point2D,
  pose: readonly [number, number, number, number],
  isFar: boolean,
): SkinnedLegPaths {
  const [a1Deg, kneeBend, hockBend, pawTilt] = pose;
  const a1 = a1Deg * DEG2RAD;
  const a2 = (a1Deg - kneeBend) * DEG2RAD;
  const a3 = (a1Deg - kneeBend + hockBend) * DEG2RAD;

  const L1 = isFar ? 6.3 : 6.6;
  const L2 = isFar ? 6.5 : 6.8;
  const L3 = isFar ? 5.1 : 5.3;

  const P1 = { x: P0.x + L1 * Math.sin(a1), y: P0.y + L1 * Math.cos(a1) };
  const P2 = { x: P1.x + L2 * Math.sin(a2), y: P1.y + L2 * Math.cos(a2) };
  const P3 = { x: P2.x + L3 * Math.sin(a3), y: P2.y + L3 * Math.cos(a3) };

  const w: readonly [number, number, number, number, number, number, number, number] = isFar
    ? [2.65, 3.05, 1.98, 1.88, 1.36, 1.62, 1.28, 1.34]
    : [2.95, 3.35, 2.15, 2.02, 1.46, 1.76, 1.38, 1.42];
  return skinLeg(P0, P1, P2, P3, w, pawTilt, true);
}

// Softly rounded plush joint transition for third dog ('brown')
function joinOffsetBrown(
  p: Point2D,
  n1: Normal2D,
  n2: Normal2D,
  r: number,
  sideSign: 1 | -1,
): PlushJoinResult {
  const a = { x: n1.x * sideSign, y: n1.y * sideSign };
  const b = { x: n2.x * sideSign, y: n2.y * sideSign };
  const p1Base = offsetPoint(p, a, r);
  const p2Base = offsetPoint(p, b, r);
  const cross = n1.tx * n2.ty - n1.ty * n2.tx;
  const isOuter = cross * sideSign > 0;
  const bx = a.x + b.x;
  const by = a.y + b.y;
  const blen = Math.hypot(bx, by) || 1;
  const bis = { x: bx / blen, y: by / blen };
  const dot = clamp(bis.x * a.x + bis.y * a.y, 0.55, 1.0);
  if (isOuter) {
    const pull1 = Math.min(n1.len * 0.22, r * 0.55);
    const pull2 = Math.min(n2.len * 0.22, r * 0.55);
    const p1 = { x: p1Base.x - n1.tx * pull1, y: p1Base.y - n1.ty * pull1 };
    const p2 = { x: p2Base.x + n2.tx * pull2, y: p2Base.y + n2.ty * pull2 };
    const miter = clamp(r / dot, r, r * 1.12);
    return { outer: true, p1, ctrl: offsetPoint(p, bis, miter), p2 };
  }
  const pull1 = Math.min(n1.len * 0.16, r * 0.32);
  const pull2 = Math.min(n2.len * 0.16, r * 0.32);
  const innerDist = clamp(r / Math.max(0.76, dot), r * 0.9, r * 1.1);
  const mid = offsetPoint(p, bis, innerDist);
  const p1 = { x: p1Base.x - n1.tx * pull1, y: p1Base.y - n1.ty * pull1 };
  const p2 = { x: p2Base.x + n2.tx * pull2, y: p2Base.y + n2.ty * pull2 };
  return { outer: false, p1, ctrl: mid, p2, mid };
}

function skinLegBrown(
  P0: Point2D,
  P1: Point2D,
  P2: Point2D,
  P3: Point2D,
  widths: readonly [number, number, number, number, number, number, number, number],
  pawTiltDeg: number,
  isHind: boolean,
  isFar: boolean,
): SkinnedLegPaths {
  const n01 = segNormal(P0, P1);
  const n12 = segNormal(P1, P2);
  const n23 = segNormal(P2, P3);

  const f0 = offsetPoint(P0, n01, widths[0]);
  const b0 = offsetPoint(P0, n01, -widths[1]);
  const jf1 = joinOffsetBrown(P1, n01, n12, widths[2], 1);
  const jb1 = joinOffsetBrown(P1, n01, n12, widths[3], -1);
  const jf2 = joinOffsetBrown(P2, n12, n23, widths[4], 1);
  const jb2 = joinOffsetBrown(P2, n12, n23, widths[5], -1);
  const f3 = offsetPoint(P3, n23, widths[6]);
  const b3 = offsetPoint(P3, n23, -widths[7]);

  const pRad = pawTiltDeg * DEG2RAD;
  const ux = Math.cos(pRad);
  const uy = Math.sin(pRad);
  const vx = -uy;
  const vy = ux;
  const pawPt = (lx: number, ly: number): Point2D => ({
    x: P3.x + lx * ux + ly * vx,
    y: P3.y + lx * uy + ly * vy,
  });

  const pawScale = isFar ? 0.94 : 1.0;
  const pawToeTop = pawPt(3.25 * pawScale, -0.52 * pawScale);
  const pawToeFront = pawPt(4.55 * pawScale, 0.55 * pawScale);
  const pawSoleFront = pawPt(3.98 * pawScale, 1.98 * pawScale);
  const pawSoleMid = pawPt(1.05 * pawScale, 2.12 * pawScale);
  const pawSoleBack = pawPt(-1.15 * pawScale, 2.02 * pawScale);
  const pawHeel = pawPt(-2.05 * pawScale, 1.72 * pawScale);
  const pawHeelBack = pawPt(-2.32 * pawScale, 0.42 * pawScale);

  const fStartT = isFar ? 0.25 : isHind ? 0.46 : 0.44;
  const bEndT = isFar ? 0.25 : isHind ? 0.36 : 0.46;
  const fStart = { x: lerp(f0.x, jf1.p1.x, fStartT), y: lerp(f0.y, jf1.p1.y, fStartT) };
  const bEnd = { x: lerp(b0.x, jb1.p1.x, bEndT), y: lerp(b0.y, jb1.p1.y, bEndT) };

  const dFrontBody =
    ` L ${f(jf1.p1.x)} ${f(jf1.p1.y)} Q ${f(jf1.ctrl.x)} ${f(jf1.ctrl.y)}, ${f(jf1.p2.x)} ${f(jf1.p2.y)}` +
    ` L ${f(jf2.p1.x)} ${f(jf2.p1.y)} Q ${f(jf2.ctrl.x)} ${f(jf2.ctrl.y)}, ${f(jf2.p2.x)} ${f(jf2.p2.y)}` +
    ` L ${f(f3.x)} ${f(f3.y)}`;

  const dPaw =
    ` C ${f(pawToeTop.x)} ${f(pawToeTop.y)}, ${f(pawToeFront.x)} ${f(pawToeFront.y)}, ${f(pawSoleFront.x)} ${f(pawSoleFront.y)}` +
    ` C ${f(pawSoleMid.x)} ${f(pawSoleMid.y)}, ${f(pawSoleBack.x)} ${f(pawSoleBack.y)}, ${f(pawHeel.x)} ${f(pawHeel.y)}` +
    ` C ${f(pawHeelBack.x)} ${f(pawHeelBack.y)}, ${f(b3.x)} ${f(b3.y + 0.3)}, ${f(b3.x)} ${f(b3.y)}`;

  const dBackBody =
    ` L ${f(jb2.p2.x)} ${f(jb2.p2.y)} Q ${f(jb2.ctrl.x)} ${f(jb2.ctrl.y)}, ${f(jb2.p1.x)} ${f(jb2.p1.y)}` +
    ` L ${f(jb1.p2.x)} ${f(jb1.p2.y)} Q ${f(jb1.ctrl.x)} ${f(jb1.ctrl.y)}, ${f(jb1.p1.x)} ${f(jb1.p1.y)}`;

  const fill = `M ${f(f0.x)} ${f(f0.y)}${dFrontBody}${dPaw}${dBackBody} L ${f(b0.x)} ${f(b0.y)} Z`;
  const stroke = `M ${f(fStart.x)} ${f(fStart.y)}${dFrontBody}${dPaw}${dBackBody} L ${f(bEnd.x)} ${f(bEnd.y)}`;

  const c1 = isHind ? jb1 : jf1;
  const c2 = isHind ? jf2 : jb2;
  let crease = '';
  if (!c1.outer) {
    const m = c1.mid;
    const inDir = { x: (P1.x - m.x) * 0.34, y: (P1.y - m.y) * 0.34 };
    crease += `M ${f(m.x)} ${f(m.y)} L ${f(m.x + inDir.x)} ${f(m.y + inDir.y)}`;
  }
  if (!c2.outer) {
    const m = c2.mid;
    const inDir = { x: (P2.x - m.x) * 0.3, y: (P2.y - m.y) * 0.3 };
    crease += ` M ${f(m.x)} ${f(m.y)} L ${f(m.x + inDir.x)} ${f(m.y + inDir.y)}`;
  }

  const toeA = pawPt(2.65 * pawScale, 0.72 * pawScale);
  const toeB = pawPt(2.85 * pawScale, 1.82 * pawScale);
  const toe = `M ${f(toeA.x)} ${f(toeA.y)} L ${f(toeB.x)} ${f(toeB.y)}`;

  return {
    fill,
    stroke,
    crease: crease.trim(),
    toe,
    maxY: Math.max(pawSoleFront.y, pawSoleMid.y, pawHeel.y),
  };
}

function solveBrownFrontLeg(
  P0: Point2D,
  pose: readonly [number, number, number, number],
  isFar: boolean,
): SkinnedLegPaths {
  const [a1Deg, elbowBend, wristFlex, pawTilt] = pose;
  const a1 = a1Deg * DEG2RAD;
  const a2 = (a1Deg + elbowBend) * DEG2RAD;
  const a3 = (a1Deg + elbowBend - wristFlex) * DEG2RAD;

  const L1 = isFar ? 5.1 : 5.3;
  const L2 = isFar ? 6.4 : 6.7;
  const L3 = isFar ? 2.7 : 2.8;

  const P1 = { x: P0.x + L1 * Math.sin(a1), y: P0.y + L1 * Math.cos(a1) };
  const P2 = { x: P1.x + L2 * Math.sin(a2), y: P1.y + L2 * Math.cos(a2) };
  const P3 = { x: P2.x + L3 * Math.sin(a3), y: P2.y + L3 * Math.cos(a3) };

  const w: readonly [number, number, number, number, number, number, number, number] = isFar
    ? [2.95, 3.12, 2.16, 2.32, 1.76, 1.82, 1.66, 1.72]
    : [3.3, 3.46, 2.38, 2.58, 1.92, 2.0, 1.82, 1.88];
  return skinLegBrown(P0, P1, P2, P3, w, pawTilt, false, isFar);
}

function solveBrownHindLeg(
  P0: Point2D,
  pose: readonly [number, number, number, number],
  isFar: boolean,
): SkinnedLegPaths {
  const [a1Deg, kneeBend, hockBend, pawTilt] = pose;
  const a1 = a1Deg * DEG2RAD;
  const a2 = (a1Deg - kneeBend) * DEG2RAD;
  const a3 = (a1Deg - kneeBend + hockBend) * DEG2RAD;

  const L1 = isFar ? 5.4 : 5.6;
  const L2 = isFar ? 5.7 : 5.9;
  const L3 = isFar ? 4.3 : 4.5;

  const P1 = { x: P0.x + L1 * Math.sin(a1), y: P0.y + L1 * Math.cos(a1) };
  const P2 = { x: P1.x + L2 * Math.sin(a2), y: P1.y + L2 * Math.cos(a2) };
  const P3 = { x: P2.x + L3 * Math.sin(a3), y: P2.y + L3 * Math.cos(a3) };

  const w: readonly [number, number, number, number, number, number, number, number] = isFar
    ? [3.48, 3.9, 2.5, 2.4, 1.76, 2.0, 1.64, 1.7]
    : [3.86, 4.3, 2.78, 2.64, 1.92, 2.2, 1.8, 1.86];
  return skinLegBrown(P0, P1, P2, P3, w, pawTilt, true, isFar);
}

function computeBrownStrideFrame(phaseRad: number, slopeDirDeg = 0): DogStrideFrame {
  const slopeNorm = clamp(slopeDirDeg / 32, -1, 1);
  const uBase = (((phaseRad / (Math.PI * 2)) % 1) + 1) % 1;

  const uFF = uBase;
  const uBF = (uBase + 0.5) % 1;
  const uFH = (uBase + 0.38) % 1;
  const uBH = (uBase + 0.88) % 1;

  const poseFF = blendPose(BROWN_FRONT_FLAT, BROWN_FRONT_UP, BROWN_FRONT_DOWN, slopeNorm, uFF);
  const poseBF = blendPose(BROWN_FRONT_FLAT, BROWN_FRONT_UP, BROWN_FRONT_DOWN, slopeNorm, uBF);
  const poseFH = blendPose(BROWN_HIND_FLAT, BROWN_HIND_UP, BROWN_HIND_DOWN, slopeNorm, uFH);
  const poseBH = blendPose(BROWN_HIND_FLAT, BROWN_HIND_UP, BROWN_HIND_DOWN, slopeNorm, uBH);

  const ff = solveBrownFrontLeg({ x: 28.6, y: 24.8 }, poseFF, false);
  const bf = solveBrownFrontLeg({ x: 31.2, y: 24.6 }, poseBF, true);
  const fh = solveBrownHindLeg({ x: 14.3, y: 24.1 }, poseFH, false);
  const bh = solveBrownHindLeg({ x: 17.0, y: 23.9 }, poseBH, true);

  const lowestPawY = Math.max(ff.maxY, bf.maxY, fh.maxY, bh.maxY);
  const groundAlign = 41.55 - lowestPawY;
  const bounceWave = -0.78 * Math.sin(2 * phaseRad + 0.35);
  const bounceY = groundAlign * 0.92 + bounceWave * 0.5;

  const pitchDeg = 2.8 * Math.sin(phaseRad) - 1.6 * slopeNorm;
  const headDeg =
    -2.0 * Math.sin(phaseRad - 0.4) + (slopeNorm >= 0 ? 11.0 * slopeNorm : 13.0 * slopeNorm);

  const earWave = Math.sin(2 * phaseRad - 1.05);
  const earAsym = Math.sin(phaseRad - 0.45);
  const earSlopeGrav = 3.0 * slopeNorm;
  const earDeg = 1.0 + 6.5 * earWave + 1.2 * earAsym + earSlopeGrav;
  const earDy = -0.35 * earWave;
  const earScaleY = 1.0 - 0.038 * earWave;

  const tailSlopeLift = slopeNorm >= 0 ? 28.0 * slopeNorm : 8.0 * slopeNorm;
  const tailDeg = 10.5 * Math.sin(2 * phaseRad + 0.35) + tailSlopeLift;

  const shadowScale = clamp(1.0 - 0.1 * Math.max(0, -bounceWave / 1.5), 0.82, 1.05);

  return {
    legs: { ff, bf, fh, bh },
    bodyTransform: `translate(0, ${f(bounceY)}) rotate(${f(pitchDeg)}, 22, 23)`,
    headTransform: `translate(30.2, 20.0) rotate(${f(headDeg)})`,
    earTransform: `translate(2.0, ${f(-12.0 + earDy)}) rotate(${f(earDeg)}) scale(1, ${earScaleY.toFixed(3)})`,
    tailTransform: `translate(12.4, 20.8) rotate(${f(tailDeg)})`,
    shadowRx: (12.0 * shadowScale).toFixed(2),
    shadowOpacity: (0.11 * shadowScale).toFixed(3),
  };
}

export function computeStrideFrame(
  phaseRad: number,
  slopeDirDeg = 0,
  dogStyle: ConnectionDogStyle = 'yellow',
): DogStrideFrame {
  if (dogStyle === 'brown') {
    return computeBrownStrideFrame(phaseRad, slopeDirDeg);
  }
  const slopeNorm = clamp(slopeDirDeg / 32, -1, 1);
  const uBase = (((phaseRad / (Math.PI * 2)) % 1) + 1) % 1;

  const uFF = uBase;
  const uBF = (uBase + 0.44) % 1;
  const uFH = (uBase + 0.62) % 1;
  const uBH = (uBase + 0.16) % 1;

  const poseFF = blendPose(FRONT_FLAT, FRONT_UP, FRONT_DOWN, slopeNorm, uFF);
  const poseBF = blendPose(FRONT_FLAT, FRONT_UP, FRONT_DOWN, slopeNorm, uBF);
  const poseFH = blendPose(HIND_FLAT, HIND_UP, HIND_DOWN, slopeNorm, uFH);
  const poseBH = blendPose(HIND_FLAT, HIND_UP, HIND_DOWN, slopeNorm, uBH);

  const ff = solveFrontLeg({ x: 29.2, y: 25.0 }, poseFF, false);
  const bf = solveFrontLeg({ x: 31.2, y: 24.8 }, poseBF, true);
  const fh = solveHindLeg({ x: 14.4, y: 24.2 }, poseFH, false);
  const bh = solveHindLeg({ x: 17.0, y: 24.0 }, poseBH, true);

  const lowestPawY = Math.max(ff.maxY, bf.maxY, fh.maxY, bh.maxY);
  const groundAlign = 41.5 - lowestPawY;
  const bounceWave = -1.25 * Math.sin(2 * phaseRad + 0.35) - 0.3;
  const bounceY = groundAlign * 0.72 + bounceWave;

  const pitchDeg = 3.2 * Math.sin(phaseRad) - 1.8 * slopeNorm;
  const headDeg =
    -2.2 * Math.sin(phaseRad - 0.4) + (slopeNorm >= 0 ? 11.5 * slopeNorm : 13.5 * slopeNorm);

  const earWave = Math.sin(2 * phaseRad - 1.05);
  const earAsym = Math.sin(phaseRad - 0.45);
  const earSlopeGrav = 3.2 * slopeNorm;
  const earDeg = 1.2 + 7.2 * earWave + 1.4 * earAsym + earSlopeGrav;
  const earDy = -0.35 * earWave;
  const earScaleY = 1.0 - 0.04 * earWave;

  const tailSlopeLift = slopeNorm >= 0 ? 28.0 * slopeNorm : 8.0 * slopeNorm;
  const tailDeg = 10.5 * Math.sin(2 * phaseRad + 0.35) + tailSlopeLift;

  const earX = dogStyle === 'black' ? 2.4 : 2.5;
  const earBaseY = dogStyle === 'black' ? -11.7 : -11.6;

  const shadowScale = clamp(1.0 - 0.12 * Math.max(0, -bounceWave / 1.8), 0.78, 1.05);

  return {
    legs: { ff, bf, fh, bh },
    bodyTransform: `translate(0, ${f(bounceY)}) rotate(${f(pitchDeg)}, 22, 23)`,
    headTransform: `translate(30.2, 20.0) rotate(${f(headDeg)})`,
    earTransform: `translate(${earX}, ${f(earBaseY + earDy)}) rotate(${f(earDeg)}) scale(1, ${earScaleY.toFixed(3)})`,
    tailTransform: `translate(12.4, 20.8) rotate(${f(tailDeg)})`,
    shadowRx: (11.5 * shadowScale).toFixed(2),
    shadowOpacity: (0.1 * shadowScale).toFixed(3),
  };
}

const CRAB_WALK_CYCLE: readonly CrabWalkPose[] = [
  'idle',
  'idle',
  'walk1',
  'walk1',
  'walk1',
  'idle',
  'idle',
  'walk2',
  'walk2',
  'walk2',
];

/**
 * Grounded front-3/4 walking cycle for the teacup hermit crab (zero jumping).
 */
export function computeCrabWalkPose(phaseRad: number): CrabWalkPose {
  const u = (((phaseRad / (Math.PI * 2)) % 1) + 1) % 1;
  const idx = Math.floor(u * CRAB_WALK_CYCLE.length) % CRAB_WALK_CYCLE.length;
  return CRAB_WALK_CYCLE[idx];
}

function computeBrownWaitingStrideFrame(slopeDirDeg = 0): DogStrideFrame {
  const slopeNorm = clamp(slopeDirDeg / 32, -1, 1);
  const poseFront = blendPose(BROWN_FRONT_FLAT, BROWN_FRONT_UP, BROWN_FRONT_DOWN, slopeNorm, 0.25);
  const poseHind = blendPose(BROWN_HIND_FLAT, BROWN_HIND_UP, BROWN_HIND_DOWN, slopeNorm, 0.25);

  const ff = solveBrownFrontLeg({ x: 28.6, y: 24.8 }, poseFront, false);
  const bf = solveBrownFrontLeg({ x: 31.2, y: 24.6 }, poseFront, true);
  const fh = solveBrownHindLeg({ x: 14.3, y: 24.1 }, poseHind, false);
  const bh = solveBrownHindLeg({ x: 17.0, y: 23.9 }, poseHind, true);

  const lowestPawY = Math.max(ff.maxY, bf.maxY, fh.maxY, bh.maxY);
  const groundAlign = 41.55 - lowestPawY;
  const pitchDeg = -1.6 * slopeNorm;
  const headDeg = slopeNorm >= 0 ? 11.0 * slopeNorm : 13.0 * slopeNorm;
  const earDeg = 1.0 + 3.0 * slopeNorm;
  const tailDeg = slopeNorm >= 0 ? 28.0 * slopeNorm : 8.0 * slopeNorm;

  return {
    legs: { ff, bf, fh, bh },
    bodyTransform: `translate(0, ${f(groundAlign)}) rotate(${f(pitchDeg)}, 22, 23)`,
    headTransform: `translate(30.2, 20.0) rotate(${f(headDeg)})`,
    earTransform: `translate(2.0, -12.00) rotate(${f(earDeg)}) scale(1, 1.000)`,
    tailTransform: `translate(12.4, 20.8) rotate(${f(tailDeg)})`,
    shadowRx: '12.00',
    shadowOpacity: '0.110',
  };
}

/**
 * Calm stationary 4-paw standing pose on the wire while waiting at the destination station.
 * Uses each dog's own authored mid-stance (u=0.25) keyframes with zero bounce, walk, or jump.
 */
export function computeWaitingStrideFrame(
  slopeDirDeg = 0,
  dogStyle: ConnectionDogStyle = 'yellow',
): DogStrideFrame {
  if (dogStyle === 'brown') {
    return computeBrownWaitingStrideFrame(slopeDirDeg);
  }
  const slopeNorm = clamp(slopeDirDeg / 32, -1, 1);
  const poseFront = blendPose(FRONT_FLAT, FRONT_UP, FRONT_DOWN, slopeNorm, 0.25);
  const poseHind = blendPose(HIND_FLAT, HIND_UP, HIND_DOWN, slopeNorm, 0.25);

  const ff = solveFrontLeg({ x: 29.2, y: 25.0 }, poseFront, false);
  const bf = solveFrontLeg({ x: 31.2, y: 24.8 }, poseFront, true);
  const fh = solveHindLeg({ x: 14.4, y: 24.2 }, poseHind, false);
  const bh = solveHindLeg({ x: 17.0, y: 24.0 }, poseHind, true);

  const lowestPawY = Math.max(ff.maxY, bf.maxY, fh.maxY, bh.maxY);
  const groundAlign = 41.5 - lowestPawY;
  const pitchDeg = -1.8 * slopeNorm;
  const headDeg = slopeNorm >= 0 ? 11.5 * slopeNorm : 13.5 * slopeNorm;
  const earDeg = 1.2 + 3.2 * slopeNorm;
  const tailDeg = slopeNorm >= 0 ? 28.0 * slopeNorm : 8.0 * slopeNorm;
  const earX = dogStyle === 'black' ? 2.4 : 2.5;
  const earBaseY = dogStyle === 'black' ? -11.7 : -11.6;

  return {
    legs: { ff, bf, fh, bh },
    bodyTransform: `translate(0, ${f(groundAlign)}) rotate(${f(pitchDeg)}, 22, 23)`,
    headTransform: `translate(30.2, 20.0) rotate(${f(headDeg)})`,
    earTransform: `translate(${earX}, ${f(earBaseY)}) rotate(${f(earDeg)}) scale(1, 1.000)`,
    tailTransform: `translate(12.4, 20.8) rotate(${f(tailDeg)})`,
    shadowRx: '11.50',
    shadowOpacity: '0.100',
  };
}

const CRAB_WAIT_HALF_RIGHT_PX = 10.75;
const CRAB_WAIT_CLEARANCE_PX = 0.8;
const DOG_WAIT_BOUND_POINTS: readonly (readonly [number, number])[] = [
  [-15.0, -11.0],
  [-10.0, -9.0],
  [-5.0, 0.0],
  [4.0, 0.0],
  [9.9, -12.5],
  [14.9, -12.8],
];

/**
 * Resolve the parameter s on the final wire segment where the waiting actor stops:
 * right outside the destination station card on the wire end, with feet planted on the wire
 * and the actor body kept clear of the destination card edge (or centered in very tight gaps).
 */
export function resolveWaitSegmentPosition(
  seg: CubicSegment,
  dogStyle: ConnectionDogStyle = 'yellow',
): number {
  const gapLeft = seg[0].x + 1;
  const gapRight = seg[3].x - 1;
  if (gapRight <= gapLeft + 2) {
    return 0.5;
  }
  const gapMid = (gapLeft + gapRight) * 0.5;
  const rightLimit = gapRight - CRAB_WAIT_CLEARANCE_PX;

  if (dogStyle === 'crab') {
    const targetX = Math.max(gapMid, rightLimit - CRAB_WAIT_HALF_RIGHT_PX);
    let lo = 0.2;
    let hi = 0.94;
    for (let i = 0; i < 14; i += 1) {
      const mid = (lo + hi) * 0.5;
      if (evalCubic(seg, mid).x < targetX) {
        lo = mid;
      } else {
        hi = mid;
      }
    }
    return (lo + hi) * 0.5;
  }

  let bestFitS: number | null = null;
  let bestCenterS = 0.5;
  let bestCenterErr = Number.POSITIVE_INFINITY;
  const steps = 40;
  for (let i = 0; i <= steps; i += 1) {
    const s = 0.35 + (0.94 - 0.35) * (i / steps);
    const pos = sampleSeg(seg, s, 1);
    const rad = pos.deg * DEG2RAD;
    const cos = Math.cos(rad);
    const sin = Math.sin(rad);
    let minX = Number.POSITIVE_INFINITY;
    let maxX = Number.NEGATIVE_INFINITY;
    for (const [px, py] of DOG_WAIT_BOUND_POINTS) {
      const rx = pos.x + px * cos - py * sin;
      if (rx < minX) minX = rx;
      if (rx > maxX) maxX = rx;
    }
    const centerErr = Math.abs((minX + maxX) * 0.5 - gapMid);
    if (centerErr < bestCenterErr) {
      bestCenterErr = centerErr;
      bestCenterS = s;
    }
    if (maxX <= rightLimit && minX >= gapLeft) {
      bestFitS = s;
    }
  }

  return bestFitS ?? bestCenterS;
}

function buildStationaryWaitPose(
  lastSeg: CubicSegment,
  dogStyle: ConnectionDogStyle,
): {
  sWait: number;
  actorTransform: string;
  slopeDir: number;
  stride: DogStrideFrame | null;
  crab: CrabFrameState | null;
} {
  const isCrab = dogStyle === 'crab';
  const sWait = resolveWaitSegmentPosition(lastSeg, dogStyle);
  const pos = sampleSeg(lastSeg, sWait, 1);
  const actorTransform = isCrab
    ? `translate(${pos.x.toFixed(2)}, ${pos.y.toFixed(2)}) scale(1, 1)`
    : `translate(${pos.x.toFixed(2)}, ${pos.y.toFixed(2)}) rotate(${pos.deg.toFixed(2)}) scale(1, 1)`;
  return {
    sWait,
    actorTransform,
    slopeDir: pos.slopeDir,
    stride: isCrab ? null : computeWaitingStrideFrame(pos.slopeDir, dogStyle),
    crab: isCrab ? { pose: 'idle', hasCup: false } : null,
  };
}

export const REDUCED_MOTION_LEG_DURATION_MS = 650;
export const STAGE_BASE_SEGMENT_DURATION_MS = 1200;
export const STAGE_MIN_SEGMENT_DURATION_MS = 420;
export const STAGE_MAX_SEGMENT_DURATION_MS = 2200;
export const STAGE_SPEED_REFERENCE_BPS = 300_000;
export const STAGE_SPEED_SMOOTHING_TAU_MS = 380;

const STAGE_SPEED_REFERENCE_SQRT = Math.sqrt(STAGE_SPEED_REFERENCE_BPS);
const STAGE_MIN_SPEED_MULTIPLIER = STAGE_BASE_SEGMENT_DURATION_MS / STAGE_MAX_SEGMENT_DURATION_MS;
const STAGE_MAX_SPEED_MULTIPLIER = STAGE_BASE_SEGMENT_DURATION_MS / STAGE_MIN_SEGMENT_DURATION_MS;

export interface StageSpeedIntegrationResult {
  speedMultiplier: number;
  integratedBaseMs: number;
}

/**
 * Continuously map a single connection's real-time throughput (bytes/sec) to per-segment
 * duration (ms) along a smooth, strictly monotonic curve bounded in
 * [STAGE_MIN_SEGMENT_DURATION_MS, STAGE_MAX_SEGMENT_DURATION_MS].
 * - Higher rate -> shorter segment duration (faster run/scuttle); lower rate -> longer duration.
 * - Medium rate (~100 KB/s) maps right around the 1200ms baseline.
 * - Absent/NaN rate returns the neutral 1200ms baseline.
 */
export function getStageAnimationSegmentDurationMs(rateBps?: number | null): number {
  if (rateBps === undefined || rateBps === null || Number.isNaN(rateBps)) {
    return STAGE_BASE_SEGMENT_DURATION_MS;
  }
  if (rateBps === Number.POSITIVE_INFINITY) {
    return STAGE_MIN_SEGMENT_DURATION_MS;
  }
  const clampedRate = Math.max(0, rateBps);
  if (clampedRate <= 0) {
    return STAGE_MAX_SEGMENT_DURATION_MS;
  }
  const root = Math.sqrt(clampedRate);
  const t = root / (root + STAGE_SPEED_REFERENCE_SQRT);
  const duration =
    STAGE_MAX_SEGMENT_DURATION_MS *
    Math.pow(STAGE_MIN_SEGMENT_DURATION_MS / STAGE_MAX_SEGMENT_DURATION_MS, t);
  return clamp(duration, STAGE_MIN_SEGMENT_DURATION_MS, STAGE_MAX_SEGMENT_DURATION_MS);
}

/**
 * Continuous speed multiplier relative to the 1200ms/segment baseline.
 */
export function getStageAnimationSpeedMultiplier(rateBps?: number | null): number {
  return STAGE_BASE_SEGMENT_DURATION_MS / getStageAnimationSegmentDurationMs(rateBps);
}

/**
 * Duration for a single one-way leg (outbound OR return) along N segments.
 * When rateBps is provided, scales smoothly with per-connection throughput;
 * when omitted, returns the neutral baseline (1200ms per segment).
 */
export function getStageAnimationLegDurationMs(
  segmentCount: number,
  rateBps?: number | null,
): number {
  const n = Math.max(1, Math.floor(segmentCount));
  return Math.round(getStageAnimationSegmentDurationMs(rateBps) * n);
}

/**
 * Analytically integrate exponentially smoothed speed v(t) governed by
 * dv/dt = (targetSpeed - v) / tauMs over elapsed duration dtMs >= 0.
 * Frame-rate invariant and strictly positive so progress never jumps or reverses.
 */
export function integrateStageSpeedMotion(
  startSpeedMultiplier: number,
  targetSpeedMultiplier: number,
  dtMs: number,
  tauMs = STAGE_SPEED_SMOOTHING_TAU_MS,
): StageSpeedIntegrationResult {
  const v0 = Number.isFinite(startSpeedMultiplier)
    ? clamp(startSpeedMultiplier, STAGE_MIN_SPEED_MULTIPLIER, STAGE_MAX_SPEED_MULTIPLIER)
    : 1;
  const vt = Number.isFinite(targetSpeedMultiplier)
    ? clamp(targetSpeedMultiplier, STAGE_MIN_SPEED_MULTIPLIER, STAGE_MAX_SPEED_MULTIPLIER)
    : v0;
  if (!Number.isFinite(dtMs) || dtMs <= 0) {
    return { speedMultiplier: v0, integratedBaseMs: 0 };
  }
  if (!Number.isFinite(tauMs) || tauMs <= 0 || Math.abs(vt - v0) < 1e-6) {
    return {
      speedMultiplier: vt,
      integratedBaseMs: vt * dtMs,
    };
  }
  const decay = Math.exp(-dtMs / tauMs);
  const speedMultiplier = vt + (v0 - vt) * decay;
  const integratedBaseMs = vt * dtMs + (v0 - vt) * tauMs * (1 - decay);
  return {
    speedMultiplier: clamp(speedMultiplier, STAGE_MIN_SPEED_MULTIPLIER, STAGE_MAX_SPEED_MULTIPLIER),
    integratedBaseMs: Math.max(0, integratedBaseMs),
  };
}

/**
 * Solve the elapsed duration dt in [0, maxDtMs] where integratedBaseMs reaches neededBaseMs.
 * Returns null if not yet reached within maxDtMs.
 */
export function solveStageSpeedCrossingDtMs(
  neededBaseMs: number,
  startSpeedMultiplier: number,
  targetSpeedMultiplier: number,
  maxDtMs: number,
  tauMs = STAGE_SPEED_SMOOTHING_TAU_MS,
): number | null {
  if (!Number.isFinite(neededBaseMs) || neededBaseMs <= 0) return 0;
  if (!Number.isFinite(maxDtMs) || maxDtMs <= 0) return null;
  const end = integrateStageSpeedMotion(startSpeedMultiplier, targetSpeedMultiplier, maxDtMs, tauMs);
  if (end.integratedBaseMs + 1e-6 < neededBaseMs) return null;
  if (
    Math.abs(targetSpeedMultiplier - startSpeedMultiplier) < 1e-6 ||
    !Number.isFinite(tauMs) ||
    tauMs <= 0
  ) {
    const speed = Math.max(1e-6, end.speedMultiplier);
    return clamp(neededBaseMs / speed, 0, maxDtMs);
  }
  let lo = 0;
  let hi = maxDtMs;
  for (let i = 0; i < 20; i += 1) {
    const mid = (lo + hi) * 0.5;
    const val = integrateStageSpeedMotion(
      startSpeedMultiplier,
      targetSpeedMultiplier,
      mid,
      tauMs,
    ).integratedBaseMs;
    if (val < neededBaseMs) {
      lo = mid;
    } else {
      hi = mid;
    }
  }
  return (lo + hi) * 0.5;
}

/**
 * Compute a phase-driven animation frame along N cubic segments
 * (N=2 for App -> Rule -> Node/Direct, N=3 for App -> Rule -> Relay -> Landing).
 *
 * Shared across all connection animations (Yellow, Black, Cocoa, and Crab):
 * - 'outbound': runs left-to-right (facing = 1, white bone / cup-less) up to the destination wire end.
 * - 'waiting': stops visibly at the outer destination wire end (facing = 1, white bone / cup-less, stationary)
 *   holding destination glow until real return data arrives.
 * - 'returning': starts from the waiting spot and runs right-to-left along the same route
 *   (facing = -1, meat bone / teacup), marking the current cycle complete (done = true) so
 *   the stage queue can launch another outbound trip while data keeps flowing or depart cleanly.
 */
export function computeStageAnimationFrame(
  segments: readonly CubicSegment[],
  phase: StageAnimationPhase,
  progress: number,
  dogStyle: ConnectionDogStyle = 'yellow',
  options: { reducedMotion?: boolean; waitElapsedMs?: number } = {},
): StageAnimationFrame {
  const n = segments.length;
  const stationCount = n + 1;
  const stationGlows = Array.from({ length: stationCount }, () => 0);
  const isCrab = dogStyle === 'crab';
  const isReturn = phase === 'returning';
  const facing: 1 | -1 = isReturn ? -1 : 1;
  const hasMeat = !isCrab && isReturn;

  if (n === 0) {
    return {
      phase,
      dashOffset: '0.00',
      showDog: false,
      opacity: 0,
      hasMeat,
      actorTransform: 'translate(0, 0)',
      facing,
      slopeDir: 0,
      stride: null,
      crab: null,
      stationGlows,
      gaitPhaseRad: 0,
      phaseDone: true,
      done: true,
    };
  }

  const dashSpan = 6.8 * 3 * n;
  const lastSeg = segments[n - 1];

  if (phase === 'waiting') {
    const waitMs =
      typeof options.waitElapsedMs === 'number' &&
      Number.isFinite(options.waitElapsedMs) &&
      options.waitElapsedMs >= 0
        ? options.waitElapsedMs
        : 0;
    stationGlows[n] = options.reducedMotion
      ? 0.65
      : 0.65 + 0.2 * Math.sin((waitMs / 1000) * Math.PI * 1.2);
    const waitPose = buildStationaryWaitPose(lastSeg, dogStyle);
    return {
      phase: 'waiting',
      dashOffset: (-dashSpan).toFixed(2),
      showDog: true,
      opacity: 1,
      hasMeat: false,
      actorTransform: waitPose.actorTransform,
      facing: 1,
      slopeDir: waitPose.slopeDir,
      stride: waitPose.stride,
      crab: waitPose.crab,
      stationGlows,
      gaitPhaseRad: 0,
      phaseDone: false,
      done: false,
    };
  }

  if (!Number.isFinite(progress) || progress < 0) {
    return {
      phase,
      dashOffset: (isReturn ? -dashSpan : 0).toFixed(2),
      showDog: false,
      opacity: 0,
      hasMeat,
      actorTransform: 'translate(0, 0)',
      facing,
      slopeDir: 0,
      stride: null,
      crab: null,
      stationGlows,
      gaitPhaseRad: 0,
      phaseDone: false,
      done: false,
    };
  }

  if (progress >= 1) {
    if (!isReturn) {
      stationGlows[n] = 0.65;
      const waitPose = buildStationaryWaitPose(lastSeg, dogStyle);
      return {
        phase,
        dashOffset: (-dashSpan).toFixed(2),
        showDog: true,
        opacity: 1,
        hasMeat: false,
        actorTransform: waitPose.actorTransform,
        facing: 1,
        slopeDir: waitPose.slopeDir,
        stride: waitPose.stride,
        crab: waitPose.crab,
        stationGlows,
        gaitPhaseRad: 0,
        phaseDone: true,
        done: false,
      };
    }
    return {
      phase,
      dashOffset: '0.00',
      showDog: false,
      opacity: 0,
      hasMeat,
      actorTransform: 'translate(0, 0)',
      facing,
      slopeDir: 0,
      stride: null,
      crab: null,
      stationGlows,
      gaitPhaseRad: 0,
      phaseDone: true,
      done: true,
    };
  }

  if (options.reducedMotion) {
    if (!isReturn) {
      stationGlows[n] = 0.65;
      const waitPose = buildStationaryWaitPose(lastSeg, dogStyle);
      return {
        phase,
        dashOffset: (-dashSpan).toFixed(2),
        showDog: true,
        opacity: 1,
        hasMeat: false,
        actorTransform: waitPose.actorTransform,
        facing: 1,
        slopeDir: waitPose.slopeDir,
        stride: waitPose.stride,
        crab: waitPose.crab,
        stationGlows,
        gaitPhaseRad: 0,
        phaseDone: false,
        done: false,
      };
    }
    const pos = sampleSeg(segments[0], 0.48, -1);
    const fadeOut = progress > 0.78 ? clamp(1 - (progress - 0.78) / 0.22, 0, 1) : 1;
    stationGlows[0] = 0.65 * fadeOut;
    return {
      phase,
      dashOffset: '0.00',
      showDog: fadeOut > 0.001,
      opacity: fadeOut,
      hasMeat,
      actorTransform: isCrab
        ? `translate(${pos.x.toFixed(2)}, ${pos.y.toFixed(2)}) scale(-1, 1)`
        : `translate(${pos.x.toFixed(2)}, ${pos.y.toFixed(2)}) rotate(${pos.deg.toFixed(2)}) scale(-1, 1)`,
      facing: -1,
      slopeDir: pos.slopeDir,
      stride: isCrab ? null : computeWaitingStrideFrame(pos.slopeDir, dogStyle),
      crab: isCrab ? { pose: 'idle', hasCup: true } : null,
      stationGlows,
      gaitPhaseRad: 0,
      phaseDone: false,
      done: false,
    };
  }

  const dashOffset = isReturn ? -dashSpan + progress * dashSpan : -progress * dashSpan;
  const strideFreq = 3 * n;
  const phaseRad = progress * Math.PI * 2 * strideFreq;

  const slotScaled = progress * n;
  const slotIdx = Math.min(n - 1, Math.floor(slotScaled));
  const uSlot = slotScaled - slotIdx;

  const runRatio = 0.84;
  const outboundFinalRunRatio = 0.76;
  const segIdx = isReturn ? n - 1 - slotIdx : slotIdx;
  const fromStation = isReturn ? segIdx + 1 : segIdx;
  const toStation = isReturn ? segIdx : segIdx + 1;
  const isFirstSegment = slotIdx === 0;
  const isFinalSegment = slotIdx === n - 1;
  const isOutboundArrivalSeg = !isReturn && isFinalSegment;
  const isReturnDepartureSeg = isReturn && isFirstSegment;

  let showDog = false;
  let opacity = 0;
  let actorTransform = 'translate(0, 0)';
  let slopeDir = 0;
  let stride: DogStrideFrame | null = null;
  let crab: CrabFrameState | null = null;

  const activeRunRatio = isOutboundArrivalSeg ? outboundFinalRunRatio : runRatio;

  if (uSlot < activeRunRatio) {
    const local = uSlot / activeRunRatio;
    let s: number;
    if (isOutboundArrivalSeg) {
      const sWait = resolveWaitSegmentPosition(segments[segIdx], dogStyle);
      s = lerp(-0.46, sWait, local);
    } else if (isReturnDepartureSeg) {
      const sWait = resolveWaitSegmentPosition(segments[segIdx], dogStyle);
      s = lerp(sWait, -0.46, local);
    } else {
      s = isReturn ? 1.46 - local * 1.92 : -0.46 + local * 1.92;
    }
    const pos = sampleSeg(segments[segIdx], s, facing);

    let edgeOpacity = 1;
    if (!isReturn && isFirstSegment && local < 0.08) {
      edgeOpacity = Math.min(edgeOpacity, clamp(local / 0.08, 0, 1));
    }
    if (isReturn && isFinalSegment && local > 0.9) {
      edgeOpacity = Math.min(edgeOpacity, clamp(1 - (local - 0.9) / 0.1, 0, 1));
    }

    opacity = edgeOpacity;
    showDog = opacity > 0.001;
    slopeDir = pos.slopeDir;
    // Crab stays upright front-3/4 facing the viewer (mirrored horizontally on return), zero jump.
    actorTransform = isCrab
      ? `translate(${pos.x.toFixed(2)}, ${pos.y.toFixed(2)}) scale(${facing}, 1)`
      : `translate(${pos.x.toFixed(2)}, ${pos.y.toFixed(2)}) rotate(${pos.deg.toFixed(2)}) scale(${facing}, 1)`;
    if (isCrab) {
      crab = { pose: computeCrabWalkPose(phaseRad), hasCup: isReturn };
    } else {
      stride = computeStrideFrame(phaseRad, pos.slopeDir, dogStyle);
    }

    if (isFirstSegment && !isReturn && local < 0.18) {
      stationGlows[fromStation] = Math.sin((local / 0.18) * Math.PI);
    } else if (isFirstSegment && isReturn && local < 0.16) {
      stationGlows[fromStation] = (1 - local / 0.16) * 0.65;
    } else if (!isFirstSegment && local < 0.14) {
      stationGlows[fromStation] = (1 - local / 0.14) * 0.35;
    }

    if (isOutboundArrivalSeg) {
      if (local > 0.75) {
        stationGlows[toStation] = Math.sin(((local - 0.75) / 0.25) * Math.PI * 0.5) * 0.65;
      }
    } else if (local > 0.82) {
      stationGlows[toStation] = Math.sin(((local - 0.82) / 0.18) * Math.PI * 0.5);
    }
  } else if (isOutboundArrivalSeg) {
    const waitPose = buildStationaryWaitPose(segments[segIdx], dogStyle);
    showDog = true;
    opacity = 1;
    actorTransform = waitPose.actorTransform;
    slopeDir = waitPose.slopeDir;
    stride = waitPose.stride;
    crab = waitPose.crab;
    stationGlows[toStation] = 0.65;
  } else {
    const pauseLocal = (uSlot - runRatio) / (1 - runRatio);
    if (!isFinalSegment) {
      stationGlows[toStation] = Math.sin(pauseLocal * Math.PI) * 0.65 + 0.35;
    } else {
      stationGlows[toStation] = Math.sin((1 - pauseLocal) * Math.PI * 0.5) * 0.9;
    }
  }

  return {
    phase,
    dashOffset: dashOffset.toFixed(2),
    showDog,
    opacity,
    hasMeat,
    actorTransform,
    facing,
    slopeDir,
    stride,
    crab,
    stationGlows,
    gaitPhaseRad: uSlot < activeRunRatio ? phaseRad : 0,
    phaseDone: false,
    done: false,
  };
}
