import type { ProxyMode } from '$lib/types/gui-api';

export type OrbThemeId = 'coral' | 'amber' | 'emerald' | 'prism';

export interface OrbSurfacePalette {
  shellCenter: string;
  shellMid: string;
  shellEdge: string;
  shellOuterRim: string;
  rimTintTop: string;
  rimTintBot: string;
  causticShadow: string;
  dropShadow: string;
  textMain: string;
  textSub: string;
  unit: string;
  divider: string;
  textShadow: string;
  downArrow: string;
  upArrow: string;
  liqBack: [string, string];
  liqFront: [string, string, string];
  liqRibbon: string;
  liqCrest: string;
  liqCaustic: string;
  sweepPrimary: string;
  sweepSecondary: string;
  starPrimary: string;
  starAccent: string;
  pillBg: string;
  pillBorder: string;
  pillShadow: string;
  btnBg: string;
  btnBorder: string;
  btnFg: string;
  btnHoverBg: string;
  btnHoverBorder: string;
  btnHoverFg: string;
  btnDisabledBg: string;
  btnDisabledBorder: string;
  btnDisabledFg: string;
  focusRing: string;
  topGlow: number;
  prism?: boolean;
}

export interface OrbThemeSpec {
  id: OrbThemeId;
  modeLabel: string;
  description: string;
  light: OrbSurfacePalette;
  dark: OrbSurfacePalette;
}

