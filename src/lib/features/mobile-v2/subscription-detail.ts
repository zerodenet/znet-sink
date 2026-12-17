// Never interpolate host strings (including diagnostic keys) into a sheet.
const main = {
  html: '正文解码：返回网页', utf8: '正文解码：不是 UTF-8 文本', empty_body: '响应正文为空',
  encoding: '响应编码不支持', gzip: '压缩正文损坏或不完整', too_large: '响应或解码大小超限',
  decrypt: '正文解密失败', no_usable_nodes: '没有可用节点', yaml_syntax: 'YAML 或封装解码失败',
  json_response: '返回的 JSON 不是可用配置', plain_zero: '不支持明文 Zero 配置',
  clash: 'Clash 配置无效', sing_box: 'sing-box 配置无效或协议不支持', surge: 'Surge 配置无效或协议不支持',
  uri: '节点链接格式或协议不支持', base64: 'Base64 配置无效', unknown_format: '无法识别配置格式',
  parse: '配置解析失败', provider_source: '代理提供者声明解析失败', provider_resolve: '代理提供者合并失败',
  proxy_provider: '代理提供者声明或内容无效', provider_missing: '代理提供者引用或返回结果不完整',
  group_filter: '分组或提供者筛选失败', group_pruned: '分组无法保留', relay: '节点中继关系无效',
  proxy_list: '节点列表缺失或结构无效', rule_list: '规则列表结构无效', rule_non_string: '规则不是文本',
  rule_final_position: '最终规则不在末尾', rule_arity: '规则字段数不符', rule_option: '规则选项不支持',
  rule_target_missing: '规则目标不可用', rule_target_group_pruned: '规则目标分组未能保留',
  rule_kind: '规则类型或条件无法转换', rule_provider_missing: '规则集声明缺失或无效',
  rule_provider_type: '规则集来源类型不支持', rule_provider_behavior: '规则集行为类型不支持',
  rule_provider_format: '规则集声明格式不支持', rule_provider_url: '规则集地址缺失或无效',
  invalid_304: '服务器返回不可复用的 304', compose: '配置组合失败', validate: '候选配置校验失败',
  route: '下载路由不可用', transport: '网络传输失败',
  transport_timeout: '网络请求超时', transport_connect: '建立连接失败',
  transport_response_body: '响应正文读取失败', transport_other: '其他网络传输错误',
  admission_denied: '请求未获准入', permission_denied: '请求权限不足', disabled: '下载能力未启用',
  busy: '下载能力繁忙', revoked: '请求授权已撤销', expired: '请求授权已过期',
  deadline: '已到请求截止时间', cancelled: '请求已取消', budget_exceeded: '请求超出限制',
  invalid_request: '请求无效', decode_cancelled: '解码时同步已失效', worker: '下载任务中断',
};
const connectStages = {
  refused: '连接被拒绝', unreachable: '网络或主机不可达', tls: 'TLS 握手失败', unexpected_eof: '连接提前关闭',
};
const formats = {
  zero_base64_json: 'Zero JSON', clash_yaml: 'Clash YAML', uri: '节点 URI', sing_box: 'sing-box', surge: 'Surge',
};
const agents = {
  clash_meta: 'Clash.Meta', mihomo: 'mihomo', clash_verge: 'Clash Verge', sing_box: 'sing-box',
  v2ray: 'v2rayN', shadowrocket: 'Shadowrocket', surge: 'Surge', zero: 'Zero',
  zero_combo: 'Zero 组合兼容',
};

