import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { compileModule, parse } from 'svelte/compiler';
import * as client from 'svelte/internal/client';
import ts from 'typescript';

function read(path) {
  return readFileSync(new URL(`../${path}`, import.meta.url), 'utf8');
}

const overviewData = read('src/lib/services/overview-data.svelte.ts');
const page = read('src/lib/components/DesktopAppShell.svelte');
const overview = read('src/lib/components/tabs/OverviewTab.svelte');
const guiState = read('src/lib/services/gui-state.svelte.ts');
const runtimePerformance = read('src/lib/components/RuntimePerformance.svelte');

assert.ok(
  overviewData.includes('captureSessionActive = $state(false)') &&
    overviewData.includes('captureSessionUpBytes = $state(0)') &&
    overviewData.includes('captureSessionDownBytes = $state(0)') &&
    overviewData.includes('get captureSessionTotalBytes()'),
  'capture-session traffic should be tracked separately from core lifetime totals',
);
assert.ok(
  overviewData.includes('this._sessionLastTotalUp = this.totalUpBytes') &&
    overviewData.includes('this._sessionLastTotalDown = this.totalDownBytes') &&
    overviewData.includes('this._sessionHasBaseline = this.isLive') &&
    overviewData.includes('if (!this._sessionHasBaseline)') &&
    overviewData.includes('this.applyCaptureSessionCounters(totalUp, totalDown)'),
  'a new capture session should baseline against a real core counter and let the first real sample establish it when necessary',
);
assert.ok(
  overviewData.includes('totalUp >= this._sessionLastTotalUp') &&
    overviewData.includes('? totalUp - this._sessionLastTotalUp') &&
    overviewData.includes(': totalUp') &&
    overviewData.includes('totalDown >= this._sessionLastTotalDown') &&
    overviewData.includes(': totalDown'),
  'counter resets during a core restart should start a new counter epoch without resetting the GUI session total',
);
assert.ok(
  page.includes('const captureEnabled = guiState.isCaptureEnabled') &&
    guiState.includes('get isCaptureEnabled(): boolean') &&
    guiState.includes('return this.isTunEnabled || this.isSystemProxyEnabled;') &&
    page.includes('overviewData.beginCaptureSession()') &&
    page.includes('overviewData.endCaptureSession()') &&
    !page.includes('const proxyEnabled = guiState.isSystemProxyEnabled'),
  'one mode-neutral session should span system-proxy and TUN capture until both are disabled',
);
assert.ok(
  overview.includes('class="lite-hero"') &&
    overview.includes('class="lite-traffic-bar"') &&
    overview.includes('style={trafficRingStyle}') &&
    overview.includes('background: linear-gradient(') &&
    overview.includes('--traffic-up-share') &&
    overview.includes('trafficTotalLabel'),
  'Lite Overview should render a compact hero card with a proportional traffic bar and kernel cumulative total',
);
assert.ok(
  overview.includes('total <= 0) return 50') &&
    overview.includes('trafficShare(trafficTotals.up ?? 0, trafficTotals.total ?? 0)') &&
    overview.includes('const trafficDownShare = $derived(100 - trafficUpShare)') &&
    !overview.includes('<svg class="lite-traffic-ring"') &&
    !overview.includes('stroke-dasharray={sessionUpDash}') &&
    !overview.includes('stroke-dasharray={sessionDownDash}') &&
    !overview.includes('stroke-dashoffset={sessionDownOffset}'),
  'empty counters should start 50/50 and the traffic ring must not regress to SVG dash segments that can expose visual gaps',
);
assert.ok(
  overview.includes('class="lite-traffic-totals"') &&
    overview.includes('class="lite-total-up lite-metric-help"') &&
    overview.includes('class="lite-total-down lite-metric-help"') &&
    overview.includes('trafficUpLabel') &&
    overview.includes('trafficDownLabel'),
  'the cumulative upload/download totals should match the proportional traffic composition bar',
);
assert.ok(
  overview.includes('class="lite-live-rates"') &&
    overview.includes('class="lite-live-up lite-metric-help"') &&
    overview.includes('class="lite-live-down lite-metric-help"') &&
    overview.includes('formatSpeed(currentUp)') &&
    overview.includes('formatSpeed(currentDown)'),
  'real-time upload/download speed should remain visible in a fixed row below the ring instead of replacing cumulative totals',
);
assert.ok(
  overview.includes('data-tooltip={trafficUnavailable ?? `内核累计总流量 ${trafficTotalLabel}`') &&
    overview.includes('data-tooltip={trafficUnavailable ?? `内核累计上行 ${trafficUpLabel}`') &&
    overview.includes('data-tooltip={trafficUnavailable ?? `内核累计下行 ${trafficDownLabel}`') &&
    overview.includes('data-tooltip={trafficUnavailable ?? `实时上传速率 ${formatSpeed(currentUp)}`') &&
    overview.includes('data-tooltip={trafficUnavailable ?? `实时下载速率 ${formatSpeed(currentDown)}`') &&
    overview.includes('<span class="sr-only">内核累计总流量：</span>') &&
    overview.includes('<span class="sr-only">内核累计上行：</span>') &&
    overview.includes('<span class="sr-only">内核累计下行：</span>') &&
    overview.includes('<span class="sr-only">实时上传速率：</span>') &&
    overview.includes('<span class="sr-only">实时下载速率：</span>') &&
    !overview.includes('本次代理会话总流量 ${trafficTotalLabel}，上传 ${trafficUpLabel}，下载 ${trafficDownLabel}'),
  'each Lite traffic metric should expose its own hover hint and screen-reader label instead of one aggregated explanation',
);
assert.ok(
  overview.includes('.lite-metric-help {') &&
    overview.includes('pointer-events: auto') &&
    overview.includes('content: attr(data-tooltip)') &&
    overview.includes('.lite-metric-help:hover::after'),
  'metric hover hints should remain individually hit-testable even when their layout container ignores pointer events',
);
assert.ok(
  overview.includes('class:flowing={currentUp > 0.001 || currentDown > 0.001}') &&
    overview.includes('@media (prefers-reduced-motion: reduce)'),
  'kernel real-time rates should drive the display without depending on either capture toggle',
);
assert.ok(
  overview.includes('const systemProxyEnabled = $derived(guiState.isSystemProxyEnabled)') &&
    overview.includes('const captureEnabled = $derived(guiState.isCaptureEnabled)') &&
    overview.includes('const liteConnected = $derived(capture.healthy)') &&
    overview.includes('class:on={liteConnected}') &&
    overview.includes('onclick={() => powerOn ? guiState.disconnect() : guiState.connect()}') &&
    !overview.includes('supportsTrafficStats && proxyEnabled ? formatSpeed'),
  'system-proxy status, any-capture activity, Lite combined power and kernel rates should keep distinct semantics',
);
assert.ok(
  !overview.includes('{#if proxyEnabled && guiState.supportsTrafficStats}') &&
    !overview.includes('class="lite-session-breakdown"') &&
    !overview.includes('<span class="lite-session-label">'),
  'session traffic must not be conditionally inserted as a textual row that shifts the Lite layout',
);
assert.ok(
  !overviewData.includes('captureSessionUpBytes += upRate') &&
    !overviewData.includes('captureSessionDownBytes += downRate'),
  'session totals must come from core byte counters, never by integrating displayed rates',
);
assert.ok(
  runtimePerformance.includes('const coreRuntime = $derived(snapshot?.core ?? null)') &&
    runtimePerformance.includes('formatCpu(coreRuntime?.cpuPercent)') &&
    runtimePerformance.includes('formatMemory(coreRuntime?.memoryBytes)') &&
    !runtimePerformance.includes('formatCpu(snapshot?.totalCpuPercent)') &&
    !runtimePerformance.includes('formatMemory(snapshot?.totalMemoryBytes)'),
  'Lite and Pro CPU/memory displays should both report the managed Zero process instead of mixing process boundaries',
);