export const ORB_THEMES: Record<OrbThemeId, OrbThemeSpec> = {
  // Rule mode (default) — Coral Sunset Crystal
  coral: {
    id: 'coral',
    modeLabel: '规则',
    description: '规则模式 · 珊瑚霞光',
    light: {
      shellCenter: '#FFFFFF',
      shellMid: '#FFEDF1',
      shellEdge: '#FDA4B6',
      shellOuterRim: 'rgba(225, 29, 72, 0.42)',
      rimTintTop: 'rgba(255, 255, 255, 0.98)',
      rimTintBot: 'rgba(244, 63, 94, 0.76)',
      causticShadow: 'rgba(244, 63, 94, 0.28)',
      dropShadow: 'rgba(136, 19, 55, 0.18)',
      textMain: '#450417',
      textSub: '#831032',
      unit: '#9D174D',
      divider: 'rgba(136, 19, 55, 0.15)',
      textShadow: '0 1px 2px rgba(255, 255, 255, 0.78)',
      downArrow: '#E11D48',
      upArrow: '#EA580C',
      liqBack: ['rgba(249, 115, 22, 0.46)', 'rgba(251, 113, 133, 0.24)'],
      liqFront: ['#FECDD3', '#FB7185', '#E11D48'],
      liqRibbon: 'rgba(253, 224, 71, 0.92)',
      liqCrest: 'rgba(255, 241, 242, 0.96)',
      liqCaustic: 'rgba(254, 205, 211, 0.84)',
      sweepPrimary: 'rgba(255, 248, 220, 0.92)',
      sweepSecondary: 'rgba(251, 113, 133, 0.68)',
      starPrimary: '#FFFFFF',
      starAccent: '#FDE047',
      pillBg: 'rgba(255, 248, 250, 0.92)',
      pillBorder: 'rgba(225, 29, 72, 0.18)',
      pillShadow: '0 2px 8px rgba(136, 19, 55, 0.14)',
      btnBg: 'rgba(255, 255, 255, 0.94)',
      btnBorder: 'rgba(225, 29, 72, 0.20)',
      btnFg: '#4C0519',
      btnHoverBg: 'rgba(244, 63, 94, 0.14)',
      btnHoverBorder: 'rgba(225, 29, 72, 0.48)',
      btnHoverFg: '#BE123C',
      btnDisabledBg: 'rgba(136, 19, 55, 0.04)',
      btnDisabledBorder: 'rgba(136, 19, 55, 0.12)',
      btnDisabledFg: 'rgba(76, 5, 25, 0.28)',
      focusRing: 'rgba(225, 29, 72, 0.62)',
      topGlow: 0.94,
    },
    dark: {
      shellCenter: '#331522',
      shellMid: '#1F0C15',
      shellEdge: '#12060C',
      shellOuterRim: 'rgba(251, 113, 133, 0.64)',
      rimTintTop: 'rgba(255, 241, 242, 0.80)',
      rimTintBot: 'rgba(251, 113, 133, 0.76)',
      causticShadow: 'rgba(244, 63, 94, 0.36)',
      dropShadow: 'rgba(0, 0, 0, 0.54)',
      textMain: '#FFFFFF',
      textSub: '#FFE4E6',
      unit: '#FDA4AF',
      divider: 'rgba(255, 228, 230, 0.17)',
      textShadow: '0 1px 4px rgba(24, 4, 12, 0.82)',
      downArrow: '#FB7185',
      upArrow: '#FDBA74',
      liqBack: ['rgba(249, 115, 22, 0.58)', 'rgba(244, 63, 94, 0.28)'],
      liqFront: ['#FDA4AF', '#FB7185', '#BE123C'],
      liqRibbon: 'rgba(253, 224, 71, 0.90)',
      liqCrest: 'rgba(255, 241, 242, 0.96)',
      liqCaustic: 'rgba(253, 186, 116, 0.72)',
      sweepPrimary: 'rgba(255, 236, 196, 0.88)',
      sweepSecondary: 'rgba(251, 113, 133, 0.72)',
      starPrimary: '#FFFDF7',
      starAccent: '#FDE68A',
      pillBg: 'rgba(34, 14, 23, 0.90)',
      pillBorder: 'rgba(253, 164, 175, 0.24)',
      pillShadow: '0 2px 10px rgba(0, 0, 0, 0.44)',
      btnBg: 'rgba(255, 228, 230, 0.13)',
      btnBorder: 'rgba(253, 164, 175, 0.28)',
      btnFg: '#FFFFFF',
      btnHoverBg: 'rgba(251, 113, 133, 0.30)',
      btnHoverBorder: 'rgba(253, 164, 175, 0.68)',
      btnHoverFg: '#FFFFFF',
      btnDisabledBg: 'rgba(255, 255, 255, 0.05)',
      btnDisabledBorder: 'rgba(253, 164, 175, 0.15)',
      btnDisabledFg: 'rgba(255, 228, 230, 0.32)',
      focusRing: 'rgba(251, 113, 133, 0.72)',
      topGlow: 0.56,
    },
  },

  // Global mode — Amber Honey Crystal
  amber: {
    id: 'amber',
    modeLabel: '全局',
    description: '全局模式 · 琥珀蜜晶',
    light: {
      shellCenter: '#FFFFFF',
      shellMid: '#FFF7E0',
      shellEdge: '#F9CC78',
      shellOuterRim: 'rgba(217, 119, 6, 0.46)',
      rimTintTop: 'rgba(255, 255, 255, 0.98)',
      rimTintBot: 'rgba(245, 158, 11, 0.80)',
      causticShadow: 'rgba(245, 158, 11, 0.30)',
      dropShadow: 'rgba(120, 53, 15, 0.20)',
      textMain: '#3B1B05',
      textSub: '#6B3410',
      unit: '#8C4410',
      divider: 'rgba(120, 53, 15, 0.16)',
      textShadow: '0 1px 2px rgba(255, 255, 255, 0.78)',
      downArrow: '#D97706',
      upArrow: '#0D9488',
      liqBack: ['rgba(234, 88, 12, 0.46)', 'rgba(245, 158, 11, 0.24)'],
      liqFront: ['#FDE68A', '#F59E0B', '#D97706'],
      liqRibbon: 'rgba(251, 113, 133, 0.88)',
      liqCrest: 'rgba(255, 251, 235, 0.96)',
      liqCaustic: 'rgba(254, 240, 138, 0.84)',
      sweepPrimary: 'rgba(255, 251, 230, 0.94)',
      sweepSecondary: 'rgba(251, 191, 36, 0.70)',
      starPrimary: '#FFFFFF',
      starAccent: '#FBBF24',
      pillBg: 'rgba(255, 251, 238, 0.92)',
      pillBorder: 'rgba(217, 119, 6, 0.20)',
      pillShadow: '0 2px 8px rgba(120, 53, 15, 0.15)',
      btnBg: 'rgba(255, 255, 255, 0.94)',
      btnBorder: 'rgba(217, 119, 6, 0.22)',
      btnFg: '#422006',
      btnHoverBg: 'rgba(245, 158, 11, 0.16)',
      btnHoverBorder: 'rgba(217, 119, 6, 0.52)',
      btnHoverFg: '#92400E',
      btnDisabledBg: 'rgba(120, 53, 15, 0.04)',
      btnDisabledBorder: 'rgba(120, 53, 15, 0.12)',
      btnDisabledFg: 'rgba(66, 32, 6, 0.28)',
      focusRing: 'rgba(217, 119, 6, 0.65)',
      topGlow: 0.94,
    },
    dark: {
      shellCenter: '#332211',
      shellMid: '#1F140A',
      shellEdge: '#120B05',
      shellOuterRim: 'rgba(251, 191, 36, 0.64)',
      rimTintTop: 'rgba(255, 251, 235, 0.80)',
      rimTintBot: 'rgba(245, 158, 11, 0.78)',
      causticShadow: 'rgba(245, 158, 11, 0.36)',
      dropShadow: 'rgba(0, 0, 0, 0.54)',
      textMain: '#FFFDF7',
      textSub: '#FEF3C7',
      unit: '#FCD34D',
      divider: 'rgba(255, 244, 214, 0.17)',
      textShadow: '0 1px 4px rgba(20, 10, 2, 0.82)',
      downArrow: '#FBBF24',
      upArrow: '#2DD4BF',
      liqBack: ['rgba(234, 88, 12, 0.56)', 'rgba(245, 158, 11, 0.28)'],
      liqFront: ['#FDE68A', '#F59E0B', '#B45309'],
      liqRibbon: 'rgba(251, 113, 133, 0.88)',
      liqCrest: 'rgba(255, 251, 235, 0.96)',
      liqCaustic: 'rgba(253, 224, 71, 0.72)',
      sweepPrimary: 'rgba(255, 248, 214, 0.90)',
      sweepSecondary: 'rgba(245, 158, 11, 0.72)',
      starPrimary: '#FFFDF5',
      starAccent: '#FDE047',
      pillBg: 'rgba(34, 22, 10, 0.90)',
      pillBorder: 'rgba(252, 211, 77, 0.24)',
      pillShadow: '0 2px 10px rgba(0, 0, 0, 0.44)',
      btnBg: 'rgba(254, 243, 199, 0.13)',
      btnBorder: 'rgba(252, 211, 77, 0.28)',
      btnFg: '#FFFDF7',
      btnHoverBg: 'rgba(245, 158, 11, 0.30)',
      btnHoverBorder: 'rgba(252, 211, 77, 0.68)',
      btnHoverFg: '#FFFFFF',
      btnDisabledBg: 'rgba(255, 255, 255, 0.05)',
      btnDisabledBorder: 'rgba(252, 211, 77, 0.15)',
      btnDisabledFg: 'rgba(254, 243, 199, 0.32)',
      focusRing: 'rgba(251, 191, 36, 0.72)',
      topGlow: 0.56,
    },
  },

  // Direct mode — Emerald Spring Crystal
  emerald: {
    id: 'emerald',
    modeLabel: '直连',
    description: '直连模式 · 翡翠琉璃',
    light: {
      shellCenter: '#FFFFFF',
      shellMid: '#E6FBF2',
      shellEdge: '#8CE2C4',
      shellOuterRim: 'rgba(5, 150, 105, 0.48)',
      rimTintTop: 'rgba(255, 255, 255, 0.98)',
      rimTintBot: 'rgba(16, 185, 129, 0.78)',
      causticShadow: 'rgba(16, 185, 129, 0.30)',
      dropShadow: 'rgba(6, 78, 59, 0.20)',
      textMain: '#042F25',
      textSub: '#0D5242',
      unit: '#1F6E5B',
      divider: 'rgba(6, 78, 59, 0.16)',
      textShadow: '0 1px 2px rgba(255, 255, 255, 0.76)',
      downArrow: '#059669',
      upArrow: '#EA580C',
      liqBack: ['rgba(4, 120, 87, 0.48)', 'rgba(16, 185, 129, 0.24)'],
      liqFront: ['#6EE7B7', '#10B981', '#047857'],
      liqRibbon: 'rgba(253, 224, 71, 0.90)',
      liqCrest: 'rgba(236, 253, 245, 0.96)',
      liqCaustic: 'rgba(167, 243, 208, 0.82)',
      sweepPrimary: 'rgba(236, 253, 245, 0.92)',
      sweepSecondary: 'rgba(52, 211, 153, 0.70)',
      starPrimary: '#FFFFFF',
      starAccent: '#FDE68A',
      pillBg: 'rgba(244, 254, 250, 0.92)',
      pillBorder: 'rgba(5, 150, 105, 0.18)',
      pillShadow: '0 2px 8px rgba(6, 78, 59, 0.15)',
      btnBg: 'rgba(255, 255, 255, 0.94)',
      btnBorder: 'rgba(5, 150, 105, 0.20)',
      btnFg: '#042F25',
      btnHoverBg: 'rgba(16, 185, 129, 0.14)',
      btnHoverBorder: 'rgba(5, 150, 105, 0.48)',
      btnHoverFg: '#047857',
      btnDisabledBg: 'rgba(6, 78, 59, 0.04)',
      btnDisabledBorder: 'rgba(6, 78, 59, 0.12)',
      btnDisabledFg: 'rgba(4, 47, 37, 0.28)',
      focusRing: 'rgba(5, 150, 105, 0.65)',
      topGlow: 0.94,
    },
    dark: {
      shellCenter: '#14352E',
      shellMid: '#0A211C',
      shellEdge: '#04120F',
      shellOuterRim: 'rgba(52, 211, 153, 0.64)',
      rimTintTop: 'rgba(236, 253, 245, 0.80)',
      rimTintBot: 'rgba(52, 211, 153, 0.76)',
      causticShadow: 'rgba(16, 185, 129, 0.36)',
      dropShadow: 'rgba(0, 0, 0, 0.52)',
      textMain: '#FFFFFF',
      textSub: '#E6FBF3',
      unit: '#9DE7CE',
      divider: 'rgba(255, 255, 255, 0.17)',
      textShadow: '0 1px 4px rgba(2, 20, 15, 0.80)',
      downArrow: '#34D399',
      upArrow: '#FBBF24',
      liqBack: ['rgba(6, 148, 108, 0.58)', 'rgba(16, 185, 129, 0.28)'],
      liqFront: ['#6EE7B7', '#10B981', '#046C4E'],
      liqRibbon: 'rgba(252, 211, 77, 0.90)',
      liqCrest: 'rgba(209, 250, 229, 0.96)',
      liqCaustic: 'rgba(110, 231, 183, 0.70)',
      sweepPrimary: 'rgba(220, 252, 238, 0.88)',
      sweepSecondary: 'rgba(52, 211, 153, 0.72)',
      starPrimary: '#F7FFFC',
      starAccent: '#FDE68A',
      pillBg: 'rgba(8, 28, 23, 0.90)',
      pillBorder: 'rgba(110, 231, 183, 0.24)',
      pillShadow: '0 2px 10px rgba(0, 0, 0, 0.44)',
      btnBg: 'rgba(209, 250, 229, 0.13)',
      btnBorder: 'rgba(110, 231, 183, 0.28)',
      btnFg: '#FFFFFF',
      btnHoverBg: 'rgba(52, 211, 153, 0.28)',
      btnHoverBorder: 'rgba(110, 231, 183, 0.68)',
      btnHoverFg: '#FFFFFF',
      btnDisabledBg: 'rgba(255, 255, 255, 0.05)',
      btnDisabledBorder: 'rgba(110, 231, 183, 0.15)',
      btnDisabledFg: 'rgba(209, 250, 229, 0.32)',
      focusRing: 'rgba(52, 211, 153, 0.72)',
      topGlow: 0.56,
    },
  },

  // TUN full-stack capture mode — Prismatic Clear Liquid Glass
  prism: {
    id: 'prism',
    modeLabel: 'TUN',
    description: 'TUN 接管 · 棱镜水晶',
    light: {
      shellCenter: '#FFFFFF',
      shellMid: '#F3FBF9',
      shellEdge: '#BFECE3',
      shellOuterRim: 'rgba(13, 148, 136, 0.42)',
      rimTintTop: 'rgba(255, 255, 255, 0.98)',
      rimTintBot: 'rgba(251, 146, 60, 0.72)',
      causticShadow: 'rgba(20, 184, 166, 0.26)',
      dropShadow: 'rgba(15, 23, 42, 0.18)',
      textMain: '#0F172A',
      textSub: '#1E293B',
      unit: '#475569',
      divider: 'rgba(15, 23, 42, 0.14)',
      textShadow: '0 1px 2px rgba(255, 255, 255, 0.85)',
      downArrow: '#0D9488',
      upArrow: '#EA580C',
      liqBack: ['rgba(251, 113, 133, 0.48)', 'rgba(251, 191, 36, 0.28)'],
      liqFront: ['#5EEAD4', '#14B8A6', '#0F766E'],
      liqRibbon: 'rgba(253, 186, 116, 0.94)',
      liqCrest: 'rgba(255, 255, 255, 0.98)',
      liqCaustic: 'rgba(253, 224, 71, 0.80)',
      sweepPrimary: 'rgba(255, 255, 255, 0.95)',
      sweepSecondary: 'rgba(253, 186, 116, 0.76)',
      starPrimary: '#FFFFFF',
      starAccent: '#FDA4AF',
      pillBg: 'rgba(255, 255, 255, 0.92)',
      pillBorder: 'rgba(13, 148, 136, 0.18)',
      pillShadow: '0 2px 8px rgba(15, 23, 42, 0.14)',
      btnBg: 'rgba(255, 255, 255, 0.96)',
      btnBorder: 'rgba(15, 23, 42, 0.15)',
      btnFg: '#0F172A',
      btnHoverBg: 'rgba(20, 184, 166, 0.14)',
      btnHoverBorder: 'rgba(13, 148, 136, 0.48)',
      btnHoverFg: '#0F766E',
      btnDisabledBg: 'rgba(15, 23, 42, 0.04)',
      btnDisabledBorder: 'rgba(15, 23, 42, 0.12)',
      btnDisabledFg: 'rgba(15, 23, 42, 0.28)',
      focusRing: 'rgba(13, 148, 136, 0.64)',
      topGlow: 0.96,
      prism: true,
    },
    dark: {
      shellCenter: '#1E2430',
      shellMid: '#11151E',
      shellEdge: '#090B10',
      shellOuterRim: 'rgba(94, 234, 212, 0.62)',
      rimTintTop: 'rgba(255, 255, 255, 0.86)',
      rimTintBot: 'rgba(251, 191, 36, 0.72)',
      causticShadow: 'rgba(45, 212, 191, 0.34)',
      dropShadow: 'rgba(0, 0, 0, 0.56)',
      textMain: '#FFFFFF',
      textSub: '#F1F5F9',
      unit: '#CBD5E1',
      divider: 'rgba(255, 255, 255, 0.17)',
      textShadow: '0 1px 4px rgba(0, 0, 0, 0.84)',
      downArrow: '#2DD4BF',
      upArrow: '#FB923C',
      liqBack: ['rgba(251, 113, 133, 0.58)', 'rgba(251, 191, 36, 0.34)'],
      liqFront: ['#5EEAD4', '#14B8A6', '#0D9488'],
      liqRibbon: 'rgba(253, 186, 116, 0.94)',
      liqCrest: 'rgba(255, 255, 255, 0.98)',
      liqCaustic: 'rgba(253, 224, 71, 0.72)',
      sweepPrimary: 'rgba(255, 255, 255, 0.92)',
      sweepSecondary: 'rgba(94, 234, 212, 0.78)',
      starPrimary: '#FFFFFF',
      starAccent: '#FDE68A',
      pillBg: 'rgba(18, 22, 32, 0.90)',
      pillBorder: 'rgba(94, 234, 212, 0.24)',
      pillShadow: '0 2px 10px rgba(0, 0, 0, 0.46)',
      btnBg: 'rgba(255, 255, 255, 0.13)',
      btnBorder: 'rgba(255, 255, 255, 0.26)',
      btnFg: '#FFFFFF',
      btnHoverBg: 'rgba(45, 212, 191, 0.28)',
      btnHoverBorder: 'rgba(94, 234, 212, 0.68)',
      btnHoverFg: '#FFFFFF',
      btnDisabledBg: 'rgba(255, 255, 255, 0.05)',
      btnDisabledBorder: 'rgba(255, 255, 255, 0.15)',
      btnDisabledFg: 'rgba(241, 245, 249, 0.32)',
      focusRing: 'rgba(94, 234, 212, 0.72)',
      topGlow: 0.62,
      prism: true,
    },
  },
};

