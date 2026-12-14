import { BRAND_ICONS, type BrandIconTuple } from '$lib/features/mobile-v2/brand-icons-data';

export type BrandIconId = string;

export interface BrandIconEntry {
  id: BrandIconId;
  hex: string;
  path: string;
}

export interface BrandToneStyle {
  isNeutral: boolean;
  lightFg: string;
  darkFg: string;
  lightBg: string;
  darkBg: string;
}

export interface ConnectionFallbackVisual {
  kind: 'ip' | 'initial' | 'globe';
  glyph: string;
  toneIndex: number;
}

/**
 * Built-in patches for high-profile brands removed from simple-icons v14+
 * for trademark reasons (plus generic crypto emblem). All paths are offline
 * 24x24 geometric vectors with zero external URLs.
 */
export const BRAND_ICON_PATCHES: Readonly<Record<string, BrandIconTuple>> = {
  openai: [
    '000000',
    'M22.282 9.821a5.985 5.985 0 0 0-.516-4.91 6.046 6.046 0 0 0-6.51-2.9A6.065 6.065 0 0 0 4.981 4.18a5.985 5.985 0 0 0-3.998 2.9 6.046 6.046 0 0 0 .743 7.097 5.98 5.98 0 0 0 .51 4.911 6.051 6.051 0 0 0 6.515 2.9A5.985 5.985 0 0 0 13.26 24a6.056 6.056 0 0 0 5.772-4.206 5.99 5.99 0 0 0 3.997-2.9 6.056 6.056 0 0 0-.747-7.073ZM13.26 22.43a4.476 4.476 0 0 1-2.876-1.04l.141-.081 4.779-2.758a.795.795 0 0 0 .392-.681v-6.737l2.02 1.168a.071.071 0 0 1 .038.052v5.583a4.504 4.504 0 0 1-4.494 4.494ZM3.6 18.304a4.47 4.47 0 0 1-.535-3.014l.142.085 4.783 2.759a.771.771 0 0 0 .78 0l5.843-3.369v2.332a.08.08 0 0 1-.033.062L9.74 19.95a4.5 4.5 0 0 1-6.14-1.646ZM2.34 7.896a4.485 4.485 0 0 1 2.366-1.973V11.6a.766.766 0 0 0 .388.676l5.815 3.355-2.02 1.168a.076.076 0 0 1-.071 0l-4.83-2.786A4.504 4.504 0 0 1 2.34 7.872Zm16.597 3.855-5.833-3.387L15.119 7.2a.076.076 0 0 1 .071 0l4.83 2.791a4.494 4.494 0 0 1-.676 8.105v-5.678a.79.79 0 0 0-.407-.667Zm2.01-3.023-.141-.085-4.774-2.782a.776.776 0 0 0-.785 0L9.409 9.23V6.897a.066.066 0 0 1 .028-.061l4.83-2.787a4.5 4.5 0 0 1 6.68 4.66Zm-12.64 4.135-2.02-1.164a.08.08 0 0 1-.038-.057V6.075a4.5 4.5 0 0 1 7.375-3.453l-.142.08-4.778 2.758a.795.795 0 0 0-.393.681Zm1.097-2.365 2.602-1.5 2.607 1.5v2.999l-2.597 1.5-2.607-1.5Z',
  ],
  microsoft: [
    '0078D4',
    'M2 2h9.2v9.2H2V2Zm10.8 0H22v9.2h-9.2V2ZM2 12.8h9.2V22H2v-9.2Zm10.8 0H22V22h-9.2v-9.2Z',
  ],
  amazon: [
    'FF9900',
    'M13.96 10.6c-.56.07-1.17.13-1.76.24-.95.18-1.64.56-1.64 1.38 0 .74.54 1.18 1.28 1.18.96 0 1.75-.55 2.12-1.45v-1.35Zm2.52 3.27c-.12.11-.29.12-.43.05-.6-.5-.71-.73-1.04-1.2-.99 1.01-1.7 1.32-2.99 1.32-1.53 0-2.72-.94-2.72-2.83 0-1.47.8-2.47 1.94-2.96.98-.43 2.36-.51 3.41-.63v-.23c0-.43.03-.94-.22-1.31-.22-.34-.65-.48-1.03-.48-.7 0-1.32.36-1.47 1.1-.03.16-.15.32-.31.33l-1.76-.19c-.15-.03-.31-.15-.27-.38.41-2.16 2.36-2.81 4.1-2.81.89 0 2.06.24 2.76.91.89.83.81 1.94.81 3.15v2.85c0 .86.36 1.23.69 1.7.12.17.14.37-.01.49-.37.31-1.04.89-1.4 1.21l-.06-.09Zm3.67 3.01c-2.29 1.69-5.61 2.59-8.47 2.59-4.01 0-7.62-1.48-10.35-3.95-.21-.19-.02-.46.23-.31 2.95 1.72 6.6 2.75 10.37 2.75 2.54 0 5.34-.53 7.91-1.62.39-.17.71.26.31.54Zm.96-1.1c-.29-.37-1.93-.18-2.66-.09-.22.03-.26-.17-.06-.31 1.3-.92 3.44-.65 3.69-.34.25.31-.07 2.45-1.29 3.47-.19.16-.37.07-.29-.13.28-.69.9-2.23.61-2.6Z',
  ],
  disney: [
    '113CCF',
    'M20.2 12.7c-.2-3.4-3.7-6.1-8.5-6.1-1.5 0-3 .3-4.3.7-.4.1-.6.5-.5.9.1.4.5.6.9.5 1.1-.4 2.4-.6 3.7-.6 3.8 0 6.6 2 6.8 4.6.2 2.4-1.9 4.5-5.3 4.8v-6.9c0-.4-.3-.8-.8-.8-.4 0-.8.3-.8.8v7c-2.1-.1-3.9-.8-4.9-1.7-.3-.3-.8-.3-1.1 0-.3.3-.3.8 0 1.1 1.4 1.3 3.6 2.1 6 2.2v1c0 .4.3.8.8.8.4 0 .8-.3.8-.8v-1.1c4.5-.4 7.6-3.1 7.2-6.4ZM4.2 10.8c2.6-3.7 6.9-5.8 11.4-5.4 1.4.1 2.8.5 4 1.1.4.2.8 0 1-.4.2-.4 0-.8-.4-1-1.4-.7-2.9-1.1-4.5-1.2-5.1-.5-10 1.9-12.9 6.1-.2.3-.1.8.2 1 .4.2.9.1 1.2-.2Z',
  ],
  linkedin: [
    '0A66C2',
    'M20.45 2H3.55A1.55 1.55 0 0 0 2 3.55v16.9A1.55 1.55 0 0 0 3.55 22h16.9A1.55 1.55 0 0 0 22 20.45V3.55A1.55 1.55 0 0 0 20.45 2ZM8.06 18.88H5.11V9.41h2.95v9.47ZM6.58 8.11a1.71 1.71 0 1 1 0-3.42 1.71 1.71 0 0 1 0 3.42Zm12.3 10.77h-2.94v-4.61c0-1.1-.02-2.51-1.53-2.51-1.53 0-1.77 1.2-1.77 2.43v4.69H9.7V9.41h2.82v1.29h.04c.39-.75 1.36-1.53 2.79-1.53 2.98 0 3.53 1.96 3.53 4.52v5.19Z',
  ],
  adobe: [
    'FF0000',
    'M14.58 3H22v18l-7.42-18ZM9.42 3H2v18L9.42 3ZM12 9.63 16.73 21h-3.1l-1.42-3.6H8.78L12 9.63Z',
  ],
  slack: [
    '4A154B',
    'M6.19 14.52a2.1 2.1 0 1 1-2.1-2.1h2.1v2.1Zm1.06 0a2.1 2.1 0 1 1 4.2 0v5.27a2.1 2.1 0 1 1-4.2 0v-5.27ZM9.35 6.19a2.1 2.1 0 1 1 2.1-2.1v2.1h-2.1Zm0 1.06a2.1 2.1 0 1 1 0 4.2H4.08a2.1 2.1 0 1 1 0-4.2h5.27Zm8.46 2.1a2.1 2.1 0 1 1 2.1 2.1h-2.1v-2.1Zm-1.06 0a2.1 2.1 0 1 1-4.2 0V4.08a2.1 2.1 0 1 1 4.2 0v5.27Zm-2.1 8.46a2.1 2.1 0 1 1-2.1 2.1v-2.1h2.1Zm0-1.06a2.1 2.1 0 1 1 0-4.2h5.27a2.1 2.1 0 1 1 0 4.2h-5.27Z',
  ],
  crypto: [
    'F7931A',
    'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm3.93 11.43c-.22 1.48-1.3 2.15-2.75 2.28v1.69h-1.22v-1.64h-.95v1.64H9.8v-1.64H7.9v-1.3h1.02c.36 0 .48-.15.48-.37V9.85c0-.23-.13-.39-.5-.39H7.9V8.16h1.9V6.52h1.21v1.6h.95v-1.6h1.22v1.66c1.27.15 2.27.7 2.43 1.98.11.86-.24 1.54-.95 1.88.97.3 1.44 1.05 1.27 2.39Zm-4.8-3.98v1.96h1.41c.76 0 1.3-.32 1.3-.98 0-.68-.52-.98-1.3-.98h-1.41Zm1.74 4.97c.87 0 1.46-.37 1.46-1.1 0-.75-.59-1.08-1.46-1.08h-1.74v2.18h1.74Z',
  ],
};

