<script lang="ts">
  import { ChevronDown, Play } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Input } from '$lib/components/ui/input';
  import FieldSelect from '$lib/components/ui/select/field-select.svelte';
  import type { TraceRouteContext } from '$lib/types/diagnostics';
  import { diagnosticTools } from 'virtual:znet-product';

  type DiagnosticToolHandle = {
    runLookupFor?: (host: string) => void;
    inspectCacheFor?: (domain: string) => void;
    runTraceFor?: (
      target: string,
      port: number,
      protocol: 'tcp' | 'udp',
      inboundTag: string,
      context?: TraceRouteContext,
    ) => void;
    isReady?: () => boolean;
    isBusy?: () => boolean;
  };

  let {
    desktop = false,
    mode = 'all',
    initialHost = '',
    pendingDomain = '',
    pendingNonce = 0,
    onInspectCache,
    onTraceTarget,
  }: {
    desktop?: boolean;
    mode?: 'all' | 'trace' | 'cache';
    initialHost?: string;
    pendingDomain?: string;
    pendingNonce?: number;
    onInspectCache?: (host: string) => void;
    onTraceTarget?: (host: string) => void;
  } = $props();

  const PROTOCOL_OPTIONS = [
    { value: 'tcp', label: 'TCP' },
    { value: 'udp', label: 'UDP' },
  ];

  let targetHost = $state('');
  let targetPort = $state(443);
  let targetProtocol = $state<'tcp' | 'udp'>('tcp');
  let targetInboundTag = $state('');
  let advancedContextOpen = $state(false);
  let ctxSni = $state('');
  let ctxAppProtocol = $state('');
  let ctxSourceIp = $state('');
  let ctxSourcePort = $state('');
  let ctxSourceMac = $state('');
  let ctxProcessName = $state('');
  let ctxProcessPath = $state('');
  let ctxProcessUid = $state('');
  let ctxUser = $state('');
  let ctxPrincipal = $state('');
  let ctxResolvedIps = $state('');
  let toolRefs = $state<Record<string, unknown>>({});
  let lastAppliedNonce = -1;

  function toolHandle(id: string): DiagnosticToolHandle | undefined {
    return toolRefs[id] as DiagnosticToolHandle | undefined;
  }

  const hasDns = $derived(diagnosticTools.some((tool) => tool.id === 'dns'));
  const hasRoute = $derived(diagnosticTools.some((tool) => tool.id === 'route-trace'));
  const cacheTools = $derived(diagnosticTools.filter((tool) => tool.id === 'dns'));
  const singleTraceColumn = $derived(diagnosticTools.length <= 1);
  const canSubmit = $derived(targetHost.trim().length > 0);

  $effect(() => {
    const nonce = pendingNonce;
    const host = initialHost.trim();
    const domain = pendingDomain.trim();
    if (nonce === lastAppliedNonce) return;

    if (desktop && mode === 'trace' && host) {
      targetHost = host;
      lastAppliedNonce = nonce;
    } else if (desktop && mode === 'cache' && domain && toolHandle('dns')?.inspectCacheFor) {
      toolHandle('dns')?.inspectCacheFor?.(domain);
      lastAppliedNonce = nonce;
    }
  });

  function normalizedPort(): number {
    const parsed = Number(targetPort);
    if (!Number.isFinite(parsed) || parsed < 1 || parsed > 65535) return 443;
    return Math.trunc(parsed);
  }

  function runDnsOnly() {
    const host = targetHost.trim();
    if (!host) return;
    toolHandle('dns')?.runLookupFor?.(host);
  }

  function buildRouteContext(): TraceRouteContext {
    const parsedSourcePort = ctxSourcePort.trim() ? Number(ctxSourcePort.trim()) : undefined;
    const parsedProcessUid = ctxProcessUid.trim() ? Number(ctxProcessUid.trim()) : undefined;
    const resolvedIps = ctxResolvedIps
      .split(/[,\n]/)
      .map((ip) => ip.trim())
      .filter((ip) => ip.length > 0);
    return {
      ...(ctxSni.trim() ? { sni: ctxSni.trim() } : {}),
      ...(ctxAppProtocol.trim() ? { appProtocol: ctxAppProtocol.trim() } : {}),
      ...(ctxSourceIp.trim() ? { sourceIp: ctxSourceIp.trim() } : {}),
      ...(parsedSourcePort !== undefined && Number.isInteger(parsedSourcePort) ? { sourcePort: parsedSourcePort } : {}),
      ...(ctxSourceMac.trim() ? { sourceMac: ctxSourceMac.trim() } : {}),
      ...(ctxProcessName.trim() ? { processName: ctxProcessName.trim() } : {}),
      ...(ctxProcessPath.trim() ? { processPath: ctxProcessPath.trim() } : {}),
      ...(parsedProcessUid !== undefined && Number.isInteger(parsedProcessUid) ? { processUid: parsedProcessUid } : {}),
      ...(ctxUser.trim() ? { user: ctxUser.trim() } : {}),
      ...(ctxPrincipal.trim() ? { principal: ctxPrincipal.trim() } : {}),
      ...(resolvedIps.length > 0 ? { resolvedIps } : {}),
    };
  }

  function runRouteOnly() {
    const host = targetHost.trim();
    if (!host) return;
    toolHandle('route-trace')?.runTraceFor?.(
      host,
      normalizedPort(),
      targetProtocol,
      targetInboundTag.trim(),
      buildRouteContext(),
    );
  }

  function runCombined() {
    if (!canSubmit) return;
    if (hasDns) runDnsOnly();
    if (hasRoute) runRouteOnly();
  }

  function handleProbeKeydown(event: KeyboardEvent) {
    if (event.key !== 'Enter') return;
    event.preventDefault();
    if (hasDns && hasRoute) runCombined();
    else if (hasDns) runDnsOnly();
    else if (hasRoute) runRouteOnly();
  }