export function resolveOrbTheme(proxyMode: ProxyMode, tunEnabled: boolean): OrbThemeId {
  if (tunEnabled) return 'prism';
  if (proxyMode === 'global') return 'amber';
  if (proxyMode === 'direct') return 'emerald';
  return 'coral';
}

export interface OrbCanvasRenderState {
  palette: OrbSurfacePalette;
  isDark: boolean;
  live: boolean;
  fillFrac: number;     // 0.10 .. 0.255
  energy: number;       // 0 .. 1
  uploadActivity: number; // 0 .. 1
  wavePhase: number;
  flowAngle: number;    // 3D rim light sweep angle (radians)
  sparkleTime: number;  // twinkling starlight clock (seconds)
  logicalSize: number;
}

/** Draw a crisp 4-point diamond crystal sparkle star with soft optical halo. */
function drawCrystalStar(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  radius: number,
  rotation: number,
  color: string,
  alpha: number,
) {
  if (alpha <= 0.02 || radius <= 0.4) return;
  ctx.save();
  ctx.translate(x, y);
  ctx.rotate(rotation);
  ctx.globalAlpha = alpha;

  // Soft pinpoint glow halo
  const halo = ctx.createRadialGradient(0, 0, 0, 0, 0, radius * 1.45);
  halo.addColorStop(0, color);
  halo.addColorStop(0.45, color);
  halo.addColorStop(1, 'rgba(255,255,255,0)');
  ctx.fillStyle = halo;
  ctx.globalAlpha = alpha * 0.42;
  ctx.beginPath();
  ctx.arc(0, 0, radius * 1.45, 0, Math.PI * 2);
  ctx.fill();

  // Sharp 4-cusp astroid diamond
  ctx.globalAlpha = alpha;
  ctx.fillStyle = color;
  const inner = radius * 0.2;
  ctx.beginPath();
  ctx.moveTo(0, -radius);
  ctx.quadraticCurveTo(inner * 0.65, -inner * 0.65, radius, 0);
  ctx.quadraticCurveTo(inner * 0.65, inner * 0.65, 0, radius);
  ctx.quadraticCurveTo(-inner * 0.65, inner * 0.65, -radius, 0);
  ctx.quadraticCurveTo(-inner * 0.65, -inner * 0.65, 0, -radius);
  ctx.closePath();
  ctx.fill();

  // Bright core dot
  ctx.fillStyle = '#FFFFFF';
  ctx.beginPath();
  ctx.arc(0, 0, Math.max(0.55, radius * 0.16), 0, Math.PI * 2);
  ctx.fill();
  ctx.restore();
}

