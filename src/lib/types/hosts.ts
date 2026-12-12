export interface ClientHostsEntry {
  id: string;
  pattern: string;
  addresses: string[];
  enabled: boolean;
  comment?: string;
}

export interface ClientMountedHostsFile {
  id: string;
  name: string;
  path: string;
  enabled: boolean;
}

export interface ClientHostsConfig {
  entries: ClientHostsEntry[];
  mountedFiles: ClientMountedHostsFile[];
}

export interface HostsParseWarning {
  lineNumber: number;
  message: string;
}

export interface MountedHostsFileStatus {
  id: string;
  name: string;
  path: string;
  enabled: boolean;
  readable: boolean;
  entryCount: number;
  warningCount: number;
  warnings: HostsParseWarning[];
  error?: string;
  modifiedAtUnixMs?: number;
}

export type EffectiveHostSourceKind = 'manual' | 'mounted_file' | 'profile';

export interface EffectiveHostEntry {
  pattern: string;
  addresses: string[];
  sourceKind: EffectiveHostSourceKind;
  sourceLabel: string;
  wildcard: boolean;
  overriddenSources?: string[];
}

export interface HostsSnapshot {
  config: ClientHostsConfig;
  systemHostsPath: string;
  systemHostsReadable: boolean;
  activeProfileName?: string | null;
  mountedFileStatuses: MountedHostsFileStatus[];
  effectiveEntries: EffectiveHostEntry[];
  hasWildcardEntries: boolean;
}

export function normalizeHostPattern(raw: string): { ok: true; value: string } | { ok: false; error: string } {
  const trimmed = raw.trim();
  if (!trimmed) return { ok: false, error: '域名不能为空' };
  if (/\s/.test(trimmed)) return { ok: false, error: `域名「${trimmed}」不能包含空白字符` };
  const normalized = trimmed.replace(/\.+$/, '').toLowerCase();
  if (!normalized) return { ok: false, error: `域名「${trimmed}」无效` };
  if (normalized.length > 253) return { ok: false, error: `域名「${trimmed}」长度超过 253 字节` };

  let domainPart = normalized;
  if (normalized.startsWith('*.')) {
    const suffix = normalized.slice(2);
    if (!suffix || suffix.startsWith('.') || suffix.includes('*')) {
      return { ok: false, error: `通配符「${trimmed}」无效，仅支持 *.example.com 形式` };
    }
    domainPart = suffix;
  } else if (normalized.includes('*')) {
    return { ok: false, error: `通配符「${trimmed}」无效，仅支持前导 *.example.com 形式` };
  }

  for (const label of domainPart.split('.')) {
    if (!label || label.length > 63) {
      return { ok: false, error: `域名「${trimmed}」包含空标签或超长标签` };
    }
  }
  return { ok: true, value: normalized };
}

export function parseHostAddressesInput(raw: string): string[] {
  const tokens = raw
    .split(/[\s,;，；]+/)
    .map((item) => item.trim())
    .filter(Boolean);
  return Array.from(new Set(tokens));
}

export function isLikelyIpAddress(value: string): boolean {
  const v = value.trim();
  if (!v) return false;
  // IPv4
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(v)) {
    return v.split('.').every((part) => {
      const n = Number(part);
      return Number.isInteger(n) && n >= 0 && n <= 255;
    });
  }
  // IPv6 (basic syntactic check; Rust performs authoritative IpAddr::parse)
  return v.includes(':') && /^[0-9a-fA-F:.]+$/.test(v);
}

export function cloneHostsConfig(config: ClientHostsConfig): ClientHostsConfig {
  return {
    entries: config.entries.map((entry) => ({
      id: entry.id,
      pattern: entry.pattern,
      addresses: [...entry.addresses],
      enabled: entry.enabled,
      ...(entry.comment ? { comment: entry.comment } : {}),
    })),
    mountedFiles: config.mountedFiles.map((file) => ({
      id: file.id,
      name: file.name,
      path: file.path,
      enabled: file.enabled,
    })),
  };
}
