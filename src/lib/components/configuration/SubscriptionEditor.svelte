<script lang="ts">
  import { addSubscriptionConfig, syncSubscriptionConfig, updateProxyConfig } from '$lib/services/config';
  import { canonicalSubscriptionFormat } from '$lib/features/configuration/catalog';
  import {
    DEFAULT_SUBSCRIPTION_INTERVAL_SECS,
    subscriptionIntervalFields,
    subscriptionIntervalUnits,
  } from '$lib/features/configuration/subscription-interval';
  import { getAppErrorMessage } from '$lib/services/core';
  import type { ProxyConfig } from '$lib/types/domain';
  import * as Dialog from '$lib/components/ui/dialog';
  import { Input } from '$lib/components/ui/input';
  import { Button } from '$lib/components/ui/button';
  import { Choice } from '$lib/components/ui/choice';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';

  let {
    config = null,
    onsaved,
    onclose,
  }: {
    config?: ProxyConfig | null;
    onsaved: () => Promise<void>;
    onclose: () => void;
  } = $props();

  const formats = [
    { value: 'auto', label: '自动检测' },
    { value: 'zero-base64-json', label: 'Zero' },
    { value: 'clash-yaml', label: 'Clash' },
    { value: 'uri', label: '节点链接 (URI)' },
  ];

  let name = $state('');
  let url = $state('');
  let format = $state('auto');
  let intervalAmount = $state<number | undefined>(undefined);
  let intervalUnit = $state('3600');
  let userAgent = $state('');
  let enabled = $state(true);
  let useProxy = $state(false);
  let useProxyTouched = $state(false);
  const interval = $derived(intervalUnit === '0' ? 0 : (intervalAmount ?? NaN) * Number(intervalUnit));
  let saving = $state(false);
  let error = $state('');
  let savedConfigId = $state<string | null>(null);

  $effect(() => {
    const sub = config?.subscription ?? null;
    name = config?.name ?? '';
    url = sub?.url ?? '';
    format = canonicalSubscriptionFormat(sub?.format ?? 'auto');
    const fields = subscriptionIntervalFields(sub ? (sub.updateIntervalSecs ?? 0) : DEFAULT_SUBSCRIPTION_INTERVAL_SECS);
    intervalAmount = fields.amount;
    intervalUnit = fields.unit;
    userAgent = sub?.userAgent ?? '';
    enabled = sub?.enabled ?? true;
    useProxy = sub?.useProxy ?? false;
    useProxyTouched = false;
  });

  async function save() {
    if (saving || config?.managedSource) return;
    saving = true;
    error = '';
    try {
      if (!name.trim() || !url.trim()) throw new Error('请输入名称和订阅地址');
      if (intervalUnit !== '0' && (!Number.isSafeInteger(interval) || interval < 60)) {
        throw new Error('更新间隔至少为 1 分钟');
      }
      const updateIntervalSecs = intervalUnit === '0' ? 0 : interval;
      const existingId = config?.id ?? savedConfigId;
      const useProxyPatch = !config || config.subscription?.useProxy != null || useProxyTouched ? useProxy : undefined;

      if (!existingId) {
        const outcome = await addSubscriptionConfig({
          name: name.trim(),
          url: url.trim(),
          format,
          enabled,
          updateIntervalSecs,
          userAgent: userAgent.trim() || null,
          useProxy: useProxyPatch,
        });
        savedConfigId = outcome.config.id;
        if (outcome.config.subscription?.lastError) {
          error = `订阅配置已创建，首次下载失败：${outcome.config.subscription.lastError}。可直接修改地址后重试，或关闭此窗口稍后更新。`;
          await onsaved();
          return;
        }
      } else {
        if (config && !Number.isSafeInteger(config.revision)) throw new Error('修订无法确认，请刷新配置列表');
        await updateProxyConfig({
          id: existingId,
          expectedRevision: config?.revision,
          name: name.trim(),
          subscription: {
            url: url.trim(),
            format,
            enabled,
            updateIntervalSecs,
            userAgent: userAgent.trim() || null,
            useProxy: useProxyPatch,
          },
        });
        if (!config) {
          // Retrying initial sync after earlier creation failure
          const outcome = await syncSubscriptionConfig(existingId);
          if (outcome.config.subscription?.lastError) {
            error = `配置属性已保存，更新仍失败：${outcome.config.subscription.lastError}`;
            await onsaved();
            return;
          }
        }
      }

      await onsaved();
      onclose();
    } catch (cause) {
      error = getAppErrorMessage(cause, '保存订阅配置失败');
    } finally {
      saving = false;
    }
  }
</script>

<Dialog.Root open onOpenChange={(value) => { if (!value && !saving) onclose(); }}>
  <Dialog.Content>
    <Dialog.Header>
      <Dialog.Title>{config ? '编辑订阅属性' : '添加订阅配置'}</Dialog.Title>
      <Dialog.Description>
        订阅是代理配置的可选属性；更新成功后将直接替换该配置正文，并保留配置 ID、节点选择和客户端全局设置。
      </Dialog.Description>
    </Dialog.Header>
    <Dialog.Body class="grid gap-[15px]">
      <label class="grid gap-2">名称<Input bind:value={name} disabled={saving} /></label>
      <label class="grid gap-2">订阅地址<Input bind:value={url} type="url" disabled={saving} /></label>
      <FieldSelect bind:value={format} options={formats} disabled={saving} aria-label="订阅格式" />
      <div class="grid gap-2">
        <span>更新间隔</span>
        <div class="grid grid-cols-[minmax(0,1fr)_7rem] gap-2">
          <Input
            aria-label="更新间隔"
            type="number"
            min={intervalUnit === '1' ? 60 : 1}
            step={1}
            bind:value={intervalAmount}
            disabled={saving || intervalUnit === '0'}
          />
          <FieldSelect
            aria-label="更新间隔单位"
            bind:value={intervalUnit}
            options={subscriptionIntervalUnits}
            disabled={saving}
          />
        </div>
      </div>
      <label class="flex gap-2">
        <Choice bind:checked={enabled} disabled={saving} />参与自动更新（关闭后仍可手动更新）
      </label>
      <div class="contents" onchange={() => { useProxyTouched = true; }}>
        <label class="flex gap-2"><Choice bind:checked={useProxy} disabled={saving} />使用代理拉取订阅（关闭则直连）</label>
      </div>
      <label class="grid gap-2">
        User-Agent
        <Input bind:value={userAgent} disabled={saving} aria-describedby="source-user-agent-help" />
      </label>
      <p id="source-user-agent-help" class="text-muted-foreground text-xs">填写后完全覆盖默认 User-Agent</p>
      {#if config}
        <p class="text-muted-foreground text-xs">保存后，在配置列表点击更新以获取最新内容。</p>
      {/if}
      {#if error}<p role="alert" class="text-destructive">{error}</p>{/if}
    </Dialog.Body>
    <Dialog.Footer>
      <Button variant="outline" disabled={saving} onclick={onclose}>{savedConfigId ? '关闭' : '取消'}</Button>
      <Button disabled={saving} onclick={save}>
        {saving ? '保存中…' : savedConfigId ? '保存并重试更新' : config ? '保存属性' : '保存并更新'}
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