export function mainDownloadLabel(value: unknown, savedSource?: unknown) {
  const data = value as { builtinAgent?: unknown; attempts?: unknown;
    source?: { parsedFormat?: unknown; base64Wrapped?: unknown } } | null;
  const agent = label(agents, data?.builtinAgent);
  const source = data?.source ?? (savedSource as { parsedFormat?: unknown; base64Wrapped?: unknown } | null);
  const format = label(formats, source?.parsedFormat);
  const wrapped = source?.base64Wrapped;
  const attempts = data?.attempts;
  const parts = [
    format && typeof wrapped === 'boolean' && (data?.source ? '解析分支：' : '已保存格式：') + format +
      (wrapped ? '（Base64）' : '（无 Base64）'),
    agent && '内置 UA：' + agent,
    position(attempts) && attempts <= 8 && '尝试 UA 数：' + attempts,
  ].filter(Boolean);
  return parts.length ? parts.join('，') + '。' : undefined;
}
const providerFailures = {
  provider_table: '声明集合不是映射',
  provider_limit: '声明数量超过安全上限',
  provider_name: '声明名称为空',
  provider_entry: '声明不是映射',
  provider_merge: '声明合并结构无效或不支持',
  provider_type: '不支持此来源类型',
  provider_url_missing: '缺少有效的地址文本',
  provider_url_invalid: '地址格式或安全校验未通过',
  provider_filter: '包含筛选条件不是文本',
  provider_exclude: '排除筛选条件不是文本',
  provider_empty: '内容为空',
  provider_envelope: '内容含响应封装字段',
  provider_shape: '节点列表缺失或结构无效',
  provider_format: '无法识别正文格式',
  provider_uri: '节点链接格式或协议不支持',
  provider_base64_uri: '解码后的节点链接格式或协议不支持',
};
const sets = {
  lease: '请求授权失败', route: '下载路由不可用', budget: '请求超限', policy: '请求受限',
  transport: '网络传输失败', take: '读取响应失败', worker: '下载任务中断', invalid_304: '无法复用 304 响应',
  http_408: '请求超时（408）', http_429: '请求过多（429）', http_4xx: '服务器返回 4xx',
  http_5xx: '服务器返回 5xx', http_other: '响应状态异常', empty_body: '响应正文为空',
  encoding: '响应编码不支持', utf8: '不是 UTF-8 文本', yaml: 'YAML 解析失败', shape: '正文结构无效',
  unsupported_format: '格式不支持', empty_set: '没有有效条目', ir: '规则中间格式无效',
  compile: '编译失败', encode: '编译结果编码失败', checksum: '校验和错误', verify: '产物验证失败',
  write: '写入失败', readback: '回读失败', metadata: '元数据保存失败',
};
const entries = {
  non_string: '条目不是文本', missing_value: '缺少条件值', unsupported_kind: '类型不支持',
  unsupported_option: '选项不支持', unsupported_no_resolve: '不支持禁用解析选项', extra_arguments: '参数过多',
  invalid_value: '条目值无效', unsupported_pattern: '条目模式不支持',
};
const ruleOptions = {
  no_resolve: '禁用解析', src: '源地址', empty: '空选项', other: '其他选项',
};
const categories = {
  final: '最终规则', rule_set: '规则集引用', non_string: '非文本',
  domain: '域名', domain_suffix: '域名后缀', domain_keyword: '域名关键词', ip_cidr: 'IP 网段', ip_cidr6: 'IPv6 网段',
  process_name: '进程名', process_path: '进程路径', domain_regex: '域名正则', domain_wildcard: '域名通配符',
  ip_asn: '自治系统', src_ip_asn: '来源自治系统', ip_suffix: 'IP 后缀', src_ip_suffix: '来源 IP 后缀',
  geoip: '地理地址', src_geoip: '来源地理地址', geosite: '站点分类', src_ip_cidr: '源网段',
  dst_port: '目标端口', src_port: '源端口', in_port: '入站端口', dscp: 'DSCP',
  network: '网络类型', uid: 'UID', in_type: '入站类型', in_user: '入站用户', in_name: '入站名称',
  rematch_name: '重匹配名称', process_name_regex: '进程名正则', process_path_regex: '进程路径正则',
  process_name_wildcard: '进程名通配符', process_path_wildcard: '进程路径通配符',
  user_agent: '客户端标识', url_regex: '地址正则', script: '脚本', sub_rule: '子规则',
  logical: '逻辑组合', other: '其他类型',
};

function label(labels: Record<string, string>, key: unknown) {
  return typeof key === 'string' && Object.prototype.hasOwnProperty.call(labels, key) ? labels[key] : undefined;
}
function position(n: unknown): n is number {
  return typeof n === 'number' && Number.isSafeInteger(n) && n > 0;
}

