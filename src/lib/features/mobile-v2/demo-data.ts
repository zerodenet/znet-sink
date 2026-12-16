export interface MobileNodeItem {
  id: string;
  tag: string;
  protocol: string;
  transport: string;
  security: string;
  delayMs: number | null;
  alive: boolean;
  probeErrorKind?: 'timeout' | 'unreachable' | 'failed' | null;
  groups: string[];
  sessionUploadBytes: number;
  sessionDownloadBytes: number;
  todayUploadBytes: number;
  todayDownloadBytes: number;
  latencyHistory: number[];
}

export interface MobilePolicyGroup {
  name: string;
  kind: 'URLTEST' | 'SELECTOR' | 'FALLBACK' | 'LOADBALANCE' | 'RELAY';
  selected: string;
  lastProbeAtMs: number;
  members: string[];
}

export interface MobileProfileItem {
  id: string;
  syncFailure?: string;
  mainDownload?: string;
  routingState?: import('$lib/types/domain').SubscriptionOptions['routingState'];
  hasContent?: boolean;
  importFailed?: boolean;
  /** Host CAS revision, available after detail hydration or a mutation receipt. */
  revision?: number;
  name: string;
  kind: 'subscription' | 'local';
  url?: string;
  nodeCount: number;
  autoUpdateHours?: number;
  autoUpdatePaused?: boolean;
  subscriptionPending?: boolean;
  usedBytes?: number;
  userAgent?: string;
  subscriptionFormat?: import('$lib/types/domain').SubscriptionFormat;
  cachedAgent?: string;
  useProxy?: boolean;
  websiteUrl?: string;
  hasDecryptPassword?: boolean;
  probeAfterUpdate?: boolean;
  sendDeviceId?: boolean;
  preserveRules?: boolean;
  dnsPreference?: import('$lib/types/domain').ProxyDnsPreference;
  fetchSiteIcon?: boolean;
  siteIconDataUrl?: string | null;
  uploadBytes?: number;
  downloadBytes?: number;
  totalBytes?: number;
  expireAtUnixMs?: number;
  /** Creation/import time of the configuration; 0 means unknown (fall back to updatedAtMs). */
  createdAtMs?: number;
  updatedAtMs: number;
  lastSyncAtMs?: number | null;
  active: boolean;
  subscriptionId?: string;
}

export interface MobileRuleItem {
  id: string;
  type: 'DOMAIN-SUFFIX' | 'DOMAIN-KEYWORD' | 'DOMAIN' | 'IP-CIDR' | 'MATCH' | 'RULE-SET';
  match: string;
  outbound: string;
  policy: 'auto' | 'direct' | 'reject';
  hitCount: number;
  recentFlow?: { host: string; protocol: string; port?: number; node: string; durationSec: number };
}

export interface MobileConnectionItem {
  flowId: string;
  host: string;
  port?: number;
  protocol: 'TCP' | 'UDP' | 'DNS';
  matchedRule: string;
  outboundNode: string;
  outboundGroup: string;
  isDirect: boolean;
  durationSec: number;
  downloadBytes: number;
  uploadBytes: number;
  sourceMac?: string;
  processUid?: number;
  processName?: string;
  processPath?: string;
  relayChain?: string[];
  selectionChain?: string[];
  throughputDownBps?: number;
  throughputUpBps?: number;
  startedAtUnixMs?: number;
  staticExitMode?: 'proxy' | 'direct-cn' | 'chained';
}

export interface MobileLogItem {
  id: string;
  level: 'error' | 'warn' | 'info';
  title: string;
  summary: string;
  timeLabel: string;
  timestampMs: number;
}

export interface MobileBypassAppItem {
  id: string;
  name: string;
  packageName: string;
  glyph: string;
  color: string;
  excluded: boolean;
}

