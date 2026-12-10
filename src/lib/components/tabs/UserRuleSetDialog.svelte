<script lang="ts">
  import { AlertTriangle, Save } from '@lucide/svelte';
  import * as Dialog from '$lib/components/ui/dialog';
  import * as SegmentedControl from '$lib/components/AppSegmentedControl';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import { Textarea } from '$lib/components/ui/textarea';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';
  import type { SaveUserRuleSetInput, UserRuleSet } from '$lib/types/domain';

  const FORMAT_OPTIONS = [
    { value: 'auto', label: '自动识别' },
    { value: 'zrs', label: 'ZRS 二进制 (.zrs)' },
    { value: 'clash-classical-yaml', label: 'Clash 规则集 (YAML)' },
    { value: 'zero-rule-ir-v1', label: 'Zero Rule IR (JSON)' },
  ];

  let {
    open = $bindable(false),
    editing = null,
    expectedRevision = null,
    saving = false,
    error = '',
    onSubmit,
  }: {
    open?: boolean;
    editing?: UserRuleSet | null;
    expectedRevision?: string | null;
    saving?: boolean;
    error?: string;
    onSubmit: (input: SaveUserRuleSetInput) => Promise<void> | void;
  } = $props();

  let sourceKind = $state<'local' | 'remote'>('local');
  let tag = $state('');
  let name = $state('');
  let rulesText = $state('');
  let remoteUrl = $state('');
  let remoteFormat = $state('auto');
  let localError = $state('');

  const isEditing = $derived(editing !== null);

  let lastSeedKey = '';
  $effect(() => {
    if (!open) {
      lastSeedKey = '';
      return;
    }
    const seedKey = editing ? `edit:${editing.tag}:${editing.lastUpdatedAtUnixMs ?? 0}` : 'create';
    if (seedKey === lastSeedKey) return;
    lastSeedKey = seedKey;
    localError = '';
    if (editing) {
      tag = editing.tag;
      name = editing.name;
      if (editing.source.kind === 'local') {
        sourceKind = 'local';
        rulesText = editing.source.rulesText;
        remoteUrl = '';
        remoteFormat = 'auto';
      } else {
        sourceKind = 'remote';
        remoteUrl = editing.source.url;
        remoteFormat = editing.source.format || 'auto';
        rulesText = '';
      }
    } else {
      sourceKind = 'local';
      tag = '';
      name = '';
      rulesText = '';
      remoteUrl = '';
      remoteFormat = 'auto';
    }
  });

  const nonEmptyRuleLineCount = $derived.by(() => {
    if (sourceKind !== 'local') return 0;
    return rulesText
      .split(/\r?\n/)
      .map((line) => line.trim())
      .filter((line) => line.length > 0 && !line.startsWith('#') && !line.startsWith('//') && !line.startsWith(';'))
      .length;
  });

  function handleSave() {
    localError = '';
    const trimmedTag = tag.trim();
    if (!trimmedTag) {
      localError = '请填写规则集标签（如 corp-domains）。';
      return;
    }
    if (!/^[A-Za-z0-9_-][A-Za-z0-9._-]{0,63}$/.test(trimmedTag)) {
      localError = '标签仅支持字母、数字、点（不能开头）、横杠和下划线，长度 1-64。';
      return;
    }
    const trimmedName = name.trim() || trimmedTag;
    if (sourceKind === 'local') {
      if (nonEmptyRuleLineCount === 0) {
        localError = '请至少填写一条有效规则（域名、IP/CIDR 或 Clash 规则行）。';
        return;
      }
      void onSubmit({
        expectedRevision,
        originalTag: editing?.tag ?? null,
        tag: trimmedTag,
        name: trimmedName,
        source: { kind: 'local', rulesText },
      });
    } else {
      const trimmedUrl = remoteUrl.trim();
      if (!/^https?:\/\//i.test(trimmedUrl)) {
        localError = '远端规则集地址必须以 https:// 或 http:// 开头。';
        return;
      }
      void onSubmit({
        expectedRevision,
        originalTag: editing?.tag ?? null,
        tag: trimmedTag,
        name: trimmedName,
        source: { kind: 'remote', url: trimmedUrl, format: remoteFormat },
      });
    }
  }
</script>