const declarationFormats = {
  declared_mrs: 'MRS', unknown_token: '未识别', non_string: '非文本', declared_domain_set: 'domain-set',
};
const declarationBehaviors = {
  omitted_or_empty: '未填写或为空', domain: '域名', ipcidr: 'IP 网段', classical: '经典规则',
};

function declarationLabel(value: unknown): string {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return '';
  const keys = Object.keys(value);
  if (keys.length !== 3 || !['stage', 'format_class', 'behavior_class'].every(key => keys.includes(key))) return '';
  const { stage, format_class, behavior_class } = value as Record<string, unknown>;
  if (stage !== 'declaration') return '';
  if (format_class === 'declared_domain_set' && behavior_class !== 'ipcidr' && behavior_class !== 'classical') return '';
  const format = label(declarationFormats, format_class);
  const behavior = label(declarationBehaviors, behavior_class);
  return format && behavior ? `声明格式：${format}，行为：${behavior}。` : '';
}

const graphCauses = {
  list: '分组声明不是列表', graph_group: '分组结构或引用图校验失败', graph_outbound: '出站配置校验失败',
  graph_conflict: '图中标识冲突', graph_target: '路由目标校验失败', graph_schema: '配置结构校验失败', graph_other: '配置图校验失败',
};
const groupCauses = {
  name: '名称无效', outbound_conflict: '与出站同名', group_conflict: '与此前分组重名',
  group_type: '类型不支持', member_list: '显式成员不是列表',
};
const memberCauses = { member_type: '不是文本', member_empty: '为空', member_reference: '引用无法解析' };
const bindings = { explicit: '显式成员', providers: '提供者', include: '自动纳入', mixed: '混合声明', unspecified: '未指定成员' };

function groupLabel(value: unknown): string {
  if (!value || typeof value !== 'object' || Array.isArray(value)) return '';
  const keys = Object.keys(value);
  const exact = (...fields: string[]) => keys.length === fields.length && fields.every(key => keys.includes(key));
  const { cause, group_index: g, member_index: m, declared_groups: before, converted_groups: after, binding } = value as Record<string, unknown>;
  const valid = (n: unknown): n is number => position(n) && n <= 65535;
  if (exact('cause')) return label(graphCauses, cause) ?? '';
  if (valid(before) && (after === 0 || valid(after))) {
    const counts = '声明 ' + before + ' 组，转换后 ' + after + ' 组';
    if (cause === 'count' && exact('cause', 'declared_groups', 'converted_groups') && after < before) return counts;
    const source = label(bindings, binding);
    if (cause === 'alignment' && exact('cause', 'group_index', 'declared_groups', 'converted_groups', 'binding')
        && source && valid(g) && g <= before && g <= after + 1) {
      return counts + '；原第 ' + g + ' 组首次错位，' + source;
    }
  }
  if (!valid(g)) return '';
  const group = label(groupCauses, cause);
  if (group && exact('cause', 'group_index')) return '原第 ' + g + ' 组' + group;
  const member = label(memberCauses, cause);
  return member && valid(m) && exact('cause', 'group_index', 'member_index')
    ? '原第 ' + g + ' 组第 ' + m + ' 个显式成员' + member : '';
}

function nodeCounts(kind: unknown) {
  const nodes = (kind as { nodes?: { unsupported?: unknown; invalid?: unknown; duplicate?: unknown } } | null)?.nodes;
  if (!nodes) return '';
  return [
    position(nodes.unsupported) && '协议不支持 ' + nodes.unsupported,
    position(nodes.invalid) && '节点字段或选项无法转换 ' + nodes.invalid,
    position(nodes.duplicate) && '重复或保留标识 ' + nodes.duplicate,
  ].filter(Boolean).join('，');
}

const nodeSources = { main: '主文', provider: '提供者', provider_uri: '提供者链接' };
const nodeProtocols = {
  shadowsocks: 'SS', ssr: 'SSR', vmess: 'VMess', vless: 'VLESS', trojan: 'Trojan', socks5: 'SOCKS5',
  http: 'HTTP', hysteria2: 'Hysteria 2', hysteria: 'Hysteria', mieru: 'Mieru', other: '其他协议',
};
const nodeReasons = {
  shape: '条目结构', identity: '标识或协议缺失', dialer: '中转声明', unsupported: '协议不支持',
  endpoint: '端点格式', authentication: '认证信息', plugin: '插件不支持', transport: '传输选项',
  web_socket: 'WebSocket 组合', grpc: 'gRPC 组合', reality: 'REALITY 组合', obfuscation: '混淆选项',
  tls: 'TLS 配置组合', option: '参数组合', uri: '链接解析', prefix_limit: '标识长度超限',
  special: '特殊出站', kernel_schema: '内核结构校验', kernel_protocol: '内核协议校验', kernel_other: '内核其他校验',
};

