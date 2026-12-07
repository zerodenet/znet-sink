<script lang="ts">
  import { upsertSubscription, syncSubscription } from '$lib/services/config';
  import { canonicalSubscriptionFormat } from '$lib/features/configuration/catalog';
  import { DEFAULT_SUBSCRIPTION_INTERVAL_SECS, subscriptionIntervalFields, subscriptionIntervalUnits } from '$lib/features/configuration/subscription-interval';
  import { getAppErrorMessage } from '$lib/services/core';
  import type { SubscriptionProfile } from '$lib/types/domain';
  import * as Dialog from '$lib/components/ui/dialog';
  import { Input } from '$lib/components/ui/input';
  import { Button } from '$lib/components/ui/button';
  import { Choice } from '$lib/components/ui/choice';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';
  let { source = null, onsaved, onclose }: {
    source?: SubscriptionProfile | null; onsaved: () => Promise<void>; onclose: () => void;
  } = $props();
  const formats = [{ value: 'auto', label: '自动检测' }, { value: 'zero', label: 'Zero' }, { value: 'clash', label: 'Clash' }];
  let name = $state(''); let url = $state(''); let format = $state('auto');
  let intervalAmount = $state<number | undefined>(undefined);
  let intervalUnit = $state('3600');
  let userAgent = $state(''); let enabled = $state(true);
  const interval = $derived(intervalUnit === '0' ? 0 : (intervalAmount ?? NaN) * Number(intervalUnit));
  let saving = $state(false); let error = $state(''); let savedId = $state<string | null>(null);
  $effect(() => {
    name = source?.name ?? ''; url = source?.url ?? ''; format = canonicalSubscriptionFormat(source?.format ?? 'auto');
    const fields = subscriptionIntervalFields(source ? (source.updateIntervalSecs ?? 0) : DEFAULT_SUBSCRIPTION_INTERVAL_SECS);
    intervalAmount = fields.amount;
    intervalUnit = fields.unit;
    userAgent = source?.userAgent ?? ''; enabled = source?.enabled ?? true;
  });
  async function save() {
    if (saving || source?.managedSource) return;
    saving = true; error = '';
    try {
      if (!name.trim() || !url.trim()) throw new Error('请输入名称和订阅地址');
      if (intervalUnit !== '0' && (!Number.isSafeInteger(interval) || interval < 60)) throw new Error('更新间隔至少为 1 分钟');
      const saved = await upsertSubscription({ id: source?.id ?? savedId ?? undefined, name: name.trim(), url: url.trim(), format,
        enabled, kernel: source?.kernel ?? 'zero', updateIntervalSecs: interval || undefined,
        userAgent: userAgent.trim() || undefined,
        // The source remains part of its original configuration; no relinking UI.
        targetProxyConfigId: source?.targetProxyConfigId });
      savedId = saved.id;
      if (!source) {
        try { await syncSubscription(saved.id); }
        catch (cause) {
          // Creation succeeded; keep inputs editable so the user can fix a typo
          // and retry against the same subscription ID without creating duplicates.
          error = `订阅来源已保存，首次更新失败：${getAppErrorMessage(cause, '更新失败')}。可直接修改地址后重试，或关闭此窗口稍后更新。`;
          await onsaved(); return;
        }
      }
      await onsaved(); onclose();
    } catch (cause) { error = getAppErrorMessage(cause, '保存来源失败'); }
    finally { saving = false; }
  }
</script>
<Dialog.Root open onOpenChange={(value) => { if (!value && !saving) onclose(); }}>
  <Dialog.Content>
    <Dialog.Header><Dialog.Title>{source ? '编辑订阅来源' : '添加订阅配置'}</Dialog.Title><Dialog.Description>更新内容会保留此配置的策略选择和客户端全局设置。</Dialog.Description></Dialog.Header>
    <Dialog.Body class="grid gap-[15px]">
      <label class="grid gap-2">名称<Input bind:value={name} disabled={saving} /></label>
      <label class="grid gap-2">订阅地址<Input bind:value={url} type="url" disabled={saving} /></label>
      <FieldSelect bind:value={format} options={formats} disabled={saving} aria-label="订阅格式" />
      <div class="grid gap-2">
        <span>更新间隔</span>
        <div class="grid grid-cols-[minmax(0,1fr)_7rem] gap-2">
          <Input aria-label="更新间隔" type="number" min={intervalUnit === '1' ? 60 : 1} step={1}
            bind:value={intervalAmount} disabled={saving || intervalUnit === '0'} />
          <FieldSelect aria-label="更新间隔单位" bind:value={intervalUnit} options={subscriptionIntervalUnits} disabled={saving} />
        </div>
      </div>
      <label class="flex gap-2"><Choice bind:checked={enabled} disabled={saving} />参与自动更新（关闭后仍可手动更新）</label>
      <label class="grid gap-2">User-Agent<Input bind:value={userAgent} disabled={saving} aria-describedby="source-user-agent-help" /></label><p id="source-user-agent-help" class="text-muted-foreground text-xs">填写后完全覆盖默认 User-Agent</p>
      {#if source}<p class="text-muted-foreground text-xs">保存后，在配置列表点击更新以获取新内容。</p>{/if}
      {#if error}<p role="alert" class="text-destructive">{error}</p>{/if}
    </Dialog.Body>
    <Dialog.Footer><Button variant="outline" disabled={saving} onclick={onclose}>{savedId ? '关闭' : '取消'}</Button><Button disabled={saving} onclick={save}>{saving ? '保存中…' : savedId ? '保存并重试更新' : source ? '保存来源' : '保存并更新'}</Button></Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
