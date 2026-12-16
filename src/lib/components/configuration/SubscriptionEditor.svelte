<script lang="ts">
  import { onDestroy } from 'svelte';
  import { addSubscriptionConfig, listProxyConfigs, syncSubscriptionConfig, updateProxyConfig } from '$lib/services/config';
  import { recordSubscriptionError, subscriptionHistory, subscriptionUnconfirmed } from '$lib/services/subscription-outcome.svelte';
  import { canonicalSubscriptionFormat } from '$lib/features/configuration/catalog';
  import {
    DEFAULT_SUBSCRIPTION_INTERVAL_SECS,
    subscriptionIntervalFields,
    subscriptionIntervalUnits,
  } from '$lib/features/configuration/subscription-interval';
  import { getAppConfig } from '$lib/services/core';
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
  let retry = $state<{ id: string; revision: number; url: string; active: string | null; generation: number; reason: string } | null>(null);
  let blocked = $state(false);
  let disposed = false;
  onDestroy(() => { disposed = true; });

  function matches(row: ProxyConfig | undefined, source: string): row is ProxyConfig {
    return !!row?.id && Number.isSafeInteger(row.revision) && row.revision > 0 &&
      !row.managedSource && row.subscription?.url === source && !row.subscription.pendingApply &&
      !subscriptionUnconfirmed(row.id) && !subscriptionHistory(row.subscription)?.unknown;
  }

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

  function downloadFailure(reason: string) {
    return ['subscription_download', 'subscription_http', 'provider_download', 'provider_http'].includes(reason);
  }

  async function save() {
    if (saving || blocked || config?.managedSource) return;
    if (!name.trim() || !url.trim()) { error = '请输入名称和订阅地址'; return; }
    if (intervalUnit !== '0' && (!Number.isSafeInteger(interval) || interval < 60)) {
      error = '更新间隔至少为 1 分钟';
      return;
    }
    saving = true;
    error = '';
    const ticket = retry;
    const source = url.trim();
    const existingId = config?.id ?? ticket?.id;
    try {
      const updateIntervalSecs = intervalUnit === '0' ? 0 : interval;
      const useProxyPatch = !config || config.subscription?.useProxy != null || useProxyTouched ? useProxy : undefined;

      if (!existingId) {
        const app = await getAppConfig();
        const generation = app.selectionGeneration;
        if (disposed || app.pendingProxyConfigActivation || app.activeProxyConfigId === undefined ||
            generation == null || !Number.isSafeInteger(generation) || generation < 0) throw { code: 'conflict' };
        const outcome = await addSubscriptionConfig({
          name: name.trim(),
          url: url.trim(),
          format,
          enabled,
          updateIntervalSecs,
          userAgent: userAgent.trim() || null,
          useProxy: useProxyPatch,
        });
        const row = outcome.config;
        if (!matches(row, source) || outcome.applyOutcome !== null) throw { code: 'config_apply_uncertain' };
        if (row.content == null && row.subscription?.lastError?.trim() && outcome.contentUpdated === false) {
          const reason = row.subscription.lastErrorReason;
          if (!reason || reason === 'unknown' || reason === 'refresh_rollback') throw { code: 'config_apply_uncertain' };
          retry = { id: row.id, revision: row.revision, url: source, active: app.activeProxyConfigId,
            generation, reason };
          error = downloadFailure(reason) ? '订阅配置已创建，首次下载失败。可修改地址后重试，或关闭此窗口稍后更新。'
            : '订阅配置已创建，但内容校验未通过。请修正地址后再提交。';
          await onsaved();
          return;
        }
        if (row.content == null || row.subscription?.lastError || outcome.contentUpdated !== true) {
          throw { code: 'config_apply_uncertain' };
        }
      } else {
        if (ticket) {
          if (source === ticket.url && !downloadFailure(ticket.reason)) {
            error = '订阅内容未通过校验，请先修正地址。';
            return;
          }
          const [rows, app] = await Promise.all([listProxyConfigs(), getAppConfig()]);
          const row = rows.find(item => item.id === ticket.id);
          if (disposed || !matches(row, ticket.url) || row.revision !== ticket.revision ||
              row.content != null || !row.subscription?.lastError?.trim() || row.subscription.lastErrorReason !== ticket.reason ||
              app.pendingProxyConfigActivation ||
              app.activeProxyConfigId !== ticket.active || ticket.active === existingId ||
              app.selectionGeneration !== ticket.generation) throw { code: 'conflict' };
          if (rows.some(item => item.id !== existingId && item.subscription?.url?.trim() === source)) {
            error = '订阅地址已存在，请核对配置列表。';
            return;
          }
        }
        const expectedRevision = config?.revision ?? ticket?.revision;
        if (!Number.isSafeInteger(expectedRevision) || subscriptionUnconfirmed(existingId)) throw { code: 'conflict' };
        const [updated, apply] = await updateProxyConfig({
          id: existingId,
          expectedRevision,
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
        if (ticket) {
          if (disposed || !matches(updated, source) || updated.id !== existingId || updated.content != null ||
              updated.revision !== ticket.revision + 1 || apply !== null) throw { code: 'config_apply_uncertain' };
          const result = await syncSubscriptionConfig(existingId, undefined, {
            expectedRevision: updated.revision, expectedActiveId: ticket.active, expectedUrl: source,
            expectedSelectionGeneration: ticket.generation,
          });
          if (!matches(result.config, source) || result.config.id !== existingId || result.config.content == null ||
              result.config.revision <= updated.revision || !result.contentUpdated || result.applyOutcome !== null ||
              result.config.subscription?.lastError) throw { code: 'config_apply_uncertain' };
        }
      }

      await onsaved();
      onclose();
    } catch (cause) {
      const failure = cause as { code?: string; details?: { savedConfigId?: string } } | null;
      const warning = existingId && recordSubscriptionError(existingId, cause);
      if (failure?.code === 'invalid_argument' && !failure.details?.savedConfigId && !ticket) {
        error = '请核对配置或订阅设置。';
      } else {
        blocked = true;
        error = warning || (failure?.code === 'conflict'
          ? '配置版本冲突或状态已变化，请关闭并刷新列表核对。'
          : '配置版本冲突或订阅结果未确认，请关闭并刷新列表核对，不要重复提交。');
      }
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
      <Button variant="outline" disabled={saving} onclick={onclose}>{retry ? '关闭' : '取消'}</Button>
      <Button disabled={saving || blocked} onclick={save}>
        {saving ? '保存中…' : retry ? '保存并重试更新' : config ? '保存属性' : '保存并更新'}
      </Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