<Dialog.Root bind:open>
  <Dialog.Content class="user-ruleset-dialog">
    <Dialog.Header>
      <Dialog.Title>{isEditing ? `编辑客户端规则集 · ${editing?.tag}` : '新建客户端规则集'}</Dialog.Title>
      <Dialog.Description>
        客户端规则集独立归属应用配置，切换代理配置或刷新订阅不会丢失，可在客户端路由、配置路由和 DNS 分流中直接引用。
      </Dialog.Description>
    </Dialog.Header>

    <Dialog.Body>
      <div class="form-stack">
        <div class="field-group">
          <span class="field-label">规则来源</span>
          <SegmentedControl.Root
            value={sourceKind}
            onValueChange={(value) => {
              sourceKind = value as 'local' | 'remote';
              localError = '';
            }}
            aria-label="客户端规则集来源类型"
          >
            <SegmentedControl.Item value="local">本地编辑（编译为 ZRS）</SegmentedControl.Item>
            <SegmentedControl.Item value="remote">远端 URL（只读缓存）</SegmentedControl.Item>
          </SegmentedControl.Root>
        </div>

        <div class="field-row">
          <div class="field-group">
            <label class="field-label" for="user-rs-tag">规则集标签</label>
            <Input
              id="user-rs-tag"
              bind:value={tag}
              class="font-mono"
              placeholder="例如 corp-domains"
              disabled={saving}
              aria-label="规则集标签"
            />
            <span class="field-hint">路由和 DNS 规则通过此标签引用。</span>
          </div>
          <div class="field-group">
            <label class="field-label" for="user-rs-name">显示名称（可选）</label>
            <Input
              id="user-rs-name"
              bind:value={name}
              placeholder="例如 公司内网域名"
              disabled={saving}
              aria-label="显示名称"
            />
            <span class="field-hint">留空则使用标签名。</span>
          </div>
        </div>

        {#if sourceKind === 'local'}
          <div class="field-group">
            <div class="label-row">
              <label class="field-label" for="user-rs-rules">规则条目（每行一条）</label>
              <span class="line-count">{nonEmptyRuleLineCount} 行有效规则</span>
            </div>
            <Textarea
              id="user-rs-rules"
              bind:value={rulesText}
              class="rules-textarea font-mono"
              placeholder={"# 支持简写或 Clash 格式，保存时自动编译校验为 ZRS\nstarmerx.com\n192.168.1.0/24\n=exact.internal.test\nDOMAIN-SUFFIX,hhhh.dev\nIP-CIDR,10.0.0.0/8"}
              disabled={saving}
              aria-label="本地规则条目"
            />
            <span class="field-hint">
              支持简写（<code>domain.com</code>、<code>=精确域名</code>、<code>*关键词</code>、<code>IP/CIDR</code>）及 Clash 语法（<code>DOMAIN</code>、<code>DOMAIN-SUFFIX</code>、<code>DOMAIN-KEYWORD</code>、<code>IP-CIDR</code>、<code>IP-CIDR6</code>），<code>#</code> 开头为注释。
            </span>
          </div>
        {:else}
          <div class="field-group">
            <label class="field-label" for="user-rs-url">远端地址</label>
            <Input
              id="user-rs-url"
              bind:value={remoteUrl}
              class="font-mono"
              placeholder="https://example.com/rules/corp.zrs"
              disabled={saving}
              aria-label="远端规则集地址"
            />
          </div>
          <div class="field-group">
            <label class="field-label" for="user-rs-format">规则格式</label>
            <FieldSelect
              id="user-rs-format"
              value={remoteFormat}
              onValueChange={(value) => (remoteFormat = value)}
              disabled={saving}
              aria-label="远端规则集格式"
              options={FORMAT_OPTIONS}
            />
            <span class="field-hint">下载后按 SHA-256 校验并缓存；远端匹配内容只读。</span>
          </div>
        {/if}

        {#if localError || error}
          <div class="form-error" role="alert">
            <AlertTriangle class="h-3.5 w-3.5 shrink-0" />
            <span>{localError || error}</span>
          </div>
        {/if}
      </div>
    </Dialog.Body>

    <Dialog.Footer>
      <Button variant="outline" disabled={saving} onclick={() => (open = false)}>取消</Button>
      <Button disabled={saving} onclick={handleSave}>
        <Save class="h-3.5 w-3.5" />
        <span>{saving ? '编译并保存中…' : isEditing ? '保存修改' : '创建规则集'}</span>
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>

<style>
  :global(.user-ruleset-dialog) {
    width: min(560px, 94vw);
  }
  .form-stack {
    display: flex;
    flex-direction: column;
    gap: 12px;
  }
  .field-row {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    gap: 10px;
  }
  @media (max-width: 520px) {
    .field-row {
      grid-template-columns: 1fr;
    }
  }
  .field-group {
    display: flex;
    flex-direction: column;
    gap: 5px;
    min-width: 0;
  }
  .label-row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
  }
  .field-label {
    font-size: 12px;
    font-weight: 500;
    color: var(--foreground);
  }
  .line-count {
    font-size: 11px;
    color: var(--muted-foreground);
    font-variant-numeric: tabular-nums;
  }
  .field-hint {
    font-size: 11px;
    color: var(--muted-foreground);
    line-height: 1.45;
  }
  .field-hint code {
    font-family: var(--font-mono);
    font-size: 10.5px;
    background: var(--muted);
    padding: 0 4px;
    border-radius: 3px;
  }
  :global(.rules-textarea) {
    min-height: 170px;
    max-height: 300px;
    font-size: 12px;
    line-height: 1.5;
    resize: vertical;
  }
  .form-error {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    padding: 8px 10px;
    border-radius: 8px;
    font-size: 12px;
    color: var(--destructive);
    background: color-mix(in srgb, var(--destructive) 8%, transparent);
    border: 1px solid color-mix(in srgb, var(--destructive) 28%, transparent);
  }
</style>