export const DEMO_PROFILES: MobileProfileItem[] = [
  {
    id: 'demo-get-gate-pro',
    name: 'get-gate-pro',
    kind: 'subscription',
    url: 'https://sub.example.net/s/alpha8921?token=secret9981',
    nodeCount: 24,
    autoUpdateHours: 6,
    uploadBytes: 8_400_000_000,
    downloadBytes: 54_200_000_000,
    totalBytes: 200_000_000_000,
    expireAtUnixMs: Date.now() + 28 * 24 * 60 * 60 * 1000,
    createdAtMs: Date.now() - 12 * 24 * 60 * 60 * 1000,
    updatedAtMs: Date.now() - 2 * 60 * 1000,
    lastSyncAtMs: Date.now() - 2 * 60 * 1000,
    active: true,
  },
  {
    id: 'demo-self-hosted',
    name: '自建落地',
    kind: 'subscription',
    url: 'https://self.example.net/s/landing01?token=self7742',
    nodeCount: 6,
    autoUpdateHours: 12,
    createdAtMs: Date.now() - 40 * 24 * 60 * 60 * 1000,
    updatedAtMs: Date.now() - 26 * 60 * 60 * 1000,
    lastSyncAtMs: Date.now() - 26 * 60 * 60 * 1000,
    active: false,
  },
  {
    id: 'demo-backup',
    name: '备份源',
    kind: 'local',
    nodeCount: 8,
    createdAtMs: Date.now() - 12 * 24 * 60 * 60 * 1000,
    updatedAtMs: Date.now() - 3 * 24 * 60 * 60 * 1000,
    active: false,
  },
];