// Run the shell's effects with real Svelte tracking, but no DOM, host imports or onMount.
function sessionHarness(shell) {
  const gui = ts.createSourceFile('gui.ts', guiState, ts.ScriptTarget.Latest);
  const store = gui.statements.find(node => ts.isClassDeclaration(node) && node.name?.text === 'GuiStateStore');
  const getters = store.members
    .filter(member => ts.isGetAccessorDeclaration(member) &&
      ['isCaptureEnabled', 'isSystemProxyEnabled', 'isTunEnabled'].includes(member.name.getText(gui)))
    .map(member => member.getText(gui)).join('\n');
  const script = parse(shell, { modern: true }).instance.content;
  const body = script.body.filter(node => node.type !== 'ImportDeclaration')
    .map(node => shell.slice(node.start, node.end)).join('\n');
  const source = `
    ${overviewData}
    export const guiState = $state({ connection: null, tunStatus: null, ${getters} });
    export const dispose = $effect.root(() => {
      const store = { isInitialized: false }, coreEvents = { statusTick: 0 };
      const onMount = () => {};
      ${body}
    });
  `;
  const transpile = (code, module) => ts.transpileModule(code, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module },
  }).outputText;
  const compiled = compileModule(transpile(source, ts.ModuleKind.ESNext), { generate: 'client' });
  const exports = {};
  const adapter = name => {
    if (name === '$lib/services/core') return {};
    assert.equal(name, 'svelte/internal/client');
    return client;
  };
  let now = 1000;
  new Function('exports', 'require', 'untrack', 'Date', transpile(compiled.js.code, ts.ModuleKind.CommonJS))(
    exports, adapter, client.untrack, { now: () => now },
  );
  return { ...exports, advance: () => (now += 1000) };
}

