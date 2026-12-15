import {
  parseCommaList,
  type UserEndpoint,
  type WireGuardPeer,
  type WireGuardProtocol,
} from './library';

export interface WireGuardConfImportResult {
  endpoint: UserEndpoint;
  warnings: string[];
}

function stripInlineComment(line: string): string {
  const hash = line.indexOf('#');
  const semi = line.indexOf(';');
  const cut = hash >= 0 && semi >= 0 ? Math.min(hash, semi) : Math.max(hash, semi);
  return (cut >= 0 ? line.slice(0, cut) : line).trim();
}

function isIpLiteral(value: string): boolean {
  const trimmed = value.trim();
  if (!trimmed) return false;
  if (/^\d{1,3}(\.\d{1,3}){3}$/.test(trimmed)) {
    return trimmed.split('.').every((octet) => Number(octet) <= 255);
  }
  return trimmed.includes(':') && /^[0-9a-fA-F:]+$/.test(trimmed);
}

function isDefaultRouteCidr(cidr: string): boolean {
  const normalized = cidr.trim().toLowerCase();
  return normalized === '0.0.0.0/0' || normalized === '::/0';
}

/**
 * Parse a standard wg-quick `.conf` document (`[Interface]` + one or more `[Peer]`)
 * into a ZNet Sink `UserEndpoint` with DNS and non-default subnet capture CIDRs.
 */
export function parseWireGuardConf(
  text: string,
  fallbackTag = 'wg-imported',
): WireGuardConfImportResult {
  const warnings: string[] = [];
  const endpoint: UserEndpoint = {
    tag: fallbackTag,
    enabled: true,
    directions: { inbound: false, outbound: true },
    protocol: {
      type: 'wireguard',
      private_key: '',
      addresses: [],
      peers: [],
    },
  };
  const protocol = endpoint.protocol as WireGuardProtocol;

  type Section = 'none' | 'interface' | 'peer';
  let section: Section = 'none';
  let currentPeer: WireGuardPeer | null = null;
  let sawInterface = false;
  const dnsServers: string[] = [];
  const searchDomains: string[] = [];

  const flushPeer = () => {
    if (!currentPeer) return;
    if (currentPeer.public_key.trim() || currentPeer.endpoint?.trim() || currentPeer.allowed_ips.length > 0) {
      if (currentPeer.allowed_ips.length === 0) {
        warnings.push(
          `Peer #${protocol.peers.length + 1} 未声明 AllowedIPs，已留空；请明确填写允许网段（例如 10.66.0.0/24 或 0.0.0.0/0）后再保存`,
        );
      }
      protocol.peers.push(currentPeer);
    }
    currentPeer = null;
  };

  for (const rawLine of text.split(/\r?\n/)) {
    const line = stripInlineComment(rawLine);
    if (!line) continue;

    if (line.startsWith('[') && line.endsWith(']')) {
      const header = line.slice(1, -1).trim().toLowerCase();
      flushPeer();
      if (header === 'interface') {
        section = 'interface';
        sawInterface = true;
      } else if (header === 'peer') {
        section = 'peer';
        currentPeer = { public_key: '', allowed_ips: [] };
      } else {
        section = 'none';
        warnings.push(`已忽略未知分段 [${header}]`);
      }
      continue;
    }

    const eq = line.indexOf('=');
    if (eq <= 0) continue;
    const key = line.slice(0, eq).trim().toLowerCase();
    const value = line.slice(eq + 1).trim();
    if (!value) continue;

    if (section === 'interface') {
      switch (key) {
        case 'privatekey':
          protocol.private_key = value;
          break;
        case 'address':
          for (const cidr of parseCommaList(value)) {
            if (!protocol.addresses.includes(cidr)) protocol.addresses.push(cidr);
          }
          break;
        case 'mtu': {
          const parsed = Number(value);
          if (Number.isInteger(parsed) && parsed >= 68 && parsed <= 65488) {
            protocol.mtu = parsed;
          } else {
            warnings.push(`忽略无效 MTU 值: ${value}`);
          }
          break;
        }
        case 'listenport': {
          const parsed = Number(value);
          if (Number.isInteger(parsed) && parsed >= 1 && parsed <= 65535) {
            endpoint.directions.inbound = true;
            endpoint.listen = { address: '0.0.0.0', port: parsed };
          } else {
            warnings.push(`忽略无效 ListenPort 值: ${value}`);
          }
          break;
        }
        case 'dns':
          for (const item of parseCommaList(value)) {
            if (isIpLiteral(item)) {
              if (!dnsServers.includes(item)) dnsServers.push(item);
            } else if (!searchDomains.includes(item)) {
              searchDomains.push(item);
            }
          }
          break;
        case 'preup':
        case 'postup':
        case 'predown':
        case 'postdown':
        case 'table':
        case 'saveconfig':
        case 'fwmark':
          warnings.push(`wg-quick 系统钩子/路由表选项 ${key} 不由客户端执行，已跳过`);
          break;
        default:
          break;
      }
    } else if (section === 'peer' && currentPeer) {
      switch (key) {
        case 'publickey':
          currentPeer.public_key = value;
          break;
        case 'presharedkey':
          currentPeer.pre_shared_key = value;
          break;
        case 'endpoint':
          currentPeer.endpoint = value;
          break;
        case 'allowedips':
          for (const cidr of parseCommaList(value)) {
            if (!currentPeer.allowed_ips.includes(cidr)) currentPeer.allowed_ips.push(cidr);
          }
          break;
        case 'persistentkeepalive': {
          const parsed = Number(value);
          if (Number.isInteger(parsed) && parsed >= 0 && parsed <= 65535) {
            if (parsed > 0) currentPeer.keepalive_secs = parsed;
          } else {
            warnings.push(`忽略无效 PersistentKeepalive 值: ${value}`);
          }
          break;
        }
        default:
          break;
      }
    }
  }

  flushPeer();

  if (!sawInterface) {
    throw new Error('未找到 [Interface] 分段，请粘贴标准 WireGuard (.conf) 配置');
  }
  if (!protocol.private_key.trim()) {
    throw new Error('[Interface] 缺少 PrivateKey');
  }
  if (protocol.addresses.length === 0) {
    throw new Error('[Interface] 缺少 Address（本机隧道 CIDR）');
  }
  if (protocol.peers.length === 0) {
    throw new Error('未找到有效的 [Peer] 配置');
  }

  if (dnsServers.length > 0) {
    endpoint.dns = {
      servers: dnsServers,
      ...(searchDomains.length > 0 ? { search_domains: searchDomains } : {}),
      use_as_default: false,
    };
  } else if (searchDomains.length > 0) {
    warnings.push(
      `DNS 仅包含搜索域（${searchDomains.join(', ')}）而缺少 DNS 服务器 IP，已跳过；如需启用搜索域请同时填写 DNS 服务器`,
    );
  }

  const captureCidrs: string[] = [];
  for (const peer of protocol.peers) {
    for (const cidr of peer.allowed_ips) {
      if (!isDefaultRouteCidr(cidr) && !captureCidrs.includes(cidr)) {
        captureCidrs.push(cidr);
      }
    }
  }
  if (captureCidrs.length > 0) {
    endpoint.policy = {
      capture_cidrs: captureCidrs,
    };
  }

  return { endpoint, warnings };
}

