export type DnsMode = 'real' | 'fake_ip';
export type DnsServerType = 'system' | 'udp' | 'doh' | 'dot' | 'doq';
export type DnsAddressFamilyPolicy = 'ipv4_only' | 'ipv6_only' | 'prefer_ipv4' | 'prefer_ipv6';

export interface DnsServerConfig {
  type: DnsServerType;
  host?: string;
  port?: number;
  path?: string;
  bootstrap?: string[];
  server_name?: string;
  detour?: string;
  [key: string]: unknown;
}

export interface DnsDispatchConfig {
  condition: Record<string, unknown>;
  server: string;
  [key: string]: unknown;
}

export interface DnsCacheConfig {
  max_entries: number;
  max_ttl_seconds?: number;
  [key: string]: unknown;
}

export interface DnsReverseMappingConfig {
  max_entries: number;
  max_domains_per_address: number;
  max_ttl_seconds: number;
  [key: string]: unknown;
}

export interface DnsPolicyConfig {
  timeout_ms?: number;
  server_timeout_ms?: Record<string, number>;
  fallback_servers?: string[];
  node_server?: string;
  node_fallback_servers?: string[];
  direct_server?: string;
  direct_fallback_servers?: string[];
  reject_address_cidrs?: string[];
  address_family?: DnsAddressFamilyPolicy;
  [key: string]: unknown;
}

export type DnsAnswerConfig =
  | { type: 'real'; [key: string]: unknown }
  | {
      type: 'fake_ip';
      cidr: string;
      ipv6_cidr?: string;
      ttl_seconds: number;
      max_entries?: number;
      exclude_domains: string[];
      [key: string]: unknown;
    };

export interface DnsConfig {
  servers: Record<string, DnsServerConfig>;
  default_server: string;
  dispatch: DnsDispatchConfig[];
  cache?: DnsCacheConfig;
  reverse_mapping?: DnsReverseMappingConfig;
  answer: DnsAnswerConfig;
  policy?: DnsPolicyConfig;
  [key: string]: unknown;
}

export interface DnsSettingsDraft {
  mode: DnsMode;
  dns: DnsConfig;
  dnsHijack: boolean;
  advanced: boolean;
}

export interface DnsSettingsInput {
  config: DnsConfig;
  dnsHijack?: boolean;
  disabled?: boolean;
  expectedDigest?: string;
}

export interface DnsEditSnapshot {
  config: DnsConfig;
  dnsHijack: boolean;
  disabled: boolean;
  digest: string;
}

export interface DnsDraftIssue {
  field: string;
  message: string;
  severity: 'error' | 'warning';
}