/**
 * Render the dynamic 3D flowing liquid, internal caustics, 3D orbital glass
 * rim flowing light, and twinkling crystal starlight onto the HiDPI canvas.
 */
export function renderTrafficBallCanvas(
  ctx: CanvasRenderingContext2D,
  w: number,
  h: number,
  state: OrbCanvasRenderState,
): void {
  const { palette: p, isDark, live, fillFrac, energy, uploadActivity, wavePhase, flowAngle, sparkleTime, logicalSize } = state;
  ctx.clearRect(0, 0, w, h);

  const cx = w * 0.5;
  const cy = h * 0.485;
  const r = w * 0.405; // inner glass cavity radius

  ctx.save();
  ctx.beginPath();
  ctx.arc(cx, cy, r, 0, Math.PI * 2);
  ctx.clip();

  // ── 1. Multi-layer 3D Flowing Liquid in Bottom Cradle ──
  const clampedFill = Math.max(0.1, Math.min(0.255, fillFrac));
  const baseY = cy + r - r * 2 * clampedFill;
  const amp = live ? r * (0.028 + 0.044 * energy) : r * 0.01;
  const steps = 40;

  const waveY = (nx: number, phase: number, aMul: number, yOff: number) => {
    // Curved capillary meniscus rises gently where fluid touches the curved glass wall
    const meniscus = Math.pow(Math.min(1, Math.abs(nx)), 3.15) * r * 0.11;
    const w1 = Math.sin(nx * Math.PI * 1.45 + phase) * amp * aMul;
    const w2 = Math.cos(nx * Math.PI * 2.35 - phase * 1.28 + 0.85) * amp * 0.42 * aMul;
    return baseY + yOff + w1 + w2 - meniscus;
  };

  // Back translucent liquid wave (3D depth parallax)
  ctx.beginPath();
  for (let i = 0; i <= steps; i++) {
    const nx = -1.05 + (2.1 * i) / steps;
    const x = cx + nx * r;
    const y = waveY(nx, wavePhase + 2.15, 0.86, -r * 0.032);
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
  ctx.lineTo(cx + r * 1.1, cy + r * 1.15);
  ctx.lineTo(cx - r * 1.1, cy + r * 1.15);
  ctx.closePath();
  const gBack = ctx.createLinearGradient(cx - r * 0.5, baseY - r * 0.12, cx + r * 0.5, cy + r);
  gBack.addColorStop(0, p.liqBack[0]);
  gBack.addColorStop(1, p.liqBack[1]);
  ctx.fillStyle = gBack;
  ctx.globalAlpha = live ? 0.92 : 0.36;
  ctx.fill();
  ctx.globalAlpha = 1;

  // Perspective 3D top liquid surface plane (luminous translucent slanted surface)
  ctx.beginPath();
  for (let i = 0; i <= steps; i++) {
    const nx = -1.05 + (2.1 * i) / steps;
    const x = cx + nx * r;
    const y = waveY(nx, wavePhase, 1.0, -r * 0.028);
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
  for (let i = steps; i >= 0; i--) {
    const nx = -1.05 + (2.1 * i) / steps;
    const x = cx + nx * r;
    const y = waveY(nx, wavePhase, 1.0, r * 0.032);
    ctx.lineTo(x, y);
  }
  ctx.closePath();
  ctx.fillStyle = p.liqCrest;
  ctx.globalAlpha = live ? 0.34 : 0.14;
  ctx.fill();
  ctx.globalAlpha = 1;

  // Main volumetric front liquid body
  ctx.beginPath();
  for (let i = 0; i <= steps; i++) {
    const nx = -1.05 + (2.1 * i) / steps;
    const x = cx + nx * r;
    const y = waveY(nx, wavePhase, 1.0, 0);
    if (i === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  }
  ctx.lineTo(cx + r * 1.1, cy + r * 1.15);
  ctx.lineTo(cx - r * 1.1, cy + r * 1.15);
  ctx.closePath();
  const gFront = ctx.createLinearGradient(cx - r * 0.45, baseY - amp, cx + r * 0.5, cy + r);
  if (p.prism) {
    gFront.addColorStop(0, p.liqFront[0]);
    gFront.addColorStop(0.45, p.liqFront[1]);
    gFront.addColorStop(0.82, p.liqRibbon);
    gFront.addColorStop(1, p.liqFront[2]);
  } else {
    gFront.addColorStop(0, p.liqFront[0]);
    gFront.addColorStop(0.52, p.liqFront[1]);
    gFront.addColorStop(1, p.liqFront[2]);
  }
  ctx.globalAlpha = live ? 0.90 : 0.38;
  ctx.fillStyle = gFront;
  ctx.fill();
  ctx.globalAlpha = 1;

  // Dynamic internal caustic focus (shifts slightly as 3D light flows!)
  const causticShiftX = Math.sin(flowAngle * 0.85) * r * 0.14;
  const caustic = ctx.createRadialGradient(
    cx + r * 0.18 + causticShiftX,
    cy + r * 0.72,
    r * 0.04,
    cx + r * 0.15 + causticShiftX,
    cy + r * 0.70,
    r * 0.56,
  );
  caustic.addColorStop(0, p.liqCaustic);
  caustic.addColorStop(1, 'rgba(255,255,255,0)');
  ctx.save();
  ctx.globalCompositeOperation = 'screen';
  ctx.globalAlpha = live ? 0.70 + energy * 0.22 : 0.22;
  ctx.fillStyle = caustic;
  ctx.fillRect(cx - r, baseY - amp, r * 2, r * 1.5);
  ctx.restore();

  if (live) {
    // Traveling silky shimmer pulse gliding across the 3D liquid ribbon
    const shimmerCenter = 0.5 + 0.32 * Math.sin(flowAngle * 1.1);
    const s0 = Math.max(0.05, shimmerCenter - 0.34);
    const s1 = Math.min(0.95, shimmerCenter + 0.34);

    // Secondary counter-phase upload ribbon
    ctx.beginPath();
    for (let i = 0; i <= steps; i++) {
      const nx = -1.02 + (2.04 * i) / steps;
      const x = cx + nx * r;
      const y = waveY(nx, wavePhase + 1.05, 0.9, r * 0.042);
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    const gRib = ctx.createLinearGradient(cx - r, 0, cx + r, 0);
    gRib.addColorStop(0, 'rgba(255,255,255,0)');
    gRib.addColorStop(s0, p.liqRibbon);
    gRib.addColorStop(shimmerCenter, p.liqCrest);
    gRib.addColorStop(s1, p.liqRibbon);
    gRib.addColorStop(1, 'rgba(255,255,255,0)');
    ctx.strokeStyle = gRib;
    ctx.lineWidth = Math.max(1.6, w * (0.013 + uploadActivity * 0.005));
    ctx.lineCap = 'round';
    ctx.globalAlpha = 0.72 + uploadActivity * 0.26;
    ctx.stroke();

    // Primary crisp 1px silk highlight along front wave crest
    ctx.beginPath();
    for (let i = 0; i <= steps; i++) {
      const nx = -1.02 + (2.04 * i) / steps;
      const x = cx + nx * r;
      const y = waveY(nx, wavePhase, 1.0, 0);
      if (i === 0) ctx.moveTo(x, y);
      else ctx.lineTo(x, y);
    }
    const gCrest = ctx.createLinearGradient(cx - r, 0, cx + r, 0);
    gCrest.addColorStop(0, 'rgba(255,255,255,0.12)');
    gCrest.addColorStop(shimmerCenter, p.liqCrest);
    gCrest.addColorStop(1, 'rgba(255,255,255,0.16)');
    ctx.strokeStyle = gCrest;
    ctx.lineWidth = Math.max(1.3, w * 0.01);
    ctx.globalAlpha = 0.92;
    ctx.stroke();
    ctx.globalAlpha = 1;

    // Rising translucent micro-bubbles inside active liquid
    if (energy > 0.22 && logicalSize >= 72) {
      const bubbleCount = logicalSize >= 112 ? 4 : 2;
      for (let i = 0; i < bubbleCount; i++) {
        const cycle = (sparkleTime * (0.32 + i * 0.09) + i * 0.37) % 1;
        const bx = cx + Math.sin(i * 2.3 + 0.9) * r * 0.42 + Math.sin(sparkleTime * 1.4 + i) * r * 0.05;
        const by = cy + r * 0.92 - cycle * (cy + r * 0.92 - (baseY + r * 0.08));
        const br = Math.max(1.1, w * (0.009 + (i % 2) * 0.004));
        const fade = Math.sin(cycle * Math.PI);
        ctx.beginPath();
        ctx.arc(bx, by, br, 0, Math.PI * 2);
        ctx.fillStyle = 'rgba(255, 255, 255, 0.78)';
        ctx.globalAlpha = fade * (0.45 + energy * 0.4);
        ctx.fill();
      }
      ctx.globalAlpha = 1;
    }
  }

  // ── 2. 3D Dynamic Orbital Rim Flowing Light (立体球面流光) ──
  if (live) {
    const rimR = r * 0.985;
    // Draw softly feathered tapered light arcs sweeping smoothly around the thick crystal bevel
    const drawRimSweep = (angleCenter: number, span: number, color: string, widthMul: number, alpha: number) => {
      const startA = angleCenter - span * 0.5;
      const endA = angleCenter + span * 0.5;
      const x1 = cx + Math.cos(startA) * rimR;
      const y1 = cy + Math.sin(startA) * rimR;
      const x2 = cx + Math.cos(endA) * rimR;
      const y2 = cy + Math.sin(endA) * rimR;
      const grad = ctx.createLinearGradient(x1, y1, x2, y2);
      grad.addColorStop(0, 'rgba(255,255,255,0)');
      grad.addColorStop(0.55, color);
      grad.addColorStop(0.84, '#FFFFFF');
      grad.addColorStop(1, 'rgba(255,255,255,0)');

      ctx.save();
      ctx.globalCompositeOperation = isDark ? 'screen' : 'source-over';
      ctx.globalAlpha = alpha;
      ctx.strokeStyle = grad;
      ctx.lineWidth = Math.max(1.6, w * widthMul);
      ctx.lineCap = 'round';
      ctx.beginPath();
      ctx.arc(cx, cy, rimR, startA, endA);
      ctx.stroke();
      ctx.restore();
    };

    // Primary specular flowing light ribbon orbiting the glass bevel
    const primaryBoost = 0.72 + 0.28 * Math.sin(flowAngle - 0.6);
    drawRimSweep(flowAngle, 1.55, p.sweepSecondary, 0.052, (isDark ? 0.36 : 0.30) * primaryBoost);
    drawRimSweep(flowAngle, 1.25, p.sweepPrimary, 0.024, (isDark ? 0.78 : 0.86) * primaryBoost);
    // Counter-orbit secondary chromatic reflection arc on the opposite side of the glass sphere
    drawRimSweep(flowAngle + Math.PI, 1.18, p.sweepSecondary, 0.022, isDark ? 0.58 : 0.48);

    // Subtle moving optical glint riding near the leading crest of the orbital light sweep
    const tipAngle = flowAngle + 0.36;
    const tipX = cx + Math.cos(tipAngle) * rimR;
    const tipY = cy + Math.sin(tipAngle) * rimR;
    drawCrystalStar(
      ctx,
      tipX,
      tipY,
      Math.max(2.2, w * 0.042),
      tipAngle * 0.5,
      '#FFFFFF',
      (isDark ? 0.92 : 0.84) * primaryBoost,
    );
  }

  // ── 3. Dynamic Twinkling Crystal Starlight & Stardust (动态星光) ──
  // Carefully placed in crystal crown & liquid crest zones so stars NEVER overlap speed figures
  const stars = [
    // Upper-left studio crystal crown star (cleanly above readout even on hover)
    { nx: -0.44, ny: -0.71, rMul: 0.045, freq: 1.9, offset: 0.2, accent: false, minSize: 48 },
    // Upper-right crystal crown companion star
    { nx: 0.46, ny: -0.70, rMul: 0.036, freq: 2.35, offset: 1.9, accent: true, minSize: 48 },
    // Lower-right liquid crest sparkle (glints along the silk wave!)
    { nx: 0.49, ny: 0.54, rMul: 0.045, freq: 2.65, offset: 3.1, accent: true, minSize: 48 },
    // Lower-left liquid crest sparkle
    { nx: -0.46, ny: 0.59, rMul: 0.039, freq: 2.15, offset: 4.5, accent: false, minSize: 80 },
    // Far right bevel micro-twinkle
    { nx: 0.79, ny: 0.16, rMul: 0.031, freq: 2.9, offset: 2.4, accent: false, minSize: 96 },
    // Far left bevel micro-twinkle
    { nx: -0.79, ny: 0.22, rMul: 0.030, freq: 2.5, offset: 5.2, accent: true, minSize: 112 },
  ];

  const starSpeedMul = 0.75 + energy * 0.75;
  for (let i = 0; i < stars.length; i++) {
    const s = stars[i];
    if (logicalSize < s.minSize) continue;
    if (!live && i > 0) continue; // Offline keeps one calm crystal glint

    const twinkle = live
      ? 0.22 + 0.78 * Math.pow(0.5 + 0.5 * Math.sin(sparkleTime * s.freq * starSpeedMul + s.offset), 2.4)
      : 0.48;
    const driftY = live ? Math.sin(sparkleTime * 1.15 + s.offset) * r * 0.025 : 0;
    const sx = cx + s.nx * r;
    const sy = cy + s.ny * r + driftY;
    const sr = Math.max(2.1, w * s.rMul * (0.72 + 0.34 * twinkle));
    const rot = live ? Math.sin(sparkleTime * 0.65 + s.offset) * 0.24 : 0;
    const color = s.accent ? p.starAccent : p.starPrimary;
    const alpha = twinkle * (isDark ? 0.94 : 0.88);
    drawCrystalStar(ctx, sx, sy, sr, rot, color, alpha);
  }

  // Ultra-fine drifting crystalline stardust motes inside the lower liquid glow
  if (live && logicalSize >= 80) {
    const moteCount = logicalSize >= 112 ? 5 : 3;
    for (let i = 0; i < moteCount; i++) {
      const t = sparkleTime * (0.65 + i * 0.14) * starSpeedMul + i * 1.7;
      const mx = cx + Math.cos(t * 0.7 + i * 2.1) * r * 0.58;
      const my = baseY + r * 0.12 + Math.sin(t * 0.9 + i) * r * 0.18;
      const pulse = Math.pow(0.5 + 0.5 * Math.sin(t * 2.1), 2.0);
      ctx.beginPath();
      ctx.arc(mx, my, Math.max(0.85, w * 0.0065), 0, Math.PI * 2);
      ctx.fillStyle = i % 2 === 0 ? p.starPrimary : p.starAccent;
      ctx.globalAlpha = pulse * (isDark ? 0.76 : 0.65);
      ctx.fill();
    }
    ctx.globalAlpha = 1;
  }

  ctx.restore();
}