/** Format a WireGuard `UserEndpoint` back into a standard wg-quick `.conf` string. */
export function formatWireGuardConf(endpoint: UserEndpoint): string {
  if (endpoint.protocol.type !== 'wireguard') {
    throw new Error('仅支持导出 WireGuard 端点配置');
  }
  const wg = endpoint.protocol as WireGuardProtocol;
  const lines: string[] = ['[Interface]'];
  if (wg.private_key.trim()) lines.push(`PrivateKey = ${wg.private_key.trim()}`);
  if (wg.addresses.length > 0) lines.push(`Address = ${wg.addresses.join(', ')}`);
  if (endpoint.directions.inbound && endpoint.listen?.port) {
    lines.push(`ListenPort = ${endpoint.listen.port}`);
  }
  if (wg.mtu && wg.mtu > 0) lines.push(`MTU = ${wg.mtu}`);
  const dnsEntries = [
    ...(endpoint.dns?.servers ?? []),
    ...(endpoint.dns?.search_domains ?? []),
  ];
  if (dnsEntries.length > 0) lines.push(`DNS = ${dnsEntries.join(', ')}`);

  for (const peer of wg.peers) {
    lines.push('', '[Peer]');
    if (peer.public_key.trim()) lines.push(`PublicKey = ${peer.public_key.trim()}`);
    if (peer.pre_shared_key?.trim()) lines.push(`PresharedKey = ${peer.pre_shared_key.trim()}`);
    if (peer.endpoint?.trim()) lines.push(`Endpoint = ${peer.endpoint.trim()}`);
    if (peer.allowed_ips.length > 0) lines.push(`AllowedIPs = ${peer.allowed_ips.join(', ')}`);
    if (peer.keepalive_secs && peer.keepalive_secs > 0) {
      lines.push(`PersistentKeepalive = ${peer.keepalive_secs}`);
    }
  }

  return `${lines.join('\n')}\n`;
}
