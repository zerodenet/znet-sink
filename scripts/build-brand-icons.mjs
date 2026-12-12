import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { brotliCompressSync, constants as zlibConstants, gzipSync } from 'node:zlib';

const __dirname = dirname(fileURLToPath(import.meta.url));
export const REPO_ROOT = resolve(__dirname, '..');
export const BRAND_ICONS_OUTPUT_PATH = join(
  REPO_ROOT,
  'src/lib/features/mobile-v2/brand-icons-data.ts',
);

// Hard Brotli budget for the generated brand index (<= 115 KiB after W3C-safe
// SVG path precision compaction, leaving wide headroom under +0.15 MiB).
export const MAX_BRAND_INDEX_BROTLI_BYTES = 115 * 1024;
const DEFAULT_MAX_PATH_LENGTH = 1220;

const SVG_CMD_ARITY = /** @type {Record<string, number>} */ ({
  M: 2,
  m: 2,
  L: 2,
  l: 2,
  H: 1,
  h: 1,
  V: 1,
  v: 1,
  C: 6,
  c: 6,
  S: 4,
  s: 4,
  Q: 4,
  q: 4,
  T: 2,
  t: 2,
  A: 7,
  a: 7,
  Z: 0,
  z: 0,
});

const NUMBER_RE = /^[+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?/;

/**
 * W3C SVG Path grammar-compliant path compactor:
 * rounds numeric coordinates to 2 decimals (<= 0.014px deviation on a 34px 24x24 icon)
 * while strictly consuming single-digit binary arc flags (`0`/`1`) in A/a commands.
 * Falls back to the original path if any unexpected token is encountered.
 * @param {string} d
 * @returns {string}
 */
export function compactSvgPath(d) {
  let i = 0;
  const len = d.length;
  let out = '';
  let cmd = '';
  let argIdx = 0;
  let prevWasNum = false;
  let prevHadDot = false;

  const skipSep = () => {
    while (i < len) {
      const ch = d[i];
      if (ch === ' ' || ch === '\t' || ch === '\n' || ch === '\r' || ch === ',') i += 1;
      else break;
    }
  };

  while (i < len) {
    skipSep();
    if (i >= len) break;
    const ch = d[i];
    if (/[a-zA-Z]/.test(ch)) {
      if (!(ch in SVG_CMD_ARITY)) return d;
      cmd = ch;
      argIdx = 0;
      out += ch;
      prevWasNum = false;
      prevHadDot = false;
      i += 1;
      continue;
    }
    if (!cmd || SVG_CMD_ARITY[cmd] === 0) return d;

    const isArc = cmd === 'A' || cmd === 'a';
    const arcPos = isArc ? argIdx % 7 : -1;
    let formatted;

    if (isArc && (arcPos === 3 || arcPos === 4)) {
      if (ch !== '0' && ch !== '1') return d;
      formatted = ch;
      i += 1;
    } else {
      const m = NUMBER_RE.exec(d.slice(i));
      if (!m) return d;
      const rawNum = m[0];
      i += rawNum.length;
      const n = Number(rawNum);
      if (!Number.isFinite(n)) return d;
      const rounded = Math.round(n * 100) / 100;
      if (Object.is(rounded, -0) || rounded === 0) {
        formatted = '0';
      } else {
        formatted = String(rounded).replace(/^(-?)0\./, '$1.');
      }
    }

    if (prevWasNum) {
      const prevWasArcFlag = isArc && (arcPos === 4 || arcPos === 5);
      const currIsArcFlag = isArc && (arcPos === 3 || arcPos === 4);
      if (prevWasArcFlag || currIsArcFlag) {
        out += ` ${formatted}`;
      } else if (formatted.startsWith('-')) {
        out += formatted;
      } else if (formatted.startsWith('.') && prevHadDot) {
        out += formatted;
      } else {
        out += ` ${formatted}`;
      }
    } else {
      out += formatted;
    }

    prevWasNum = true;
    prevHadDot = formatted.includes('.');
    argIdx += 1;
  }

  return out.length > 0 && out.length <= d.length ? out : d;
}

/**
 * Headliner global + Chinese brands that MUST always be included even when
 * their official SVG path exceeds DEFAULT_MAX_PATH_LENGTH.
 */
export const MUST_HAVE_BRAND_SLUGS = new Set([
  // AI & LLM
  'anthropic',
  'claude',
  'deepseek',
  'googlegemini',
  'perplexity',
  'huggingface',
  'ollama',
  'cursor',
  'mistralai',
  'poe',
  'notebooklm',
  // Video, Streaming & Music
  'youtube',
  'youtubemusic',
  'bilibili',
  'tiktok',
  'netflix',
  'spotify',
  'applemusic',
  'twitch',
  'hbo',
  'crunchyroll',
  'plex',
  'emby',
  'jellyfin',
  'soundcloud',
  'vimeo',
  'niconico',
  'neteasecloudmusic',
  'kuaishou',
  // Social & Messaging
  'telegram',
  'discord',
  'whatsapp',
  'instagram',
  'facebook',
  'messenger',
  'x',
  'threads',
  'bluesky',
  'mastodon',
  'reddit',
  'wechat',
  'qq',
  'sinaweibo',
  'xiaohongshu',
  'zhihu',
  'douban',
  'line',
  'kakaotalk',
  'signal',
  'snapchat',
  'pinterest',
  'medium',
  'substack',
  'quora',
  // Big Tech, Browsers & OS
  'google',
  'googlechrome',
  'gmail',
  'googledrive',
  'googlephotos',
  'googlemaps',
  'googleplay',
  'googlecloud',
  'googlemeet',
  'googledocs',
  'android',
  'apple',
  'icloud',
  'appstore',
  'firefox',
  'brave',
  'arc',
  'opera',
  'vivaldi',
  'duckduckgo',
  'baidu',
  'bytedance',
  'huawei',
  'xiaomi',
  'oppo',
  'vivo',
  'lenovo',
  'samsung',
  'sony',
  'nvidia',
  // Dev, Cloud & Infra
  'github',
  'gitlab',
  'bitbucket',
  'docker',
  'kubernetes',
  'cloudflare',
  'vercel',
  'netlify',
  'supabase',
  'firebase',
  'digitalocean',
  'hetzner',
  'vultr',
  'railway',
  'flydotio',
  'alibabacloud',
  'npm',
  'pnpm',
  'pypi',
  'rust',
  'python',
  'typescript',
  'nodedotjs',
  'deno',
  'bun',
  'go',
  'svelte',
  'react',
  'vuedotjs',
  'nextdotjs',
  'vite',
  'tailwindcss',
  'figma',
  'notion',
  'obsidian',
  'linear',
  'jira',
  'trello',
  'postman',
  'jetbrains',
  'stackoverflow',
  'wikipedia',
  'arxiv',
  // Storage, Privacy & Comms
  'dropbox',
  'mega',
  'nextcloud',
  'tailscale',
  'wireguard',
  'openvpn',
  '1password',
  'bitwarden',
  'proton',
  'protonmail',
  'protonvpn',
  'zoom',
  'adguard',
  'nextdns',
  // Gaming
  'steam',
  'epicgames',
  'playstation',
  'ea',
  'ubisoft',
  'riotgames',
  'battledotnet',
  'roblox',
  // Payment, E-Commerce & Travel
  'paypal',
  'stripe',
  'wise',
  'revolut',
  'alipay',
  'taobao',
  'aliexpress',
  'alibabadotcom',
  'meituan',
  'shopify',
  'ebay',
  'etsy',
  'uber',
  'airbnb',
  'bookingdotcom',
  // Crypto & Finance
  'bitcoin',
  'ethereum',
  'binance',
  'okx',
  'coinbase',
  'solana',
  'tether',
  'dogecoin',
  'tradingview',
]);

/**
 * Curated A1 catalog of mainstream global + Chinese software, website, AI, dev,
 * streaming, social, cloud, payment, gaming, and crypto brands from simple-icons.
 * Non-must-have icons with unusually large SVG paths (> DEFAULT_MAX_PATH_LENGTH)
 * are skipped automatically to protect the <= +0.15 MiB APK budget.
 */
export const A1_BRAND_SLUGS = [
  ...MUST_HAVE_BRAND_SLUGS,
  // AI, Data & ML
  'openrouter',
  'gradio',
  'langchain',
  'n8n',
  'dify',
  'zapier',
  'ifttt',
  'make',
  'deepl',
  'grammarly',
  'wolfram',
  'wolframalpha',
  'desmos',
  'jupyter',
  'anaconda',
  'pytorch',
  'tensorflow',
  'keras',
  'pandas',
  'numpy',
  'scipy',
  'opencv',
  'weightsandbiases',
  'mlflow',
  'dvc',
  'ray',
  'vllm',
  'lmstudio',
  'replicate',
  'kaggle',
  // Editors, Terminals & IDEs
  'raycast',
  'alfred',
  'warp',
  'alacritty',
  'iterm2',
  'kitty',
  'tmux',
  'zsh',
  'fishshell',
  'ohmyzsh',
  'vim',
  'neovim',
  'helix',
  'zedindustries',
  'sublimetext',
  'eclipseide',
  'xcode',
  'androidstudio',
  'clion',
  'goland',
  'phpstorm',
  'rubymine',
  'rider',
  'datagrip',
  'pycharm',
  'webstorm',
  'intellijidea',
  // Productivity, Notes & Design
  'todoist',
  'ticktick',
  'asana',
  'clickup',
  'basecamp',
  'confluence',
  'logseq',
  'evernote',
  'roamresearch',
  'coda',
  'anytype',
  'joplin',
  'standardnotes',
  'simplenote',
  'typora',
  'airtable',
  'miro',
  'sketch',
  'framer',
  'dribbble',
  'behance',
  'blender',
  'inkscape',
  'krita',
  'davinciresolve',
  'audacity',
  'obsstudio',
  'vlcmediaplayer',
  'kodi',
  'ffmpeg',
  // Self-Hosted, Infra & DevOps
  'helm',
  'istio',
  'consul',
  'vault',
  'nomad',
  'pulumi',
  'packer',
  'vagrant',
  'virtualbox',
  'vmware',
  'proxmox',
  'truenas',
  'unraid',
  'homeassistant',
  'openwrt',
  'pfsense',
  'opnsense',
  'qbittorrent',
  'transmission',
  'rclone',
  'syncthing',
  'immich',
  'photoprism',
  'paperlessngx',
  'vaultwarden',
  'forgejo',
  'gitea',
  'gogs',
  'coolify',
  'dokku',
  'portainer',
  'uptimekuma',
  'posthog',
  'plausibleanalytics',
  'umami',
  'matomo',
  'mixpanel',
  'algolia',
  'meilisearch',
  'qdrant',
  // Hardware, Mobility & Navigation
  'dji',
  'tesla',
  'spacex',
  'starlink',
  'byd',
  'nio',
  'honor',
  'zte',
  'tplink',
  'asus',
  'dell',
  'hp',
  'acer',
  'gigabyte',
  'asrock',
  'corsair',
  'steelseries',
  'hyperx',
  'elgato',
  'garmin',
  'fitbit',
  'peloton',
  'strava',
  'komoot',
  'alltrails',
  'waze',
  'openstreetmap',
  'mapbox',
  'here',
  'tomtom',
  'windy',
  'accuweather',
  'oneplus',
  'intel',
  'amd',
  'arm',
  'qualcomm',
  'qnap',
  'ubiquiti',
  'mikrotik',
  'netgear',
  'cisco',
  // Dev Communities, Frameworks & Tooling
  'gitee',
  'juejin',
  'csdn',
  'v2ex',
  'coolapk',
  'fdroid',
  'termux',
  'magisk',
  'antdesign',
  'element',
  'vuetify',
  'radixui',
  'shadcnui',
  'chakraui',
  'mui',
  'bootstrap',
  'bulma',
  'sass',
  'less',
  'babel',
  'rollupdotjs',
  'parcel',
  'turborepo',
  'nx',
  'storybook',
  'jest',
  'mocha',
  'chai',
  'cypress',
  'vitest',
  'selenium',
  'sonarcloud',
  'sonarqube',
  'codecov',
  'dependabot',
  'renovate',
  'snyk',
  'trivy',
  'owasp',
  'yarn',
  'rubygems',
  'homebrew',
  'nuget',
  'javascript',
  'c',
  'cplusplus',
  'swift',
  'kotlin',
  'dart',
  'flutter',
  'nuxt',
  'astro',
  'electron',
  'tauri',
  'graphql',
  'prisma',
  'drizzle',
  'trpc',
  'webpack',
  'esbuild',
  'biome',
  'eslint',
  'prettier',
  'insomnia',
  'swagger',
  'git',
  'codeberg',
  'appwrite',
  'pocketbase',
  'render',
  'scaleway',
  'ovh',
  'fastly',
  'akamai',
  'bunnydotnet',
  'backblaze',
  'minio',
  'nginx',
  'apache',
  'caddy',
  'traefikproxy',
  'haproxy',
  'envoyproxy',
  'redis',
  'mysql',
  'mariadb',
  'sqlite',
  'mongodb',
  'clickhouse',
  'elasticsearch',
  'apachekafka',
  'rabbitmq',
  'prometheus',
  'grafana',
  'datadog',
  'sentry',
  'newrelic',
  'pagerduty',
  'terraform',
  'ansible',
  'jenkins',
  'githubactions',
  'circleci',
  'gitpod',
  'codesandbox',
  'stackblitz',
  'replit',
  'cloudflarepages',
  'cloudflareworkers',
  // Media, Art, Reading & Education
  'pixiv',
  'deviantart',
  'artstation',
  'unsplash',
  'pexels',
  'shutterstock',
  'flickr',
  '500px',
  'imgur',
  'giphy',
  'tenor',
  'bandcamp',
  'tidal',
  'deezer',
  'audible',
  'lastdotfm',
  'dailymotion',
  'shazam',
  'pocketcasts',
  'overcast',
  'letterboxd',
  'imdb',
  'rottentomatoes',
  'myanimelist',
  'anilist',
  'trakt',
  'bbc',
  'reuters',
  'bloomberg',
  'theguardian',
  'cnn',
  'techcrunch',
  'npr',
  'aljazeera',
  'espn',
  'nba',
  'formula1',
  'wikimediafoundation',
  'internetarchive',
  'orcid',
  'researchgate',
  'ieee',
  'acm',
  'springer',
  'mendeley',
  'zotero',
  'overleaf',
  'anki',
  'duolingo',
  'coursera',
  'udemy',
  'edx',
  'khanacademy',
  'leetcode',
  'hackerrank',
  'codeforces',
  'atcoder',
  'stackexchange',
  'superuser',
  'serverfault',
  'devdotto',
  'hashnode',
  'feedly',
  'inoreader',
  'instapaper',
  'goodreads',
  // Social, Comms, Creators & Publishing
  'lemmy',
  'viber',
  'tumblr',
  'vk',
  'odnoklassniki',
  'matrix',
  'zulip',
  'mattermost',
  'discourse',
  'webex',
  'loom',
  'calendly',
  'typeform',
  'mailchimp',
  'resend',
  'postmark',
  'intercom',
  'zendesk',
  'hubspot',
  'woocommerce',
  'wordpress',
  'ghost',
  'webflow',
  'squarespace',
  'wix',
  'drupal',
  'joomla',
  'magento',
  'kickstarter',
  'indiegogo',
  'gofundme',
  'patreon',
  'kofi',
  'buymeacoffee',
  'onlyfans',
  'kick',
  'rumble',
  'meetup',
  // Storage, Security, Email & Privacy
  'box',
  'owncloud',
  'keepassxc',
  'dashlane',
  'protondrive',
  'tuta',
  'mailgun',
  'thunderbird',
  'zerotier',
  'mullvad',
  'nordvpn',
  'expressvpn',
  'pihole',
  'letsencrypt',
  'auth0',
  'okta',
  'clerk',
  'yubico',
  // Browsers, Google Suite & OS
  'googlesheets',
  'googlecalendar',
  'googletranslate',
  'googlescholar',
  'macos',
  'ios',
  'firefoxbrowser',
  'torbrowser',
  'zenbrowser',
  'ubuntu',
  'debian',
  'fedora',
  'archlinux',
  'nixos',
  'alpinelinux',
  'freebsd',
  // Gaming
  'sega',
  'squareenix',
  'konami',
  'valve',
  'rockstargames',
  'leagueoflegends',
  'valorant',
  'unity',
  'unrealengine',
  'godotengine',
  'gogdotcom',
  'itchdotio',
  'curseforge',
  'humblebundle',
  'faceit',
  'ign',
  'modrinth',
  'chessdotcom',
  'lichess',
  'pokemon',
  'supercell',
  'niantic',
  // Payments, Commerce, Travel & Crypto
  'gumroad',
  'lemonsqueezy',
  'paddle',
  'visa',
  'mastercard',
  'americanexpress',
  'applepay',
  'googlepay',
  'cashapp',
  'venmo',
  'square',
  'klarna',
  'adyen',
  'rakuten',
  'mercadopago',
  'ikea',
  'target',
  'nike',
  'adidas',
  'zara',
  'uniqlo',
  'sephora',
  'fedex',
  'ups',
  'dhl',
  'usps',
  'royalmail',
  'delta',
  'unitedairlines',
  'americanairlines',
  'lufthansa',
  'britishairways',
  'airfrance',
  'klm',
  'emirates',
  'qatarairways',
  'singaporeairlines',
  'cathaypacific',
  'ryanair',
  'southwestairlines',
  'hilton',
  'marriott',
  'hyatt',
  'accor',
  'agoda',
  'tripadvisor',
  'expedia',
  'kayak',
  'trivago',
  'lyft',
  'grab',
  'doordash',
  'deliveroo',
  'instacart',
  'mcdonalds',
  'polygon',
  'chainlink',
  'litecoin',
  'ripple',
  'polkadot',
  'stellar',
  'monero',
  'opensea',
  'walletconnect',
  'trezor',
  'coinmarketcap',
];

/** @param {{ slug?: string, title?: string }} icon */
function computeSimpleIconSlug(icon) {
  if (typeof icon.slug === 'string' && icon.slug.length > 0) return icon.slug;
  return String(icon.title || '')
    .toLowerCase()
    .replace(/\+/g, 'plus')
    .replace(/\./g, 'dot')
    .replace(/&/g, 'and')
    .replace(/đ/g, 'd')
    .replace(/ħ/g, 'h')
    .replace(/ı/g, 'i')
    .replace(/ĸ/g, 'k')
    .replace(/ŀ/g, 'l')
    .replace(/ł/g, 'l')
    .replace(/ß/g, 'ss')
    .replace(/ŧ/g, 't')
    .normalize('NFD')
    .replace(/[\u0300-\u036f]/g, '')
    .replace(/[^a-z0-9]/g, '');
}

/**
 * Extract curated A1 { slug: [hex, svgPath] } entries from installed simple-icons.
 * @param {string} [rootDir]
 * @returns {{ entries: Record<string, [string, string]>, version: string, stats: { count: number, rawBytes: number, gzipBytes: number, brotliBytes: number } }}
 */
export function buildBrandIconsDataset(rootDir = REPO_ROOT) {
  const pkgRoot = join(rootDir, 'node_modules/simple-icons');
  const pkgManifest = JSON.parse(readFileSync(join(pkgRoot, 'package.json'), 'utf8'));
  const rawIcons = JSON.parse(readFileSync(join(pkgRoot, 'data/simple-icons.json'), 'utf8'));

  /** @type {Map<string, { hex: string }>} */
  const metaBySlug = new Map();
  for (const icon of rawIcons) {
    const slug = computeSimpleIconSlug(icon);
    if (slug && typeof icon.hex === 'string') {
      metaBySlug.set(slug, { hex: icon.hex.toUpperCase() });
    }
  }

  const uniqueSlugs = [...new Set(A1_BRAND_SLUGS)].sort((a, b) => a.localeCompare(b, 'en'));
  /** @type {Record<string, [string, string]>} */
  const entries = {};

  for (const slug of uniqueSlugs) {
    const meta = metaBySlug.get(slug);
    const svgPath = join(pkgRoot, 'icons', `${slug}.svg`);
    if (!meta || !existsSync(svgPath)) continue;
    const svg = readFileSync(svgPath, 'utf8');
    const pathMatch = svg.match(/<path d="([^"]+)"/);
    if (!pathMatch) continue;
    const pathData = pathMatch[1];
    if (!MUST_HAVE_BRAND_SLUGS.has(slug) && pathData.length > DEFAULT_MAX_PATH_LENGTH) {
      continue;
    }
    if (!/^[0-9A-F]{6}$/.test(meta.hex)) {
      throw new Error(`Invalid hex "${meta.hex}" for simple-icons slug "${slug}"`);
    }
    if (/https?:\/\//i.test(pathData)) {
      throw new Error(`Unexpected URL in SVG path for slug "${slug}"`);
    }
    entries[slug] = [meta.hex, compactSvgPath(pathData)];
  }

  const count = Object.keys(entries).length;
  if (count < 400 || count > 600) {
    throw new Error(`Expected A1 brand count in [400, 600], got ${count}`);
  }

  const serialized = JSON.stringify(entries);
  const gzipBytes = gzipSync(serialized, { level: 9 }).length;
  const brotliBytes = brotliCompressSync(serialized, {
    params: { [zlibConstants.BROTLI_PARAM_QUALITY]: 11 },
  }).length;

  if (brotliBytes > MAX_BRAND_INDEX_BROTLI_BYTES) {
    throw new Error(
      `Brand icon index Brotli size ${brotliBytes} exceeds budget ${MAX_BRAND_INDEX_BROTLI_BYTES}`,
    );
  }

  return {
    entries,
    version: String(pkgManifest.version || 'unknown'),
    stats: {
      count,
      rawBytes: Buffer.byteLength(serialized, 'utf8'),
      gzipBytes,
      brotliBytes,
    },
  };
}