function checkContinuity(shell) {
  const { guiState: gui, overviewData: data, dispose, advance } = sessionHarness(shell);
  function capture(actual, enabled, owned = false) {
    advance();
    gui.connection = { systemProxyActualEnabled: actual, systemProxyEnabled: owned };
    gui.tunStatus = { enabled, desiredEnabled: true };
    client.flush();
  }
  function sample(totalUploadBytes, totalDownloadBytes, up, down) {
    assert.equal(data.applyTrafficRateSample({
      sampledAtUnixMs: advance(), stable: true, totalUploadBytes, totalDownloadBytes,
      uploadBytesPerSec: 900, downloadBytesPerSec: 800, connectionCount: 1,
    }), true);
    client.flush();
    assert.deepEqual([data.captureSessionUpBytes, data.captureSessionDownBytes], [up, down],
      'session deltas must survive capture mode changes');
    assert.equal(data.captureSessionTotalBytes, up + down);
  }
  try {
    capture(false, false, true);
    assert.equal(data.captureSessionActive, false);
    capture(true, false);
    assert.equal(data.captureSessionActive, true);
    const start = data.captureSessionStartedAtUnixMs;
    assert.ok(start > 0);
    sample(100, 200, 0, 0);
    sample(110, 230, 10, 30);
    capture(true, true);
    sample(130, 260, 30, 60);
    assert.equal(data.captureSessionStartedAtUnixMs, start);
    capture(false, true);
    sample(140, 270, 40, 70);
    sample(3, 5, 43, 75); // Kernel counters restarted, not the GUI session.
    assert.equal(data.captureSessionStartedAtUnixMs, start);
    capture(false, false);
    assert.equal(data.captureSessionActive, false);
    assert.equal(data.captureSessionStartedAtUnixMs, null);
    sample(50, 60, 43, 75);

    capture(false, true);
    const restart = data.captureSessionStartedAtUnixMs;
    assert.ok(restart > start);
    assert.equal(data.captureSessionTotalBytes, 0);
    sample(52, 63, 2, 3);
    capture(true, true);
    sample(54, 68, 4, 8);
    capture(undefined, false, true);
    sample(56, 70, 6, 10);
    assert.equal(data.captureSessionStartedAtUnixMs, restart);
  } finally {
    dispose();
  }
}

checkContinuity(page);
// Negative control: the original static checks still match this broken shell.
const resetOnOverlap = page.replace('overviewData.beginCaptureSession()', `
  if (guiState.isTunEnabled && guiState.isSystemProxyEnabled) overviewData.endCaptureSession();
  overviewData.beginCaptureSession()`);
assert.throws(() => checkContinuity(resetOnOverlap), {
  code: 'ERR_ASSERTION', message: /session deltas/, actual: [20, 30], expected: [30, 60],
});

console.log('lite-session-traffic: ok');