/** Total offline brands available (simple-icons A1 index + trademark patches). */
export const TOTAL_OFFLINE_BRAND_COUNT =
  Object.keys(BRAND_ICONS).length + Object.keys(BRAND_ICON_PATCHES).length;

/** Map compatibility alias IDs to their underlying registry tuple key. */
const CANONICAL_TUPLE_KEY: Readonly<Record<string, string>> = {
  chrome: 'googlechrome',
  anthropic: 'claude',
};

export function getBrandIconEntry(id?: string | null): BrandIconEntry | null {
  if (!id) return null;
  const key = id.trim().toLowerCase();
  if (!key) return null;
  const patch = BRAND_ICON_PATCHES[key];
  if (patch) return { id: key, hex: patch[0], path: patch[1] };
  const mappedKey = CANONICAL_TUPLE_KEY[key] ?? key;
  const tuple = BRAND_ICONS[mappedKey];
  if (tuple) return { id: key, hex: tuple[0], path: tuple[1] };
  return null;
}

export function hasBrandIcon(id?: string | null): boolean {
  return getBrandIconEntry(id) !== null;
}

// --- WCAG Relative Luminance & Auto Light/Dark Brand Surface Calculator ---

function srgbChannelToLinear(c: number): number {
  return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
}

function relativeLuminanceRgb(r: number, g: number, b: number): number {
  return (
    0.2126 * srgbChannelToLinear(r) +
    0.7152 * srgbChannelToLinear(g) +
    0.0722 * srgbChannelToLinear(b)
  );
}

function contrastRatio(lum1: number, lum2: number): number {
  const hi = Math.max(lum1, lum2);
  const lo = Math.min(lum1, lum2);
  return (hi + 0.05) / (lo + 0.05);
}

function hexToRgbUnit(hex: string): [number, number, number] {
  const clean = hex.replace(/^#/, '');
  const n = Number.parseInt(clean, 16);
  if (!Number.isFinite(n)) return [0, 0, 0];
  return [((n >> 16) & 255) / 255, ((n >> 8) & 255) / 255, (n & 255) / 255];
}

function rgbUnitToHsl(r: number, g: number, b: number): [number, number, number] {
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const l = (max + min) / 2;
  if (max === min) return [0, 0, l];
  const d = max - min;
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min);
  let h = 0;
  if (max === r) h = (g - b) / d + (g < b ? 6 : 0);
  else if (max === g) h = (b - r) / d + 2;
  else h = (r - g) / d + 4;
  return [h * 60, s, l];
}

function hslToRgbUnit(h: number, s: number, l: number): [number, number, number] {
  const c = (1 - Math.abs(2 * l - 1)) * s;
  const hp = (((h % 360) + 360) % 360) / 60;
  const x = c * (1 - Math.abs((hp % 2) - 1));
  let r = 0;
  let g = 0;
  let b = 0;
  if (hp < 1) [r, g, b] = [c, x, 0];
  else if (hp < 2) [r, g, b] = [x, c, 0];
  else if (hp < 3) [r, g, b] = [0, c, x];
  else if (hp < 4) [r, g, b] = [0, x, c];
  else if (hp < 5) [r, g, b] = [x, 0, c];
  else [r, g, b] = [c, 0, x];
  const m = l - c / 2;
  return [r + m, g + m, b + m];
}