/**
 * Render runtime JS module used by Vite production build (bound to simple-icons in module graph).
 * @param {ReturnType<typeof buildBrandIconsDataset>} dataset
 */
export function renderBrandIconsJs(dataset) {
  return `// Auto-generated offline A1 brand icon index from simple-icons@${dataset.version} (CC0-1.0).\nexport const BRAND_ICONS = ${JSON.stringify(dataset.entries)};\n`;
}

/**
 * Render checked-in TS module used by Node tests, svelte-check, and Vite dev.
 * @param {ReturnType<typeof buildBrandIconsDataset>} dataset
 */
export function renderBrandIconsTs(dataset) {
  return [
    `// Auto-generated by scripts/build-brand-icons.mjs from simple-icons@${dataset.version} (CC0-1.0).`,
    `// Compact offline A1 brand index: { [slug]: [hex6, svgPath24x24] }. Do not edit manually.`,
    `export type BrandIconTuple = readonly [hex: string, path: string];`,
    `export const BRAND_ICONS: Readonly<Record<string, BrandIconTuple>> = ${JSON.stringify(dataset.entries)};`,
    '',
  ].join('\n');
}

const isCliEntry =
  process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url);

if (isCliEntry) {
  const dataset = buildBrandIconsDataset(REPO_ROOT);
  writeFileSync(BRAND_ICONS_OUTPUT_PATH, renderBrandIconsTs(dataset), 'utf8');
  console.log(
    `Generated brand-icons-data.ts from simple-icons@${dataset.version}: ${dataset.stats.count} brands | raw ${(dataset.stats.rawBytes / 1024).toFixed(1)} KiB | gzip ${(dataset.stats.gzipBytes / 1024).toFixed(1)} KiB | brotli ${(dataset.stats.brotliBytes / 1024).toFixed(1)} KiB (${(dataset.stats.brotliBytes / (1024 * 1024)).toFixed(4)} MiB)`,
  );
}