// Profile detail only. Conditions describe the admission policy, not proven causes.
export function nodeIssueLabel(detail: unknown, expected: 'blocking' | 'advisory'): string {
  const data = detail as { source?: unknown; kind?: unknown; index?: unknown; node_issues?: unknown } | null;
  if (!data || (data.source !== 'main' && data.source !== 'rule')) return '';
  const invalid = (data.kind as { nodes?: { invalid?: unknown } } | null)?.nodes?.invalid;
  if (invalid !== undefined) {
    if (data.source !== 'main' || !position(invalid)) return '';
  } else if (expected === 'advisory' || (!label(main, data.kind) && !label(providerFailures, data.kind))
      || (data.source === 'rule' && !position(data.index))) return '';
  const exact = (value: unknown, keys: string[]): value is Record<string, unknown> =>
    !!value && typeof value === 'object' && !Array.isArray(value) && Object.keys(value).length === keys.length
      && keys.every(key => Object.prototype.hasOwnProperty.call(value, key));
  const info = data.node_issues;
  const flags = ['dynamic', 'relay', 'provider', 'ambiguous', 'duplicates'];
  if (!exact(info, ['disposition', 'rows', 'other', ...flags]) || info.disposition !== expected
      || !Array.isArray(info.rows) || !info.rows.length || info.rows.length > 8
      || flags.some(key => typeof info[key] !== 'boolean' || (expected === 'advisory' && info[key]))
      || !(info.other === 0 || (position(info.other) && info.rows.length === 8))) return '';
  const parts: string[] = [];
  const seen = new Set<string>();
  let total = info.other;
  for (const row of info.rows) {
    if (!exact(row, ['source', 'protocol', 'reason', 'count']) || !position(row.count)) return '';
    const source = label(nodeSources, row.source);
    const protocol = label(nodeProtocols, row.protocol);
    const reason = label(nodeReasons, row.reason);
    if (!source || !protocol || !reason || (row.source !== 'main' && !info.provider)
        || (row.source === 'provider_uri') !== (row.reason === 'uri')
        || ((row.reason === 'prefix_limit' || row.reason === 'unsupported') && row.source !== 'provider')) return '';
    const key = source + ' ' + protocol + ' ' + reason;
    total += row.count;
    if (seen.has(key) || total > 65535) return '';
    seen.add(key);
    parts.push(key + ' ×' + row.count);
  }
  if (invalid !== undefined && total !== invalid) return '';
  if (info.provider && !info.other && info.rows.every(row => row.source === 'main')) return '';
  if (info.other) parts.push('其余 ' + info.other + ' 项');
  const conditions = [info.dynamic && '动态字段', info.relay && '中转', info.provider && '提供者无效项',
    info.ambiguous && '保留标识', info.duplicates && '重复标识'].filter(Boolean);
  return (expected === 'blocking' ? '本次候选受阻' : '节点仅提示') + '：' + parts.join('，') + '。'
    + (conditions.length ? '保守校验条件：' + conditions.join('、') + '。' : '');
}

export function nodeWarningLabel(detail: unknown) {
  const data = detail as { source?: unknown; kind?: unknown } | null;
  const counts = data?.source === 'main' && nodeCounts(data.kind);
  return counts ? '部分节点未导入：' + counts + '。' : undefined;
}

