export interface HostPluginThemeSnapshot {
  mode: 'light' | 'dark';
  tokens: Record<string, string>;
}

export const PLUGIN_THEME_TOKENS = [
  ['--background', '#f2f2f5'],
  ['--foreground', '#1a1a1e'],
  ['--card', '#ffffff'],
  ['--border', 'rgba(0,0,0,.055)'],
  ['--surface', 'rgba(255,255,255,.65)'],
  ['--primary', '#18181b'],
  ['--primary-foreground', '#fafafa'],
  ['--secondary', '#e7e7ec'],
  ['--secondary-foreground', '#27272a'],
  ['--input', 'rgba(24,24,27,.14)'],
  ['--ring', '#2563eb'],
  ['--muted', 'rgba(0,0,0,.04)'],
  ['--muted-foreground', '#78788c'],
  ['--accent', 'rgba(59,130,246,.08)'],
  ['--accent-foreground', '#1d4ed8'],
  ['--destructive', '#ef4444'],
  ['--success', '#22c55e'],
  ['--warning', '#f59e0b'],
  ['--radius', '0.5rem'],
  ['--font-sans', 'system-ui,-apple-system,sans-serif'],
  ['--font-mono', 'ui-monospace,SFMono-Regular,Menlo,Monaco,Consolas,monospace'],
] as const;

export function sanitizeCssValue(value: string, fallback: string): string {
  const cleaned = value.trim().replace(/[<>{};]/g, '');
  return cleaned || fallback;
}

export function readHostThemeSnapshot(): HostPluginThemeSnapshot {
  const root = document.documentElement;
  const computed = getComputedStyle(root);
  const tokens: Record<string, string> = {};
  for (const [name, fallback] of PLUGIN_THEME_TOKENS) {
    tokens[name] = sanitizeCssValue(computed.getPropertyValue(name), fallback);
  }
  const mode: 'light' | 'dark' = root.classList.contains('dark') ? 'dark' : 'light';
  return { mode, tokens };
}

export function formatThemeCssDeclarations(snapshot: HostPluginThemeSnapshot): string {
  return Object.entries(snapshot.tokens)
    .map(([name, value]) => `${name}:${value}`)
    .join(';');
}