function rgbUnitToHex(r: number, g: number, b: number): string {
  const toByte = (v: number) =>
    Math.max(0, Math.min(255, Math.round(v * 255)))
      .toString(16)
      .padStart(2, '0');
  return `#${toByte(r)}${toByte(g)}${toByte(b)}`.toUpperCase();
}

const brandToneCache = new Map<string, BrandToneStyle>();
const LIGHT_CARD_LUM = relativeLuminanceRgb(0.96, 0.965, 0.975);
const DARK_CARD_LUM = relativeLuminanceRgb(0.125, 0.133, 0.15);

/**
 * Automatically derives light & dark high-contrast foreground and soft tinted
 * tile backgrounds from any brand hex using WCAG relative luminance.
 * Near-black / near-white / desaturated brands stay theme-adaptive neutral.
 */
export function computeBrandToneStyle(hex: string): BrandToneStyle {
  const key = (hex || '').replace(/^#/, '').toUpperCase();
  const cached = brandToneCache.get(key);
  if (cached) return cached;

  const [r, g, b] = hexToRgbUnit(key);
  const [h, s, l] = rgbUnitToHsl(r, g, b);
  const lum = relativeLuminanceRgb(r, g, b);

  if (s < 0.14 || lum < 0.025 || lum > 0.9) {
    const neutral: BrandToneStyle = {
      isNeutral: true,
      lightFg: 'var(--m-text)',
      darkFg: 'var(--m-text)',
      lightBg: 'var(--m-fill)',
      darkBg: 'var(--m-fill)',
    };
    brandToneCache.set(key, neutral);
    return neutral;
  }

  // Light foreground: ensure >= 3.8:1 contrast against light surface
  let lightL = l;
  let lightS = Math.min(s, 0.9);
  let [lr, lg, lb] = hslToRgbUnit(h, lightS, lightL);
  while (contrastRatio(relativeLuminanceRgb(lr, lg, lb), LIGHT_CARD_LUM) < 3.8 && lightL > 0.2) {
    lightL = Math.max(0.2, lightL - 0.04);
    lightS = Math.min(0.92, lightS + 0.02);
    [lr, lg, lb] = hslToRgbUnit(h, lightS, lightL);
  }
  const lightFg = rgbUnitToHex(lr, lg, lb);

  // Dark foreground: ensure >= 4.6:1 contrast against dark card surface
  let darkL = Math.max(l, 0.56);
  let darkS = Math.min(s, 0.85);
  let [dr, dg, db] = hslToRgbUnit(h, darkS, darkL);
  while (contrastRatio(relativeLuminanceRgb(dr, dg, db), DARK_CARD_LUM) < 4.6 && darkL < 0.82) {
    darkL = Math.min(0.82, darkL + 0.035);
    [dr, dg, db] = hslToRgbUnit(h, darkS, darkL);
  }
  const darkFg = rgbUnitToHex(dr, dg, db);

  const style: BrandToneStyle = {
    isNeutral: false,
    lightFg,
    darkFg,
    lightBg: `color-mix(in srgb, ${lightFg} 12%, var(--m-card))`,
    darkBg: `color-mix(in srgb, ${darkFg} 20%, var(--m-card))`,
  };
  brandToneCache.set(key, style);
  return style;
}

// --- Shared Host / Process / Display-Name Normalization & Matching ---

const MULTI_PART_TLDS = new Set([
  'co.uk',
  'org.uk',
  'com.cn',
  'net.cn',
  'org.cn',
  'gov.cn',
  'com.hk',
  'co.jp',
  'ne.jp',
  'com.tw',
  'com.sg',
  'com.au',
  'co.kr',
  'com.br',
]);

export function isIpAddressHost(host: string): boolean {
  const cleaned = host.trim().replace(/^\[|\]$/g, '');
  if (/^\d{1,3}(?:\.\d{1,3}){3}$/.test(cleaned)) return true;
  if (cleaned.includes(':') && /^[0-9a-fA-F:]+$/.test(cleaned)) return true;
  return false;
}

/**
 * Exact/suffix domain alias table for CDN hosts, shorteners, regional domains,
 * and services whose domain differs from their canonical brand slug.
 */
const HOST_SUFFIX_ALIASES: Readonly<Record<string, BrandIconId>> = {
  // Video, Streaming & Music
  'youtube.com': 'youtube',
  'youtu.be': 'youtube',
  'googlevideo.com': 'youtube',
  'ytimg.com': 'youtube',
  'youtube-nocookie.com': 'youtube',
  'music.youtube.com': 'youtubemusic',
  'bilibili.com': 'bilibili',
  'b23.tv': 'bilibili',
  'hdslb.com': 'bilibili',
  'bilivideo.com': 'bilibili',
  'bilivideo.cn': 'bilibili',
  'acgvideo.com': 'bilibili',
  'tiktok.com': 'tiktok',
  'tiktokv.com': 'tiktok',
  'tiktokcdn.com': 'tiktok',
  'tiktokcdn-us.com': 'tiktok',
  'musical.ly': 'tiktok',
  'douyin.com': 'tiktok',
  'iesdouyin.com': 'tiktok',
  'douyinpic.com': 'tiktok',
  'douyinvod.com': 'tiktok',
  'bytedance.com': 'bytedance',
  'byteimg.com': 'bytedance',
  'bytetos.com': 'bytedance',
  'netflix.com': 'netflix',
  'nflxvideo.net': 'netflix',
  'nflxso.net': 'netflix',
  'nflximg.net': 'netflix',
  'nflxext.com': 'netflix',
  'spotify.com': 'spotify',
  'scdn.co': 'spotify',
  'spotifycdn.com': 'spotify',
  'spoti.fi': 'spotify',
  'twitch.tv': 'twitch',
  'ttvnw.net': 'twitch',
  'jtvnw.net': 'twitch',
  'disneyplus.com': 'disney',
  'disney.com': 'disney',
  'bamgrid.com': 'disney',
  'dssott.com': 'disney',
  'hbomax.com': 'hbo',
  'hbo.com': 'hbo',
  'music.apple.com': 'applemusic',
  'music.163.com': 'neteasecloudmusic',
  '126.net': 'neteasecloudmusic',
  'kuaishou.com': 'kuaishou',
  'kwimgs.com': 'kuaishou',
  'nicovideo.jp': 'niconico',
  // AI & LLM
  'openai.com': 'openai',
  'chatgpt.com': 'openai',
  'oaistatic.com': 'openai',
  'oaiusercontent.com': 'openai',
  'anthropic.com': 'anthropic',
  'claude.ai': 'anthropic',
  'claude.com': 'anthropic',
  'deepseek.com': 'deepseek',
  'gemini.google.com': 'googlegemini',
  'aistudio.google.com': 'googlegemini',
  'perplexity.ai': 'perplexity',
  'huggingface.co': 'huggingface',
  'hf.co': 'huggingface',
  'cursor.sh': 'cursor',
  'cursor.com': 'cursor',
  'mistral.ai': 'mistralai',
  'notebooklm.google.com': 'notebooklm',
  // Social & Messaging
  'telegram.org': 'telegram',
  'telegram.me': 'telegram',
  't.me': 'telegram',
  'telegra.ph': 'telegram',
  'tdesktop.com': 'telegram',
  'telesco.pe': 'telegram',
  'discord.com': 'discord',
  'discordapp.com': 'discord',
  'discord.gg': 'discord',
  'discordapp.net': 'discord',
  'discord.media': 'discord',
  'whatsapp.com': 'whatsapp',
  'whatsapp.net': 'whatsapp',
  'wa.me': 'whatsapp',
  'instagram.com': 'instagram',
  'cdninstagram.com': 'instagram',
  'ig.me': 'instagram',
  'facebook.com': 'facebook',
  'fb.com': 'facebook',
  'fbcdn.net': 'facebook',
  'messenger.com': 'messenger',
  'x.com': 'x',
  'twitter.com': 'x',
  'twimg.com': 'x',
  't.co': 'x',
  'reddit.com': 'reddit',
  'redd.it': 'reddit',
  'redditstatic.com': 'reddit',
  'redditmedia.com': 'reddit',
  'bsky.app': 'bluesky',
  'bsky.social': 'bluesky',
  'weixin.qq.com': 'wechat',
  'wx.qq.com': 'wechat',
  'wechat.com': 'wechat',
  'mmbiz.qpic.cn': 'wechat',
  'res.wx.qq.com': 'wechat',
  'servicewechat.com': 'wechat',
  'qq.com': 'qq',
  'gtimg.cn': 'qq',
  'qpic.cn': 'qq',
  'weibo.com': 'sinaweibo',
  'weibo.cn': 'sinaweibo',
  'weibocdn.com': 'sinaweibo',
  'sinaimg.cn': 'sinaweibo',
  'xiaohongshu.com': 'xiaohongshu',
  'xhscdn.com': 'xiaohongshu',
  'zhihu.com': 'zhihu',
  'zhimg.com': 'zhihu',
  'douban.com': 'douban',
  'doubanio.com': 'douban',
  'line.me': 'line',
  'line-scdn.net': 'line',
  'naver.jp': 'line',
  'linkedin.com': 'linkedin',
  'licdn.com': 'linkedin',
  'slack.com': 'slack',
  'slack-edge.com': 'slack',
  'slack-msgs.com': 'slack',
  // Big Tech, Search & OS
  'mail.google.com': 'gmail',
  'gmail.com': 'gmail',
  'drive.google.com': 'googledrive',
  'photos.google.com': 'googlephotos',
  'maps.google.com': 'googlemaps',
  'play.google.com': 'googleplay',
  'cloud.google.com': 'googlecloud',
  'meet.google.com': 'googlemeet',
  'docs.google.com': 'googledocs',
  'sheets.google.com': 'googlesheets',
  'calendar.google.com': 'googlecalendar',
  'translate.google.com': 'googletranslate',
  'scholar.google.com': 'googlescholar',
  'google.com': 'google',
  'googleapis.com': 'google',
  'gstatic.com': 'google',
  'googleusercontent.com': 'google',
  'g.co': 'google',
  'icloud.com': 'icloud',
  'icloud-content.com': 'icloud',
  'apps.apple.com': 'appstore',
  'apple.com': 'apple',
  'mzstatic.com': 'apple',
  'cdn-apple.com': 'apple',
  'microsoft.com': 'microsoft',
  'live.com': 'microsoft',
  'office.com': 'microsoft',
  'office365.com': 'microsoft',
  'outlook.com': 'microsoft',
  'bing.com': 'microsoft',
  'msn.com': 'microsoft',
  'azure.com': 'microsoft',
  'msedge.net': 'microsoft',
  'windows.com': 'microsoft',
  'windowsupdate.com': 'microsoft',
  'amazon.com': 'amazon',
  'amazonaws.com': 'amazon',
  'cloudfront.net': 'amazon',
  'primevideo.com': 'amazon',
  'amzn.to': 'amazon',
  'adobe.com': 'adobe',
  'adobe.io': 'adobe',
  'adobelogin.com': 'adobe',
  'baidu.com': 'baidu',
  'bdstatic.com': 'baidu',
  'bcebos.com': 'baidu',
  'mi.com': 'xiaomi',
  'xiaomi.com': 'xiaomi',
  'miui.com': 'xiaomi',
  'huawei.com': 'huawei',
  'hicloud.com': 'huawei',
  // Dev, Cloud & Infra
  'github.com': 'github',
  'githubusercontent.com': 'github',
  'github.io': 'github',
  'githubassets.com': 'github',
  'github.dev': 'github',
  'docker.com': 'docker',
  'docker.io': 'docker',
  'cloudflare.com': 'cloudflare',
  'cloudflareinsights.com': 'cloudflare',
  'workers.dev': 'cloudflare',
  'pages.dev': 'cloudflare',
  'aliyun.com': 'alibabacloud',
  'aliyuncs.com': 'alibabacloud',
  'npmjs.org': 'npm',
  'npmjs.com': 'npm',
  'pypi.org': 'pypi',
  'pythonhosted.org': 'pypi',
  'crates.io': 'rust',
  'rust-lang.org': 'rust',
  'nodejs.org': 'nodedotjs',
  'vuejs.org': 'vuedotjs',
  'nextjs.org': 'nextdotjs',
  'deno.land': 'deno',
  'deno.com': 'deno',
  'bun.sh': 'bun',
  'golang.org': 'go',
  'go.dev': 'go',
  'fly.io': 'flydotio',
  'dev.to': 'devdotto',
  'stackoverflow.com': 'stackoverflow',
  'sstatic.net': 'stackoverflow',
  'notion.so': 'notion',
  'notion.site': 'notion',
  'dropboxusercontent.com': 'dropbox',
  'proton.me': 'proton',
  'protonmail.com': 'protonmail',
  'protonvpn.com': 'protonvpn',
  'zoom.us': 'zoom',
  // Gaming
  'steampowered.com': 'steam',
  'steamcommunity.com': 'steam',
  'steamstatic.com': 'steam',
  'steamcontent.com': 'steam',
  'epicgames.com': 'epicgames',
  'playstation.com': 'playstation',
  'playstation.net': 'playstation',
  'riotgames.com': 'riotgames',
  'riotcdn.net': 'riotgames',
  'battle.net': 'battledotnet',
  'blizzard.com': 'battledotnet',
  'ubi.com': 'ubisoft',
  'gog.com': 'gogdotcom',
  'itch.io': 'itchdotio',
  'chess.com': 'chessdotcom',
  // Payment, E-Commerce & Travel
  'paypal.com': 'paypal',
  'paypalobjects.com': 'paypal',
  'alipay.com': 'alipay',
  'alipayobjects.com': 'alipay',
  'taobao.com': 'taobao',
  'tmall.com': 'taobao',
  'alicdn.com': 'taobao',
  'tbcdn.cn': 'taobao',
  'alibaba.com': 'alibabadotcom',
  'meituan.com': 'meituan',
  'sankuai.com': 'meituan',
  'booking.com': 'bookingdotcom',
  'last.fm': 'lastdotfm',
  'bunny.net': 'bunnydotnet',
  // Crypto
  'binance.com': 'binance',
  'bnbstatic.com': 'binance',
  'okx.com': 'okx',
  'okex.com': 'okx',
  'coinbase.com': 'coinbase',
};

/** High-frequency known package/process name mappings for accurate brand + display name. */
const PROCESS_EXACT_MATCHERS: ReadonlyArray<{
  iconId: BrandIconId;
  displayName: string;
  pattern: RegExp;
}> = [
  { iconId: 'youtube', displayName: 'YouTube', pattern: /(?:^|[._\-\s/])(com\.google\.android\.youtube|youtube)(?:$|[._\-\s/])/i },
  { iconId: 'instagram', displayName: 'Instagram', pattern: /(?:^|[._\-\s/])(com\.instagram\.android|instagram)(?:$|[._\-\s/])/i },
  { iconId: 'chrome', displayName: 'Chrome', pattern: /(?:^|[._\-\s/])(com\.android\.chrome|chrome|chromium)(?:$|[._\-\s/])/i },
  { iconId: 'telegram', displayName: 'Telegram', pattern: /(?:^|[._\-\s/])(org\.telegram\.messenger|org\.telegram\.plus|nekogram|telegram)(?:$|[._\-\s/])/i },
  { iconId: 'github', displayName: 'GitHub', pattern: /(?:^|[._\-\s/])(com\.github\.android|github)(?:$|[._\-\s/])/i },
  { iconId: 'discord', displayName: 'Discord', pattern: /(?:^|[._\-\s/])(com\.discord|discord)(?:$|[._\-\s/])/i },
  { iconId: 'netflix', displayName: 'Netflix', pattern: /(?:^|[._\-\s/])(com\.netflix\.mediaclient|netflix)(?:$|[._\-\s/])/i },
  { iconId: 'spotify', displayName: 'Spotify', pattern: /(?:^|[._\-\s/])(com\.spotify\.music|spotify)(?:$|[._\-\s/])/i },
  { iconId: 'whatsapp', displayName: 'WhatsApp', pattern: /(?:^|[._\-\s/])(com\.whatsapp|whatsapp)(?:$|[._\-\s/])/i },
  { iconId: 'openai', displayName: 'OpenAI', pattern: /(?:^|[._\-\s/])(com\.openai\.chatgpt|openai|chatgpt)(?:$|[._\-\s/])/i },
  { iconId: 'anthropic', displayName: 'Claude', pattern: /(?:^|[._\-\s/])(com\.anthropic\.claude|anthropic|claude)(?:$|[._\-\s/])/i },
  { iconId: 'deepseek', displayName: 'DeepSeek', pattern: /(?:^|[._\-\s/])(com\.deepseek\.chat|deepseek)(?:$|[._\-\s/])/i },
  { iconId: 'x', displayName: 'X', pattern: /(?:^|[._\-\s/])(com\.twitter\.android|twitter)(?:$|[._\-\s/])/i },
  { iconId: 'google', displayName: 'Google', pattern: /(?:^|[._\-\s/])(com\.google\.android\.googlequicksearchbox|com\.google\.android\.gm)(?:$|[._\-\s/])/i },
  { iconId: 'microsoft', displayName: 'Microsoft', pattern: /(?:^|[._\-\s/])(com\.microsoft\.office|com\.microsoft\.teams|onedrive|outlook)(?:$|[._\-\s/])/i },
  { iconId: 'apple', displayName: 'Apple', pattern: /(?:^|[._\-\s/])(com\.apple\.android\.music|icloud)(?:$|[._\-\s/])/i },
  { iconId: 'cloudflare', displayName: 'Cloudflare', pattern: /(?:^|[._\-\s/])(com\.cloudflare\.onedotonedotonedotone|cloudflare)(?:$|[._\-\s/])/i },
  { iconId: 'amazon', displayName: 'Amazon', pattern: /(?:^|[._\-\s/])(com\.amazon\.mshop\.android\.shopping|amazon)(?:$|[._\-\s/])/i },
  { iconId: 'wechat', displayName: '微信', pattern: /(?:^|[._\-\s/])(com\.tencent\.mm|wechat)(?:$|[._\-\s/])/i },
  { iconId: 'qq', displayName: 'QQ', pattern: /(?:^|[._\-\s/])(com\.tencent\.mobileqq)(?:$|[._\-\s/])/i },
  { iconId: 'bilibili', displayName: 'Bilibili', pattern: /(?:^|[._\-\s/])(tv\.danmaku\.bili|com\.bilibili\.app\.in|bilibili)(?:$|[._\-\s/])/i },
  { iconId: 'tiktok', displayName: 'TikTok', pattern: /(?:^|[._\-\s/])(com\.zhiliaoapp\.musically|com\.ss\.android\.ugc\.trill|com\.ss\.android\.ugc\.aweme|tiktok)(?:$|[._\-\s/])/i },
  { iconId: 'alipay', displayName: '支付宝', pattern: /(?:^|[._\-\s/])(com\.eg\.android\.alipaygphone|alipay)(?:$|[._\-\s/])/i },
  { iconId: 'taobao', displayName: '淘宝', pattern: /(?:^|[._\-\s/])(com\.taobao\.taobao|taobao)(?:$|[._\-\s/])/i },
  { iconId: 'xiaohongshu', displayName: '小红书', pattern: /(?:^|[._\-\s/])(com\.xingin\.xhs|xiaohongshu)(?:$|[._\-\s/])/i },
  { iconId: 'sinaweibo', displayName: '微博', pattern: /(?:^|[._\-\s/])(com\.sina\.weibo|weibo)(?:$|[._\-\s/])/i },
  { iconId: 'zhihu', displayName: '知乎', pattern: /(?:^|[._\-\s/])(com\.zhihu\.android|zhihu)(?:$|[._\-\s/])/i },
  { iconId: 'steam', displayName: 'Steam', pattern: /(?:^|[._\-\s/])(com\.valvesoftware\.android\.steam|steam)(?:$|[._\-\s/])/i },
  { iconId: 'reddit', displayName: 'Reddit', pattern: /(?:^|[._\-\s/])(com\.reddit\.frontpage|reddit)(?:$|[._\-\s/])/i },
  { iconId: 'twitch', displayName: 'Twitch', pattern: /(?:^|[._\-\s/])(tv\.twitch\.android\.app|twitch)(?:$|[._\-\s/])/i },
  { iconId: 'paypal', displayName: 'PayPal', pattern: /(?:^|[._\-\s/])(com\.paypal\.android|paypal)(?:$|[._\-\s/])/i },
  { iconId: 'binance', displayName: 'Binance', pattern: /(?:^|[._\-\s/])(com\.binance\.dev|binance)(?:$|[._\-\s/])/i },
  { iconId: 'okx', displayName: 'OKX', pattern: /(?:^|[._\-\s/])(com\.okinc\.okex|okx)(?:$|[._\-\s/])/i },
  { iconId: 'docker', displayName: 'Docker', pattern: /(?:^|[._\-\s/])(docker|dockerd)(?:$|[._\-\s/])/i },
  { iconId: 'slack', displayName: 'Slack', pattern: /(?:^|[._\-\s/])(com\.slack|slack)(?:$|[._\-\s/])/i },
  { iconId: 'linkedin', displayName: 'LinkedIn', pattern: /(?:^|[._\-\s/])(com\.linkedin\.android|linkedin)(?:$|[._\-\s/])/i },
  { iconId: 'disney', displayName: 'Disney+', pattern: /(?:^|[._\-\s/])(com\.disney\.disneyplus|disneyplus)(?:$|[._\-\s/])/i },
];

const PACKAGE_STOP_SEGMENTS = new Set([
  'com',
  'org',
  'net',
  'io',
  'co',
  'tv',
  'me',
  'cn',
  'jp',
  'app',
  'android',
  'mobile',
  'client',
  'messenger',
  'music',
  'video',
  'chat',
  'official',
  'global',
  'lite',
  'pro',
  'beta',
  'dev',
  'exe',
  'bin',
  'helper',
  'service',
  'daemon',
  'browser',
  'play',
  'frontpage',
  'shopping',
  'community',
  'mediaclient',
  'in',
  'gp',
  'www',
  'usr',
  'local',
  'opt',
  'applications',
  'contents',
  'macos',
]);

/**
 * Bilingual phrase aliases for policy group names and free-form labels.
 * Evaluated by earliest match index so composite names like "Claude & Anthropic"
 * or "Telegram & Discord" pick their leading brand naturally.
 */
const NAME_PHRASE_ALIASES: ReadonlyArray<{ pattern: RegExp; iconId: BrandIconId }> = [
  // Multi-word / specific services first
  { pattern: /youtube\s*music|油管音乐/i, iconId: 'youtubemusic' },
  { pattern: /apple\s*music/i, iconId: 'applemusic' },
  { pattern: /google\s*drive/i, iconId: 'googledrive' },
  { pattern: /google\s*cloud|\bgcp\b/i, iconId: 'googlecloud' },
  { pattern: /google\s*play/i, iconId: 'googleplay' },
  { pattern: /google\s*chrome|\bchrome\b/i, iconId: 'chrome' },
  { pattern: /disney\s*\+|disney|迪士尼/i, iconId: 'disney' },
  { pattern: /epic\s*games|\bepic\b/i, iconId: 'epicgames' },
  { pattern: /riot\s*games/i, iconId: 'riotgames' },
  { pattern: /battle\.?net|暴雪|blizzard/i, iconId: 'battledotnet' },
  { pattern: /playstation|\bpsn\b|\bps[45]\b/i, iconId: 'playstation' },
  { pattern: /app\s*store/i, iconId: 'apple' },
  { pattern: /prime\s*video/i, iconId: 'amazon' },
  { pattern: /网易云音乐|网易云/i, iconId: 'neteasecloudmusic' },
  { pattern: /阿里云|alibaba\s*cloud/i, iconId: 'alibabacloud' },
  // Core AI & Tech
  { pattern: /openai|chatgpt|\bgpt\b/i, iconId: 'openai' },
  { pattern: /anthropic|claude/i, iconId: 'anthropic' },
  { pattern: /deepseek|深度求索/i, iconId: 'deepseek' },
  { pattern: /gemini/i, iconId: 'googlegemini' },
  { pattern: /perplexity/i, iconId: 'perplexity' },
  { pattern: /hugging\s*face/i, iconId: 'huggingface' },
  // Core Streaming, Social & Chinese platforms
  { pattern: /youtube|油管|\bytb\b/i, iconId: 'youtube' },
  { pattern: /bilibili|哔哩哔哩|(?<![a-z])b站/i, iconId: 'bilibili' },
  { pattern: /tiktok|抖音/i, iconId: 'tiktok' },
  { pattern: /telegram|电报|\btg\b/i, iconId: 'telegram' },
  { pattern: /netflix|奈飞|网飞/i, iconId: 'netflix' },
  { pattern: /spotify/i, iconId: 'spotify' },
  { pattern: /discord/i, iconId: 'discord' },
  { pattern: /whatsapp/i, iconId: 'whatsapp' },
  { pattern: /instagram/i, iconId: 'instagram' },
  { pattern: /\bfacebook\b|\bmeta\b/i, iconId: 'facebook' },
  { pattern: /twitter|推特|(?:^|[\s\-_/&|·])x(?:$|[\s\-_/&|·])/i, iconId: 'x' },
  { pattern: /wechat|微信/i, iconId: 'wechat' },
  { pattern: /alipay|支付宝/i, iconId: 'alipay' },
  { pattern: /taobao|淘宝|天猫/i, iconId: 'taobao' },
  { pattern: /xiaohongshu|小红书/i, iconId: 'xiaohongshu' },
  { pattern: /weibo|微博/i, iconId: 'sinaweibo' },
  { pattern: /zhihu|知乎/i, iconId: 'zhihu' },
  { pattern: /douban|豆瓣/i, iconId: 'douban' },
  { pattern: /baidu|百度/i, iconId: 'baidu' },
  { pattern: /kuaishou|快手/i, iconId: 'kuaishou' },
  { pattern: /meituan|美团/i, iconId: 'meituan' },
  { pattern: /bytedance|字节跳动|字节/i, iconId: 'bytedance' },
  { pattern: /huawei|华为/i, iconId: 'huawei' },
  { pattern: /xiaomi|小米/i, iconId: 'xiaomi' },
  // Big Tech & Cloud
  { pattern: /google|谷歌|\bfcm\b/i, iconId: 'google' },
  { pattern: /microsoft|微软|onedrive|outlook|office|azure|bing/i, iconId: 'microsoft' },
  { pattern: /apple|苹果|icloud/i, iconId: 'apple' },
  { pattern: /amazon|\baws\b|亚马逊/i, iconId: 'amazon' },
  { pattern: /cloudflare|\bcf\b/i, iconId: 'cloudflare' },
  { pattern: /linkedin|领英/i, iconId: 'linkedin' },
  { pattern: /adobe/i, iconId: 'adobe' },
  { pattern: /slack/i, iconId: 'slack' },
  { pattern: /steam|蒸汽/i, iconId: 'steam' },
  // Crypto & Exchanges
  { pattern: /binance|币安/i, iconId: 'binance' },
  { pattern: /\bokx\b|\bokex\b|欧易/i, iconId: 'okx' },
  { pattern: /coinbase/i, iconId: 'coinbase' },
  { pattern: /bitcoin|\bbtc\b|比特币/i, iconId: 'bitcoin' },
  { pattern: /ethereum|\beth\b|以太坊/i, iconId: 'ethereum' },
  { pattern: /solana/i, iconId: 'solana' },
  { pattern: /crypto|web3|虚拟币|加密/i, iconId: 'crypto' },
];

/**
 * Short or generic English words that collide with non-brand policy group names
 * (e.g. "工作专属 C", "香港专线", "Box", "Go") and must NOT match from free-form text.
 * They still resolve on exact domains (e.g. `go.dev`, `box.com`).
 */
const AMBIGUOUS_FREEFORM_SLUGS = new Set([
  'c',
  'go',
  'r',
  'x',
  'box',
  'make',
  'here',
  'ray',
  'arc',
  'kick',
  'target',
  'square',
  'grab',
  'element',
  'matrix',
  'delta',
  'less',
  'nx',
  'hp',
  'ea',
  'vk',
  'qq',
  'dvc',
  'npm',
  'git',
  'vim',
  'zsh',
  'bun',
  'ign',
  'nba',
  'npr',
  'bbc',
  'cnn',
  'acm',
  'edx',
  'ovh',
  'dhl',
  'ups',
  'klm',
  'ihg',
  'wix',
  'dji',
  'byd',
  'nio',
  'zte',
  'amd',
  'arm',
  'mui',
  'ios',
  'hbo',
  'poe',
  'n8n',
]);

function stripDecoratorsForNameMatch(raw: string): string {
  return (raw || '')
    .replace(/\p{Regional_Indicator}{2}/gu, ' ')
    .replace(/[\p{Extended_Pictographic}\uFE0E\uFE0F\u200D]/gu, ' ')
    .replace(/\s+/g, ' ')
    .trim();
}

function extractRootDomain(cleanedHost: string): string {
  const noWww = cleanedHost.replace(/^www\./, '');
  const parts = noWww.split('.').filter(Boolean);
  if (parts.length <= 2) return noWww;
  const lastTwo = parts.slice(-2).join('.');
  if (MULTI_PART_TLDS.has(lastTwo) && parts.length >= 3) {
    return parts.slice(-3).join('.');
  }
  return lastTwo;
}

const hostBrandCache = new Map<string, BrandIconId | null>();
const processBrandCache = new Map<string, { iconId: BrandIconId; displayName: string } | null>();
const nameBrandCache = new Map<string, BrandIconId | null>();
const fallbackVisualCache = new Map<string, ConnectionFallbackVisual>();

function setBoundedCache<V>(cache: Map<string, V>, key: string, value: V, limit = 512): V {
  if (cache.size >= limit) {
    const oldest = cache.keys().next().value;
    if (oldest !== undefined) cache.delete(oldest);
  }
  cache.set(key, value);
  return value;
}

/**
 * Tier 2 Host -> Brand resolver.
 * Supports exact/suffix domain aliases plus dynamic O(1) lookup across the full
 * 500+ offline brand index via eTLD+1 root label & dot-form slug.
 */
export function resolveBrandIconFromHost(host?: string | null): BrandIconId | null {
  const cleaned = (host ?? '').trim().replace(/\.$/, '').toLowerCase();
  if (!cleaned) return null;
  const cached = hostBrandCache.get(cleaned);
  if (cached !== undefined) return cached;
  if (isIpAddressHost(cleaned)) return setBoundedCache(hostBrandCache, cleaned, null);

  const noWww = cleaned.replace(/^www\./, '');
  const labels = noWww.split('.').filter(Boolean);

  // 1. Check longest-to-shortest domain suffixes against curated alias map
  for (let i = 0; i < labels.length; i++) {
    const suffix = labels.slice(i).join('.');
    const aliased = HOST_SUFFIX_ALIASES[suffix];
    if (aliased && hasBrandIcon(aliased)) return setBoundedCache(hostBrandCache, cleaned, aliased);
  }

  // 2. Dynamic O(1) brand registry lookup from eTLD+1 root
  const root = extractRootDomain(noWww);
  const rootParts = root.split('.');
  const rootLabel = rootParts[0] ?? '';
  if (!rootLabel || rootLabel.length < 2) return setBoundedCache(hostBrandCache, cleaned, null);

  const dotForm = root.replace(/\./g, 'dot').replace(/-/g, '');
  if (hasBrandIcon(dotForm)) return setBoundedCache(hostBrandCache, cleaned, dotForm);

  const compactLabel = rootLabel.replace(/[^a-z0-9]/g, '');
  if (compactLabel.length >= 2 && hasBrandIcon(compactLabel)) {
    return setBoundedCache(hostBrandCache, cleaned, compactLabel);
  }

  return setBoundedCache(hostBrandCache, cleaned, null);
}

/**
 * Tier 2 Process / Package Name -> Brand resolver.
 * Checks known Android/desktop package patterns first, then dynamically resolves
 * non-boilerplate package segments right-to-left against the 500+ brand index.
 */
export function resolveBrandIconFromProcess(
  processName?: string | null,
  processPath?: string | null,
): { iconId: BrandIconId; displayName: string } | null {
  const raw = (processName ?? '').trim();
  const rawPath = (processPath ?? '').trim();
  const target = raw || rawPath;
  if (!target) return null;

  const cacheKey = `${raw}\0${rawPath}`;
  const cached = processBrandCache.get(cacheKey);
  if (cached !== undefined) return cached;

  for (const matcher of PROCESS_EXACT_MATCHERS) {
    if (matcher.pattern.test(target) && hasBrandIcon(matcher.iconId)) {
      return setBoundedCache(
        processBrandCache,
        cacheKey,
        { iconId: matcher.iconId, displayName: matcher.displayName },
        256,
      );
    }
  }

  // Dynamic segment matching (right-to-left so app segment beats vendor prefix)
  const segments = target
    .toLowerCase()
    .split(/[._\-\s/\\]+/)
    .filter((seg) => seg.length >= 2 && !PACKAGE_STOP_SEGMENTS.has(seg));

  for (let i = segments.length - 1; i >= 0; i--) {
    const seg = segments[i];
    if (hasBrandIcon(seg) && !AMBIGUOUS_FREEFORM_SLUGS.has(seg)) {
      const displayName = raw || seg;
      return setBoundedCache(processBrandCache, cacheKey, { iconId: seg, displayName }, 256);
    }
  }

  return setBoundedCache(processBrandCache, cacheKey, null, 256);
}

/**
 * Tier 2 Policy Group / Free-form Name -> Brand resolver.
 * Strips emojis, matches bilingual aliases by earliest occurrence, then falls
 * back to dynamic ASCII token & two-word slug matching across 500+ brands.
 */
export function resolveBrandIconFromName(name: string): BrandIconId | null {
  const raw = name || '';
  if (!raw) return null;
  const cached = nameBrandCache.get(raw);
  if (cached !== undefined) return cached;

  const cleaned = stripDecoratorsForNameMatch(raw);
  if (!cleaned) return setBoundedCache(nameBrandCache, raw, null);
  const lower = cleaned.toLowerCase();

  // 1. Bilingual / curated phrase aliases ordered by earliest match index
  let bestAlias: { index: number; iconId: BrandIconId } | null = null;
  for (const alias of NAME_PHRASE_ALIASES) {
    const match = alias.pattern.exec(lower);
    if (match && hasBrandIcon(alias.iconId)) {
      if (bestAlias === null || match.index < bestAlias.index) {
        bestAlias = { index: match.index, iconId: alias.iconId };
      }
    }
  }
  if (bestAlias) return setBoundedCache(nameBrandCache, raw, bestAlias.iconId);

  // 2. Dynamic ASCII token & adjacent bigram matching against 500+ brand index
  const tokens = lower.match(/[a-z0-9]+/g) ?? [];
  for (let i = 0; i < tokens.length; i++) {
    const token = tokens[i];
    if (i + 1 < tokens.length) {
      const bigram = `${token}${tokens[i + 1]}`;
      if (bigram.length >= 4 && hasBrandIcon(bigram)) {
        return setBoundedCache(nameBrandCache, raw, bigram);
      }
      const dotBigram = `${token}dot${tokens[i + 1]}`;
      if (hasBrandIcon(dotBigram)) {
        return setBoundedCache(nameBrandCache, raw, dotBigram);
      }
    }
    if (token.length >= 3 && !AMBIGUOUS_FREEFORM_SLUGS.has(token) && hasBrandIcon(token)) {
      return setBoundedCache(nameBrandCache, raw, token);
    }
    if (token === 'qq' || token === 'hbo' || token === 'npm' || token === 'dji') {
      if (hasBrandIcon(token)) return setBoundedCache(nameBrandCache, raw, token);
    }
  }

  return setBoundedCache(nameBrandCache, raw, null);
}

// --- Tier 3 Deterministic Connection / Traffic Fallback Visual ---

function fnv1a32(input: string): number {
  let hash = 0x811c9dc5;
  for (let i = 0; i < input.length; i++) {
    hash ^= input.charCodeAt(i);
    hash = Math.imul(hash, 0x01000193);
  }
  return hash >>> 0;
}

/**
 * Produces a deterministic, quiet Tier-3 fallback badge descriptor for
 * unrecognized domains, processes, or raw IP addresses.
 */
export function resolveConnectionFallbackVisual(
  label?: string | null,
  seedKey?: string | null,
  isIpHint = false,
): ConnectionFallbackVisual {
  const cacheKey = `${label ?? ''}\0${seedKey ?? ''}\0${isIpHint ? '1' : '0'}`;
  const cached = fallbackVisualCache.get(cacheKey);
  if (cached) return cached;

  const cleanLabel = (label ?? '').trim().replace(/^www\./i, '');
  if (isIpHint || (cleanLabel && isIpAddressHost(cleanLabel))) {
    return setBoundedCache(fallbackVisualCache, cacheKey, { kind: 'ip', glyph: '', toneIndex: 0 });
  }

  const seed = (seedKey ?? '').trim() || cleanLabel || 'unknown';
  const toneIndex = fnv1a32(seed.toLowerCase()) % 6;

  // Pick first meaningful alphanumeric or CJK character
  const match = cleanLabel.match(/[A-Za-z\u4E00-\u9FFF\u3040-\u30FF\uAC00-\uD7AF]/);
  if (match) {
    return setBoundedCache(fallbackVisualCache, cacheKey, {
      kind: 'initial',
      glyph: match[0].toUpperCase(),
      toneIndex,
    });
  }

  return setBoundedCache(fallbackVisualCache, cacheKey, { kind: 'globe', glyph: '', toneIndex });
}