</script>

{#if desktop && mode === 'trace'}
  <div class="diag-panel desktop trace-console" role="region" aria-label="链路诊断">
    <header class="console-pane-head">
      <div class="console-pane-title">
        <h2>链路诊断</h2>
        <span class="console-pane-sub">统一目标参数，同步执行 DNS 解析与路由匹配评估</span>
      </div>
    </header>

    <div class="probe-bar diag-form" role="search" aria-label="链路诊断参数">
      <label class="probe-field probe-host">
        <span class="sr-only">目标域名或 IP</span>
        <Input
          bind:value={targetHost}
          placeholder="目标域名或 IP，例如 api.github.com"
          aria-label="诊断目标"
          class="probe-input mono"
          onkeydown={handleProbeKeydown}
        />
      </label>
      {#if hasRoute}
        <label class="probe-field probe-port">
          <span class="sr-only">端口</span>
          <Input
            type="number"
            min="1"
            max="65535"
            bind:value={targetPort}
            aria-label="诊断端口"
            class="probe-input mono"
            onkeydown={handleProbeKeydown}
          />
        </label>
        <div class="probe-field probe-proto">
          <FieldSelect
            bind:value={targetProtocol}
            options={PROTOCOL_OPTIONS}
            size="sm"
            aria-label="诊断协议"
            class="probe-select"
          />
        </div>
        <label class="probe-field probe-inbound">
          <span class="sr-only">入站标签</span>
          <Input
            bind:value={targetInboundTag}
            placeholder="入站(可选)"
            aria-label="诊断入站标签"
            class="probe-input mono"
            onkeydown={handleProbeKeydown}
          />
        </label>
      {/if}
      <div class="probe-actions">
        {#if hasDns && hasRoute}
          <Button size="sm" class="probe-btn" onclick={runCombined} disabled={!canSubmit}>
            <Play />联合诊断
          </Button>
          <Button variant="outline" size="sm" class="probe-btn" onclick={runDnsOnly} disabled={!canSubmit}>
            仅查 DNS
          </Button>
          <Button variant="outline" size="sm" class="probe-btn" onclick={runRouteOnly} disabled={!canSubmit}>
            仅评路由
          </Button>
          <Button
            variant="ghost"
            size="sm"
            class="probe-btn"
            aria-expanded={advancedContextOpen}
            onclick={() => (advancedContextOpen = !advancedContextOpen)}
          >
            高级
            <ChevronDown class={advancedContextOpen ? 'size-3.5 rotate-180 transition-transform' : 'size-3.5 transition-transform'} />
          </Button>
        {:else if hasDns}
          <Button size="sm" class="probe-btn" onclick={runDnsOnly} disabled={!canSubmit}>
            <Play />查询 DNS
          </Button>
        {:else if hasRoute}
          <Button size="sm" class="probe-btn" onclick={runRouteOnly} disabled={!canSubmit}>
            <Play />评估路由
          </Button>
          <Button
            variant="ghost"
            size="sm"
            class="probe-btn"
            aria-expanded={advancedContextOpen}
            onclick={() => (advancedContextOpen = !advancedContextOpen)}
          >
            高级
            <ChevronDown class={advancedContextOpen ? 'size-3.5 rotate-180 transition-transform' : 'size-3.5 transition-transform'} />
          </Button>
        {/if}
      </div>
    </div>

    {#if hasRoute && advancedContextOpen}
      <div class="probe-advanced-grid" role="region" aria-label="路由评估高级上下文">
        <Input bind:value={ctxSni} placeholder="SNI" aria-label="诊断 SNI" class="probe-input mono" onkeydown={handleProbeKeydown} />
        <Input bind:value={ctxAppProtocol} placeholder="应用协议 (tls/http/quic)" aria-label="诊断应用协议" class="probe-input mono" onkeydown={handleProbeKeydown} />
        <Input bind:value={ctxSourceIp} placeholder="源 IP" aria-label="诊断源 IP" class="probe-input mono" onkeydown={handleProbeKeydown} />
        <Input type="number" min="1" max="65535" bind:value={ctxSourcePort} placeholder="源端口" aria-label="诊断源端口" class="probe-input mono" onkeydown={handleProbeKeydown} />
        <Input bind:value={ctxSourceMac} placeholder="源 MAC (aa:bb:cc:dd:ee:01)" aria-label="诊断源 MAC" class="probe-input mono" onkeydown={handleProbeKeydown} />
        <Input bind:value={ctxProcessName} placeholder="进程名" aria-label="诊断进程名" class="probe-input mono" onkeydown={handleProbeKeydown} />
        <Input bind:value={ctxProcessPath} placeholder="进程路径" aria-label="诊断进程路径" class="probe-input mono" onkeydown={handleProbeKeydown} />
        <Input type="number" min="0" bind:value={ctxProcessUid} placeholder="进程 UID" aria-label="诊断进程 UID" class="probe-input mono" onkeydown={handleProbeKeydown} />
        <Input bind:value={ctxUser} placeholder="用户" aria-label="诊断用户" class="probe-input mono" onkeydown={handleProbeKeydown} />
        <Input bind:value={ctxPrincipal} placeholder="Principal (spiffe://...)" aria-label="诊断 Principal" class="probe-input mono" onkeydown={handleProbeKeydown} />
        <Input bind:value={ctxResolvedIps} placeholder="模拟解析 IP（逗号分隔，离线干跑）" aria-label="诊断模拟解析 IP" class="probe-input mono col-span-full" onkeydown={handleProbeKeydown} />
      </div>
    {/if}

    <div class="trace-grid" class:single={singleTraceColumn}>
      {#each diagnosticTools as tool (tool.id)}
        <div class="trace-column" data-tool-id={tool.id}>
          <tool.panel
            bind:this={toolRefs[tool.id]}
            desktop
            section="trace"
            hideInlineForm
            {onInspectCache}
          />
        </div>
      {/each}
    </div>
  </div>
{:else if desktop && mode === 'cache'}
  <div class="diag-panel desktop cache-console" role="region" aria-label="缓存检查">
    {#each cacheTools as tool (tool.id)}
      <div class="cache-slot" data-tool-id={tool.id}>
        <tool.panel
          bind:this={toolRefs[tool.id]}
          desktop
          section="cache"
          {onTraceTarget}
        />
      </div>
    {/each}
  </div>
{:else}
  <div class="diag-panel" class:desktop>
    {#each diagnosticTools as tool (tool.id)}
      <div class="tool-slot"><tool.panel /></div>
    {/each}
  </div>
{/if}

<style>
  .diag-panel {
    display: flex;
    flex-direction: column;
    flex: 1;
    overflow-y: auto;
    min-height: 0;
  }

  .desktop {
    padding: 0 14px 12px;
    overscroll-behavior: contain;
    --diagnostic-field-height: var(--control-height);
    --diagnostic-section-gap: 10px;
    --diagnostic-block-gap: 8px;
    --diagnostic-label-gap: 4px;
    --diagnostic-form-gap: 6px;
    --diagnostic-align: end;
    --diagnostic-route-columns: minmax(160px, 2fr) minmax(70px, 0.7fr) minmax(90px, 1fr)
      minmax(120px, 1.4fr) auto;
    --diagnostic-route-span: auto;
  }

  .trace-console,
  .cache-console {
    padding: 0;
    overflow: hidden;
  }

  .console-pane-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 12px;
    min-height: 44px;
    padding: 0 16px;
    border-bottom: 1px solid var(--border);
    flex-shrink: 0;
  }

  .console-pane-title {
    display: flex;
    align-items: baseline;
    gap: 10px;
    min-width: 0;
  }

  .console-pane-title h2 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    color: var(--foreground);
    white-space: nowrap;
  }

  .console-pane-sub {
    font-size: 11px;
    color: var(--muted-foreground);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .probe-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 10px 16px;
    border-bottom: 1px solid var(--border);
    background: color-mix(in srgb, var(--muted) 35%, transparent);
    flex-shrink: 0;
  }

  .probe-advanced-grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(160px, 1fr));
    gap: 6px 8px;
    padding: 8px 16px 10px;
    border-bottom: 1px solid var(--border);
    background: color-mix(in srgb, var(--muted) 22%, transparent);
    flex-shrink: 0;
  }

  .probe-field {
    display: flex;
    align-items: center;
    min-width: 0;
  }

  .probe-host {
    flex: 1 1 150px;
  }

  .probe-port {
    flex: 0 0 64px;
  }

  .probe-proto {
    flex: 0 0 70px;
  }

  .probe-inbound {
    flex: 0 1 94px;
    min-width: 72px;
  }

  .probe-actions {
    display: flex;
    align-items: center;
    gap: 6px;
    flex-shrink: 0;
  }

  .probe-bar :global(.probe-input) {
    height: var(--control-height);
    font-size: 11.5px;
  }

  .probe-bar :global(.probe-input.mono) {
    font-family: var(--font-mono);
  }

  .probe-bar :global(.probe-select) {
    width: 100%;
    height: var(--control-height);
    font-family: var(--font-mono);
    font-size: 11px;
  }

  .probe-bar :global(.probe-btn) {
    height: var(--control-height);
    padding-inline: 9px;
    font-size: 11px;
    white-space: nowrap;
  }

  .trace-grid {
    display: grid;
    grid-template-columns: repeat(2, minmax(0, 1fr));
    flex: 1;
    min-height: 0;
    overflow: hidden;
  }

  .trace-grid.single {
    grid-template-columns: minmax(0, 1fr);
  }

  .trace-column {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    padding: 12px 16px 14px;
    overflow-y: auto;
    overscroll-behavior: contain;
  }

  .trace-column + .trace-column {
    border-left: 1px solid var(--border);
  }

  .cache-slot {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
    overflow: hidden;
  }

  .tool-slot + .tool-slot {
    border-top: 1px solid var(--border);
    padding-top: var(--diagnostic-section-gap, 16px);
  }

  @media (max-width: 740px) {
    .desktop {
      --diagnostic-route-columns: repeat(2, minmax(0, 1fr));
    }

    .probe-bar {
      flex-wrap: wrap;
    }

    .trace-grid {
      grid-template-columns: minmax(0, 1fr);
      overflow-y: auto;
    }

    .trace-column + .trace-column {
      border-left: none;
      border-top: 1px solid var(--border);
    }
  }
</style>
