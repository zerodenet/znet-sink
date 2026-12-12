<script lang="ts">
  import { Button } from '$lib/components/ui/button';
  import * as Dialog from '$lib/components/ui/dialog';
  import type { AndroidDownloadOffer } from '$lib/features/mobile-v2/android-download-review';
  import { formatMobileBytes } from '$lib/features/mobile-v2/helpers';

  let {
    offer, cancel, confirm, restoreFocus,
  }: {
    offer: AndroidDownloadOffer | null;
    cancel: () => void;
    confirm: () => void;
    restoreFocus: () => void;
  } = $props();

  // Consume Android's back event before the shell's page navigation handler.
  $effect(() => {
    if (!offer) return;
    const onBack = (event: Event) => {
      if (!offer || event.defaultPrevented) return;
      event.preventDefault();
      event.stopPropagation();
      cancel();
    };
    window.addEventListener('mobile:back', onBack, true);
    return () => window.removeEventListener('mobile:back', onBack, true);
  });

  const actionClass = 'h-auto min-h-11 rounded-[var(--m-r-cta)] px-4 py-2 text-sm font-semibold whitespace-normal focus-visible:ring-m-blue';
</script>

<Dialog.Root open={offer !== null} onOpenChange={(open) => { if (!open) cancel(); }}>
  <Dialog.Content
    class="rounded-[var(--m-r-card)] bg-m-card text-m-text ring-m-line"
    showCloseButton={false}
    onCloseAutoFocus={(event) => { event.preventDefault(); restoreFocus(); }}
  >
    <Dialog.Header class="border-m-line pr-6">
      <Dialog.Title class="text-[17px] leading-snug">发现新版本</Dialog.Title>
      <Dialog.Description class="text-m-sub">是否下载更新？下载完成后，仍需确认安装。</Dialog.Description>
    </Dialog.Header>
    <Dialog.Body>
      {#if offer}
        <dl class="grid gap-3 text-sm">
          <div class="flex flex-wrap justify-between gap-x-4 gap-y-1">
            <dt class="text-m-sub">当前版本</dt>
            <dd class="font-num tnum [overflow-wrap:anywhere]">{offer.installed}</dd>
          </div>
          <div class="flex flex-wrap justify-between gap-x-4 gap-y-1">
            <dt class="text-m-sub">目标版本</dt>
            <dd class="font-num tnum font-semibold [overflow-wrap:anywhere]">{offer.version}</dd>
          </div>
          <div class="flex flex-wrap justify-between gap-x-4 gap-y-1">
            <dt class="text-m-sub">下载大小</dt>
            <dd class="font-num tnum">{formatMobileBytes(Number(offer.asset.sizeBytes))}</dd>
          </div>
        </dl>
      {/if}
    </Dialog.Body>
    <Dialog.Footer class="flex-row flex-wrap justify-end border-m-line">
      <Button variant="secondary" class={`${actionClass} bg-m-fill text-m-text hover:bg-m-fill/80`} onclick={cancel}>取消</Button>
      <Button class={`${actionClass} bg-m-blue-text text-m-card hover:bg-m-blue-text/90`} onclick={confirm}>确认更新</Button>
    </Dialog.Footer>
  </Dialog.Content>
</Dialog.Root>