export function subscriptionDetail(reason: unknown, detail: unknown, ruleFailure: boolean): string | undefined {
  const data = detail as {
    source?: unknown; kind?: unknown; index?: unknown; total?: unknown; failure?: unknown; declaration?: unknown; group?: unknown;
    category?: unknown; fields?: unknown; option?: unknown; condition?: unknown; path?: unknown; connect_stage?: unknown;
  } | null;
  if (data?.source === 'rule' && reason === 'subscription_parse' && position(data.index)) {
    const cause = label(main, data.kind);
    const category = label(categories, data.category);
    const fields = position(data.fields) ? '，字段数：' + data.fields : '';
    const option = label(ruleOptions, data.option);
    const optionText = option ? '，选项分类：' + option : '';
    const condition = label(categories, data.condition);
    const conditionText = condition ? '，子类型：' + condition : '';
    const pathParts = Array.isArray(data.path) ? data.path : [];
    const path = pathParts.length > 0 && pathParts.length <= 32 && pathParts.every(position)
      ? pathParts.join('/') : undefined;
    const pathText = path ? '，子条件路径：' + path + '，层级：' + pathParts.length : '';
    if (cause) return '主订阅第 ' + data.index + ' 条规则：' + cause + (category ? '（' + category + '）' : '') + fields + optionText + conditionText + pathText + '。';
  }
  if (data?.source === 'main' && !ruleFailure) {
    if (reason === 'subscription_parse' && data.kind === 'group_pruned') {
      const detail = Object.keys(data).every(key => ['source', 'kind', 'group', 'node_issues'].includes(key)) ? groupLabel(data.group) : '';
      return '主订阅解析：分组无法保留' + (detail ? '（' + detail + '）' : '') + '。';
    }
    if (reason === 'subscription_download' && data.kind === 'transport_connect') {
      const stage = data.index == null && Object.prototype.hasOwnProperty.call(data, 'connect_stage')
        ? label(connectStages, data.connect_stage) : undefined;
      return `主订阅下载：${stage ?? main.transport_connect}。`;
    }
    if (data.kind === 'validate') {
      if (reason === 'kernel_config_schema') return '候选配置结构未通过内核校验。';
      if (reason === 'kernel_dns_validation') return '候选配置的 DNS 设置未通过内核校验。';
    }
    if (reason === 'subscription_parse' && data.kind === 'route') return '主订阅解析：路由配置不完整。';
    const provider = reason === 'provider_download' || reason === 'provider_http';
    const stage = provider ? '代理提供者' : reason === 'subscription_parse' ? '主订阅解析'
      : reason === 'subscription_candidate' ? '候选配置' : reason === 'subscription_download' || reason === 'subscription_http' ? '主订阅下载' : null;
    if (!stage) return;
    const providerCause = label(providerFailures, data.kind);
    if (providerCause && reason === 'subscription_parse') {
      const where = position(data.index) ? '第 ' + data.index + ' 个' : '';
      return '主订阅' + where + '代理提供者：' + providerCause + '。';
    }
    const counts = reason === 'subscription_parse' && nodeCounts(data.kind);
    if (counts) return '主订阅节点转换：' + counts + '。';
    const status = (data.kind as { http?: { status?: unknown } } | null)?.http?.status;
    const cause = position(status) && status >= 100 && status <= 599 ? '服务器响应状态 ' + status : label(main, data.kind);
    const unit = provider ? ' 个' : data.kind === 'group_filter' ? ' 个分组' : ' 条规则';
    const where = position(data.index) ? '第 ' + data.index + unit : '';
    const declaration = reason === 'subscription_parse' && data.kind === 'rule_provider_format' && position(data.index)
      ? declarationLabel(data.declaration) : '';
    if (cause) return stage + where + '：' + cause + '。' + declaration;
  }
  if (data?.source !== 'rules' || !ruleFailure || !position(data.index) || !position(data.total) || data.index > data.total) return;
  const prefix = '必要规则集（' + data.index + '/' + data.total + '）';
  const entry = (data.failure as { classical?: { index?: unknown; kind?: unknown; rule?: unknown; arguments?: unknown } } | null)?.classical;
  const cause = label(entries, entry?.kind);
  if (entry && cause && position(entry.index)) {
    const category = label(categories, entry.rule);
    const count = position(entry.arguments) ? '，参数个数：' + entry.arguments : '';
    return prefix + '第 ' + entry.index + ' 条：' + cause + (category ? '（' + category + '）' : '') + count + '。';
  }
  const failure = label(sets, data.failure);
  if (failure) return prefix + '：' + failure + '。';
}