export const DEMO_NODES: MobileNodeItem[] = [
  { id: 'hk-01', tag: '香港 01', protocol: 'VLESS', transport: 'TCP', security: 'Reality', delayMs: 86, alive: true, groups: ['自动选择', '流媒体', '手动选择'], sessionUploadBytes: 580_000_000, sessionDownloadBytes: 4_200_000_000, todayUploadBytes: 910_000_000, todayDownloadBytes: 5_800_000_000, latencyHistory: [92, 88, 84, 89, 85, 82, 87, 91, 86, 84, 85, 86] },
  { id: 'hk-02', tag: '香港 02', protocol: 'Hysteria2', transport: 'UDP', security: 'TLS', delayMs: 92, alive: true, groups: ['自动选择', '流媒体'], sessionUploadBytes: 40_000_000, sessionDownloadBytes: 280_000_000, todayUploadBytes: 90_000_000, todayDownloadBytes: 510_000_000, latencyHistory: [98, 95, 91, 90, 94, 92, 89, 93, 95, 92, 91, 92] },
  { id: 'hk-03', tag: '香港 03', protocol: 'VLESS', transport: 'TCP', security: 'Reality', delayMs: 98, alive: true, groups: ['自动选择', '手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [102, 99, 97, 98, 96, 100, 98, 97, 99, 98, 97, 98] },
  { id: 'hk-04', tag: '香港 04', protocol: 'VLESS', transport: 'WS', security: 'TLS', delayMs: 95, alive: true, groups: ['流媒体'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [99, 97, 96, 94, 95, 96, 95, 94, 95, 96, 95, 95] },
  { id: 'hk-05', tag: '香港 05', protocol: 'SS', transport: 'TCP', security: '', delayMs: -1, alive: false, probeErrorKind: 'timeout', groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [104, 102, 100, 101, 103, 101, 99, 100, 102, 101, 100, 0] },
  { id: 'hk-06', tag: '香港 06', protocol: 'VLESS', transport: 'TCP', security: 'Reality', delayMs: 89, alive: true, groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [91, 90, 88, 89, 87, 90, 89, 88, 90, 89, 88, 89] },
  { id: 'jp-01', tag: '日本 01', protocol: 'VLESS', transport: 'WS', security: 'TLS', delayMs: 118, alive: true, groups: ['自动选择', '流媒体'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [122, 120, 117, 119, 118, 121, 116, 118, 119, 118, 117, 118] },
  { id: 'jp-02', tag: '日本 02', protocol: 'Trojan', transport: 'TCP', security: 'TLS', delayMs: 104, alive: true, groups: ['自动选择', '流媒体', '手动选择'], sessionUploadBytes: 290_000_000, sessionDownloadBytes: 2_100_000_000, todayUploadBytes: 480_000_000, todayDownloadBytes: 2_920_000_000, latencyHistory: [110, 108, 105, 103, 106, 104, 102, 105, 104, 103, 105, 104] },
  { id: 'jp-03', tag: '日本 03', protocol: 'Hysteria2', transport: 'UDP', security: 'TLS', delayMs: 112, alive: true, groups: ['流媒体'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [115, 113, 111, 112, 110, 113, 112, 111, 112, 113, 111, 112] },
  { id: 'jp-04', tag: '日本 04', protocol: 'VLESS', transport: 'gRPC', security: 'TLS', delayMs: -1, alive: false, probeErrorKind: 'timeout', groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [140, 155, 180, 210, 0, 0, 0, 0, 0, 0, 0, 0] },
  { id: 'sg-01', tag: '新加坡 01', protocol: 'VLESS', transport: 'TCP', security: 'Reality', delayMs: 141, alive: true, groups: ['自动选择', '流媒体', '手动选择'], sessionUploadBytes: 90_000_000, sessionDownloadBytes: 620_000_000, todayUploadBytes: 180_000_000, todayDownloadBytes: 1_020_000_000, latencyHistory: [148, 145, 142, 140, 143, 141, 139, 142, 141, 140, 142, 141] },
  { id: 'sg-02', tag: '新加坡 02', protocol: 'Trojan', transport: 'WS', security: 'TLS', delayMs: 152, alive: true, groups: ['流媒体'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [156, 154, 151, 153, 152, 150, 153, 152, 151, 153, 152, 152] },
  { id: 'sg-03', tag: '新加坡 03', protocol: 'SS', transport: 'TCP', security: '', delayMs: 149, alive: true, groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [152, 150, 148, 149, 151, 149, 147, 150, 149, 148, 150, 149] },
  { id: 'us-01', tag: '美国 01', protocol: 'SS', transport: 'TCP', security: 'TLS', delayMs: 178, alive: true, groups: ['自动选择', '流媒体'], sessionUploadBytes: 40_000_000, sessionDownloadBytes: 200_000_000, todayUploadBytes: 110_000_000, todayDownloadBytes: 490_000_000, latencyHistory: [186, 182, 179, 177, 180, 178, 176, 179, 178, 177, 179, 178] },
  { id: 'us-02', tag: '美国 02', protocol: 'VLESS', transport: 'TCP', security: 'Reality', delayMs: 184, alive: true, groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [190, 187, 185, 184, 182, 185, 184, 183, 186, 184, 183, 184] },
  { id: 'us-03', tag: '美国 03', protocol: 'VMess', transport: 'WS', security: 'TLS', delayMs: 196, alive: true, groups: ['流媒体'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [201, 198, 196, 195, 197, 196, 194, 197, 196, 195, 197, 196] },
  { id: 'kr-01', tag: '韩国 01', protocol: 'VMess', transport: 'WS', security: 'TLS', delayMs: 126, alive: true, groups: ['自动选择'], sessionUploadBytes: 160_000_000, sessionDownloadBytes: 1_200_000_000, todayUploadBytes: 330_000_000, todayDownloadBytes: 1_660_000_000, latencyHistory: [132, 129, 127, 125, 128, 126, 124, 127, 126, 125, 127, 126] },
  { id: 'kr-02', tag: '韩国 02', protocol: 'VLESS', transport: 'TCP', security: 'Reality', delayMs: 132, alive: true, groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [136, 134, 132, 131, 133, 132, 130, 133, 132, 131, 133, 132] },
  { id: 'tw-01', tag: '台湾 01', protocol: 'Trojan', transport: 'TCP', security: 'TLS', delayMs: -1, alive: false, probeErrorKind: 'failed', groups: ['流媒体'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [112, 110, 108, 107, 109, 108, 106, 109, 108, 107, 109, 0] },
  { id: 'tw-02', tag: '台湾 02', protocol: 'VLESS', transport: 'XHTTP', security: 'Reality', delayMs: 114, alive: true, groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [118, 116, 114, 113, 115, 114, 112, 115, 114, 113, 115, 114] },
  { id: 'de-01', tag: '德国 01', protocol: 'VLESS', transport: 'TCP', security: 'Reality', delayMs: 218, alive: true, groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [225, 221, 219, 217, 220, 218, 216, 219, 218, 217, 219, 218] },
  { id: 'de-02', tag: '德国 02', protocol: 'Trojan', transport: 'TCP', security: 'TLS', delayMs: 224, alive: true, groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [230, 227, 225, 223, 226, 224, 222, 225, 224, 223, 225, 224] },
  { id: 'gb-01', tag: '英国 01', protocol: 'Hysteria2', transport: 'UDP', security: 'TLS', delayMs: 212, alive: true, groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [218, 215, 213, 211, 214, 212, 210, 213, 212, 211, 213, 212] },
  { id: 'gb-02', tag: '英国 02', protocol: 'mieru', transport: 'TCP', security: 'TLS', delayMs: 235, alive: true, groups: ['手动选择'], sessionUploadBytes: 0, sessionDownloadBytes: 0, todayUploadBytes: 0, todayDownloadBytes: 0, latencyHistory: [242, 238, 236, 234, 237, 235, 233, 236, 235, 234, 236, 235] },
];

export const DEMO_GROUPS: MobilePolicyGroup[] = [
  {
    name: '自动选择',
    kind: 'URLTEST',
    selected: '香港 01',
    lastProbeAtMs: Date.now() - 2 * 60 * 1000,
    members: ['香港 01', '香港 02', '香港 03', '日本 01', '日本 02', '新加坡 01', '美国 01', '韩国 01'],
  },
  {
    name: '流媒体',
    kind: 'URLTEST',
    selected: '日本 02',
    lastProbeAtMs: Date.now() - 2 * 60 * 1000,
    members: ['香港 01', '香港 02', '香港 04', '日本 01', '日本 02', '日本 03', '新加坡 01', '台湾 01'],
  },
  {
    name: '手动选择',
    kind: 'SELECTOR',
    selected: '香港 01',
    lastProbeAtMs: Date.now() - 5 * 60 * 1000,
    members: ['香港 01', '香港 03', '香港 05', '香港 06', '日本 02', '日本 04', '新加坡 01', '美国 02', '德国 01'],
  },
];

export const DEMO_RULES: MobileRuleItem[] = [
  { id: 'r1', type: 'DOMAIN-SUFFIX', match: 'youtube.com', outbound: '流媒体', policy: 'auto', hitCount: 1, recentFlow: { host: 'youtube.com', protocol: 'TCP', port: 443, node: '香港 01', durationSec: 42 } },
  { id: 'r2', type: 'DOMAIN-SUFFIX', match: 'instagram.com', outbound: '流媒体', policy: 'auto', hitCount: 1 },
  { id: 'r3', type: 'DOMAIN-SUFFIX', match: 'google.com', outbound: '自动选择', policy: 'auto', hitCount: 3 },
  { id: 'r4', type: 'DOMAIN-KEYWORD', match: 'github', outbound: '自动选择', policy: 'auto', hitCount: 2 },
  { id: 'r5', type: 'DOMAIN-SUFFIX', match: 'telegram.org', outbound: '自动选择', policy: 'auto', hitCount: 1 },
  { id: 'r6', type: 'DOMAIN-SUFFIX', match: 'cloudflare.com', outbound: '自动选择', policy: 'auto', hitCount: 0 },
  { id: 'r7', type: 'DOMAIN', match: 'api.github.com', outbound: '自动选择', policy: 'auto', hitCount: 1 },
  { id: 'r8', type: 'MATCH', match: '其余连接', outbound: '自动选择', policy: 'auto', hitCount: 19 },
  { id: 'r9', type: 'DOMAIN-SUFFIX', match: 'baidu.com', outbound: '直连', policy: 'direct', hitCount: 4 },
  { id: 'r10', type: 'IP-CIDR', match: '10.0.0.0/8', outbound: '直连', policy: 'direct', hitCount: 2 },
  { id: 'r11', type: 'IP-CIDR', match: '192.168.0.0/16', outbound: '直连', policy: 'direct', hitCount: 8 },
  { id: 'r12', type: 'DOMAIN-SUFFIX', match: 'ads.example', outbound: '拒绝', policy: 'reject', hitCount: 0 },
];

export const DEMO_CONNECTIONS: MobileConnectionItem[] = [
  { flowId: 'f-1', host: 'youtube.com', port: 443, protocol: 'TCP', matchedRule: '后缀 youtube.com', outboundNode: '香港 01', outboundGroup: '流媒体', isDirect: false, durationSec: 42, downloadBytes: 8_200_000, uploadBytes: 312_000 },
  { flowId: 'f-2', host: 'api.github.com', port: 443, protocol: 'TCP', matchedRule: '域名 api.github.com', outboundNode: '日本 02', outboundGroup: '自动选择', isDirect: false, durationSec: 198, downloadBytes: 1_400_000, uploadBytes: 86_000 },
  { flowId: 'f-3', host: 'www.google.com', port: 443, protocol: 'TCP', matchedRule: '后缀 google.com', outboundNode: '直连', outboundGroup: '直连', isDirect: true, durationSec: 11, downloadBytes: 420_000, uploadBytes: 28_000 },
  { flowId: 'f-4', host: 'web.telegram.org', port: 443, protocol: 'TCP', matchedRule: '后缀 telegram.org', outboundNode: '香港 01', outboundGroup: '自动选择', isDirect: false, durationSec: 724, downloadBytes: 6_100_000, uploadBytes: 420_000 },
  { flowId: 'f-5', host: '1.1.1.1', port: 53, protocol: 'DNS', matchedRule: '系统 DNS', outboundNode: '直连', outboundGroup: '直连', isDirect: true, durationSec: 3, downloadBytes: 2_400, uploadBytes: 1_200 },
  { flowId: 'f-6', host: 'instagram.com', port: 443, protocol: 'TCP', matchedRule: '后缀 instagram.com', outboundNode: '日本 02', outboundGroup: '流媒体', isDirect: false, durationSec: 116, downloadBytes: 3_800_000, uploadBytes: 190_000 },
  { flowId: 'f-7', host: 'cdn.jsdelivr.net', port: 443, protocol: 'TCP', matchedRule: '其余连接', outboundNode: '新加坡 01', outboundGroup: '自动选择', isDirect: false, durationSec: 27, downloadBytes: 2_100_000, uploadBytes: 64_000 },
  { flowId: 'f-8', host: 'www.baidu.com', port: 443, protocol: 'TCP', matchedRule: '后缀 baidu.com', outboundNode: '直连', outboundGroup: '直连', isDirect: true, durationSec: 8, downloadBytes: 180_000, uploadBytes: 14_000 },
  { flowId: 'f-9', host: 'quic.googlevideo.com', port: 443, protocol: 'UDP', matchedRule: '后缀 youtube.com', outboundNode: '香港 02', outboundGroup: '流媒体', isDirect: false, durationSec: 65, downloadBytes: 12_400_000, uploadBytes: 410_000 },
];

export const DEMO_LOGS: MobileLogItem[] = [
  { id: 'l1', level: 'error', title: '订阅更新失败', summary: '自建落地在 3 秒内没有响应，已保留本地副本。', timeLabel: '今天 8:38', timestampMs: Date.now() - 4 * 60 * 1000 },
  { id: 'l2', level: 'warn', title: '节点测速超时', summary: '日本 04 没有在时限内返回结果。', timeLabel: '今天 8:36', timestampMs: Date.now() - 6 * 60 * 1000 },
  { id: 'l3', level: 'info', title: '已连接', summary: '出站节点 香港 01，模式：规则，TUN 已开启。', timeLabel: '今天 7:27', timestampMs: Date.now() - 75 * 60 * 1000 },
  { id: 'l4', level: 'info', title: '订阅已更新', summary: 'get-gate-pro，24 个节点。', timeLabel: '今天 7:25', timestampMs: Date.now() - 77 * 60 * 1000 },
  { id: 'l5', level: 'info', title: '内核已启动', summary: 'Zero Core 就绪。', timeLabel: '今天 7:24', timestampMs: Date.now() - 78 * 60 * 1000 },
];

export const DEMO_BYPASS_APPS: MobileBypassAppItem[] = [
  { id: 'app-wechat', name: '微信', packageName: 'com.tencent.mm', glyph: '微', color: '#07C160', excluded: true },
  { id: 'app-alipay', name: '支付宝', packageName: 'com.eg.android.AlipayGphone', glyph: '支', color: '#1677FF', excluded: true },
  { id: 'app-bank', name: '手机银行', packageName: 'com.icbc.mobile', glyph: '银', color: '#E53935', excluded: true },
  { id: 'app-mail', name: '邮箱', packageName: 'com.android.email', glyph: '邮', color: '#FF9500', excluded: false },
  { id: 'app-gallery', name: '相册', packageName: 'com.android.gallery3d', glyph: '图', color: '#AF52DE', excluded: false },
  { id: 'app-browser', name: '浏览器', packageName: 'com.android.chrome', glyph: '浏', color: '#007AFF', excluded: false },
];

export const DEMO_SPEED_DOWN = [
  5.2, 6.4, 4.9, 3.6, 4.3, 4.7, 4.9, 4.2, 4.4, 4.7, 5.0, 4.2, 4.2, 4.1, 5.1,
  6.7, 8.2, 8.5, 8.4, 7.8, 6.4, 4.9, 4.6, 3.9, 3.3, 4.1, 3.9, 3.9, 3.1, 8.62,
];

export const DEMO_SPEED_UP = [
  0.82, 0.94, 1.12, 1.38, 1.56, 1.62, 1.44, 1.46, 1.68, 1.74, 1.72, 1.52, 1.48, 1.32, 1.30,
  1.28, 1.02, 0.84, 0.72, 0.90, 1.04, 0.90, 1.08, 0.94, 1.06, 0.92, 0.72, 0.94, 0.82, 1.24,
];

export function getDemoConnectionCounts(
  mode: 'rule' | 'global' | 'direct',
  remainingCount?: number,
  initialCount?: number,
): { total: number; proxy: number; direct: number } {
  const baseProxy = mode === 'global' ? 42 : mode === 'direct' ? 0 : 28;
  const baseDirect = mode === 'global' ? 0 : mode === 'direct' ? 42 : 14;
  if (typeof remainingCount === 'number') {
    if (remainingCount <= 0) return { total: 0, proxy: 0, direct: 0 };
    const init = Math.max(remainingCount, initialCount ?? DEMO_CONNECTIONS.length);
    const closed = Math.max(0, init - remainingCount);
    const proxy = Math.max(0, baseProxy - Math.min(baseProxy, closed));
    const direct = Math.max(0, baseDirect - Math.max(0, closed - baseProxy));
    return { total: proxy + direct, proxy, direct };
  }
  return { total: baseProxy + baseDirect, proxy: baseProxy, direct: baseDirect };
}

export function getDemoConnectionsForMode(
  mode: 'rule' | 'global' | 'direct',
  base: MobileConnectionItem[] = DEMO_CONNECTIONS,
): MobileConnectionItem[] {
  if (mode === 'rule') return base.map((c) => ({ ...c }));
  if (mode === 'global') {
    return base.map((c) =>
      c.isDirect
        ? {
            ...c,
            isDirect: false,
            matchedRule: '全局代理',
            outboundGroup: '自动选择',
            outboundNode: '香港 01',
          }
        : { ...c },
    );
  }
  return base.map((c) =>
    c.isDirect
      ? { ...c }
      : {
          ...c,
          isDirect: true,
          matchedRule: '直连模式',
          outboundGroup: '直连',
          outboundNode: '直连',
        },
  );
}
