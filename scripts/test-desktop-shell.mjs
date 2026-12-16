import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { checkActivation, readActivation, rustFn, steps } from './profile-activation-checks.mjs';
import { isBrowserShortcut, isRefreshShortcut } from '../src/lib/services/desktop-webview.ts';
import { getTabTransitionDirection } from '../src/lib/utils/tab-transition.ts';

function read(path) {
  return readFileSync(new URL(`../${path}`, import.meta.url), 'utf8');
}

assert.equal(isRefreshShortcut({ key: 'F5', ctrlKey: false, metaKey: false }), true);
assert.equal(isRefreshShortcut({ key: 'r', ctrlKey: true, metaKey: false }), true);
assert.equal(isRefreshShortcut({ key: 'R', ctrlKey: false, metaKey: true }), true);
assert.equal(isRefreshShortcut({ key: 'r', ctrlKey: false, metaKey: false }), false);
assert.equal(isRefreshShortcut({ key: 'f', ctrlKey: true, metaKey: false }), false);
assert.equal(isBrowserShortcut({ key: 'f', ctrlKey: true, metaKey: false, shiftKey: false }), true);
assert.equal(isBrowserShortcut({ key: 'f', ctrlKey: false, metaKey: true, shiftKey: false }), true);
assert.equal(isBrowserShortcut({ key: 's', ctrlKey: true, metaKey: false, shiftKey: false }), true);
assert.equal(isBrowserShortcut({ key: '=', ctrlKey: true, metaKey: false, shiftKey: false }), true);
assert.equal(isBrowserShortcut({ key: 'i', ctrlKey: true, metaKey: false, shiftKey: true }), true);
assert.equal(isBrowserShortcut({ key: 'c', ctrlKey: true, metaKey: false, shiftKey: false }), false);
assert.equal(isBrowserShortcut({ key: 'a', ctrlKey: true, metaKey: false, shiftKey: false }), false);

const originalDocument = globalThis.document;
const originalWindow = globalThis.window;
const fakeDocument = new EventTarget();
const fakeWindow = new EventTarget();
globalThis.document = fakeDocument;
globalThis.window = fakeWindow;

const { installDesktopWebviewGuards } = await import('../src/lib/services/desktop-webview.ts');
const uninstallGuards = installDesktopWebviewGuards(false);

const contextMenuEvent = new Event('contextmenu', { cancelable: true });
assert.equal(fakeDocument.dispatchEvent(contextMenuEvent), false);
assert.equal(contextMenuEvent.defaultPrevented, true);

const refreshEvent = new Event('keydown', { cancelable: true });
Object.defineProperties(refreshEvent, {
  key: { value: 'r' },
  ctrlKey: { value: true },
  metaKey: { value: false },
});
assert.equal(fakeWindow.dispatchEvent(refreshEvent), false);
assert.equal(refreshEvent.defaultPrevented, true);

const findEvent = new Event('keydown', { cancelable: true });
Object.defineProperties(findEvent, {
  key: { value: 'f' },
  ctrlKey: { value: true },
  metaKey: { value: false },
  shiftKey: { value: false },
});
assert.equal(fakeWindow.dispatchEvent(findEvent), false);
assert.equal(findEvent.defaultPrevented, true);

uninstallGuards();
globalThis.document = originalDocument;
globalThis.window = originalWindow;

const tabOrder = ['overview', 'nodes', 'profiles', 'settings', 'debug'];
assert.equal(getTabTransitionDirection(tabOrder, 'overview', 'profiles'), 1);
assert.equal(getTabTransitionDirection(tabOrder, 'settings', 'nodes'), -1);
assert.equal(getTabTransitionDirection(tabOrder, 'unknown', 'nodes'), 1);

const root = read('src/routes/+page.svelte');
assert.ok(root.includes("const loadDesktopAppShell = () => import('$lib/components/DesktopAppShell.svelte')")
  && root.includes('<LazyMobileView loader={loadDesktopAppShell} />'),
  'the root page should mount the desktop shell');
const page = read('src/lib/components/DesktopAppShell.svelte');
assert.ok(
  page.includes('? installDesktopWebviewGuards()') && page.includes('uninstallDesktopWebviewGuards();'),
  'the desktop shell should install and dispose production WebView guards',
);
assert.ok(
  page.includes('{#key renderedTab}')
    && page.includes('<div class="tab-transition-page">')
    && !page.includes('in:fly=')
    && !page.includes('out:fly='),
  'top-level navigation must replace the old page immediately so WKWebView cannot retain an invisible hit-test layer',
);
assert.ok(
  page.includes(':global(.animate-fade-in)'),
  'the transition viewport should suppress page-level vertical entrance animations',
);

const baseTabsList = read('src/lib/components/ui/tabs/tabs-list.svelte');
const baseTabsTrigger = read('src/lib/components/ui/tabs/tabs-trigger.svelte');
const appTabsList = read('src/lib/components/AppTabs/List.svelte');
const appTabsTrigger = read('src/lib/components/AppTabs/Trigger.svelte');
const segmentedRoot = read('src/lib/components/AppSegmentedControl/Root.svelte');
const segmentedItem = read('src/lib/components/AppSegmentedControl/Item.svelte');
const appHeader = read('src/lib/components/AppHeader.svelte');
const debugTab = read('src/lib/components/tabs/DebugTab.svelte');
const coreConfigPanel = read('src/lib/components/settings/CoreConfigPanel.svelte');
const settingsPanel = read('src/lib/components/SettingsPanel.svelte');
const nodesGridCard = read('src/lib/components/tabs/NodesGridCard.svelte');
const nodesGroupSidebar = read('src/lib/components/tabs/NodesGroupSidebar.svelte');
const appStore = read('src/lib/services/store.svelte.ts');
const overviewTab = read('src/lib/components/tabs/OverviewTab.svelte');
const nodesTab = read('src/lib/components/tabs/NodesTab.svelte');
const nodesToolbar = read('src/lib/components/tabs/NodesToolbar.svelte');
const configEditor = read('src/lib/components/settings/ConfigEditorPanel.svelte');
const segmentedConsumers = [
  'src/lib/components/TitleBar.svelte',
  'src/lib/components/settings/AppConfigPanel.svelte',
  'src/lib/components/tabs/OverviewTab.svelte',
  'src/lib/components/tabs/NodesToolbar.svelte',
  'src/lib/components/core/LogPanel.svelte',
].map(read);
assert.ok(
  settingsPanel.includes("{ id: 'core',    label: '版本管理' }")
    && settingsPanel.includes("{ id: 'dns',     label: '域名解析' }")
    && settingsPanel.includes("{ id: 'tun',     label: '流量接管' }")
    && settingsPanel.includes("core: '内核'")
    && !settingsPanel.includes("'Zero 内核'"),
  'settings navigation should use concise kernel-neutral names',
);
assert.ok(
  !baseTabsList.includes('var(--segment-') && !baseTabsTrigger.includes('var(--segment-'),
  'upstream shadcn Tabs resources should remain unmodified by project styling',
);
assert.ok(
  appTabsList.includes('var(--segment-active-bg)') &&
    appTabsList.includes('var(--segment-active-shadow)') &&
    appTabsList.includes("[data-state='active']") &&
    appTabsTrigger.includes('BaseTrigger'),
  'AppTabs should compose the upstream primitives and match the bits-ui selected state',
);
assert.ok(
  appHeader.includes("from '$lib/components/AppTabs'") &&
    debugTab.includes("from '$lib/components/AppTabs'") &&
    !debugTab.includes(".debug-subtab[aria-pressed='true']"),
  'top navigation and debug subtabs should consume AppTabs without local selected-state overrides',
);
assert.ok(
  coreConfigPanel.includes("from '$lib/components/AppTabs'") &&
    coreConfigPanel.includes('<Tabs.Trigger') &&
    !coreConfigPanel.includes('class:active={activeChannel === ch}'),
  'kernel release channels should consume AppTabs without a local selected-state override',
);
assert.ok(
  segmentedRoot.includes('<ToggleGroup.Root') &&
    segmentedRoot.includes('onValueChange={handleValueChange}') &&
    segmentedItem.includes('<ToggleGroup.Item') &&
    segmentedItem.includes("[data-state='on']") &&
    segmentedItem.includes('var(--segment-active-bg)') &&
    segmentedItem.includes('var(--segment-active-shadow)'),
  'AppSegmentedControl should compose bits-ui and own the required single-selection surface',
);
assert.ok(
  segmentedConsumers.every((source) =>
    source.includes("from '$lib/components/AppSegmentedControl'"),
  ),
  'all compact exclusive selectors should consume AppSegmentedControl',
);
assert.ok(
  segmentedConsumers.every(
    (source) =>
      !source.includes('segment-item') &&
      !source.includes('view-switch-button') &&
      !source.includes('proxy-seg-btn') &&
      !source.includes('source-button') &&
      !source.includes('source-btn') &&
      !source.includes('filter-button'),
  ),
  'segmented control consumers should not retain page-level selected-state implementations',
);
assert.ok(
  appStore.includes("'overview', 'nodes', 'profiles', 'logs', 'plugins', 'settings'"),
  'Lite fallback navigation should expose the existing nodes page',
);
assert.ok(
  settingsPanel.includes("section.id === activeSection") &&
    settingsPanel.includes("section.id !== 'config' && section.id !== 'tun'") &&
    !appStore.includes('PRO_ONLY_SETTINGS') &&
    appStore.includes('this.settingsSection = section;'),
  'Lite Settings hide detailed entries but must mount explicitly requested TUN/config settings',
);
assert.ok(
  configEditor.includes('getProxyConfig(') &&
    configEditor.includes('updateProxyConfig(') &&
    !configEditor.includes('getCoreConfig'),
  'the Pro config editor must read and update the active ProxyConfig directly',
);
assert.ok(
  (overviewTab.includes("store.openTab('nodes')") || overviewTab.includes("store.activeTab = 'nodes'")) &&
    overviewTab.includes('当前节点') &&
    overviewTab.includes('routeFinalOutbound(activeProxyConfig?.content)') &&
    overviewTab.includes('parseNodeName(resolved.leafTag)') &&
    overviewTab.includes('parsed.cleanName') &&
    overviewTab.includes('fi fi-{activeNodeFlagCode.toLowerCase()}') &&
    !overviewTab.includes('selectPolicy') &&
    !overviewTab.includes('lite-node-dropdown') &&
    !overviewTab.includes('dropdownGroups'),
  'Lite Overview should resolve the effective leaf node, render its flag asset, and delegate management to NodesTab',
);
assert.ok(
  overviewTab.includes("store.openTab('profiles')") &&
    overviewTab.includes('配置来源') &&
    overviewTab.includes('listProxyConfigs()') &&
    overviewTab.includes('activateSource') &&
    overviewTab.includes('setActiveProxyConfig(id)') &&
    overviewTab.includes('configurationOptions(configurations)') &&
    overviewTab.includes('<Select.Root') &&
    overviewTab.includes('class="lite-proxy-segment"') &&
    overviewTab.includes('class="lite-hero"') &&
    overviewTab.includes('class="lite-traffic-bar"') &&
    overviewTab.includes('class="lite-scroll"') &&
    overviewTab.includes('onclick={() => powerOn ? guiState.disconnect() : guiState.connect()}') &&
    !overviewTab.includes('class="lite-chart"'),
  'Lite Overview should keep the unified power hero card, full-width scroll host, mode selector, and narrow subscription source chooser',
);
const [command, proxy, runtime, db, state] = readActivation(path => read(`src-tauri/src/${path}`));
const desktop = {
  lite: overviewTab,
  pro: read('src/lib/components/overview/OverviewController.svelte'),
  panel: read('src/lib/components/overview/ProfessionalOverview.svelte'),
  service: read('src/lib/services/config.ts'),
  command, proxy, runtime, db, state,
};

function serviceFn(source, name) {
  const body = source.match(new RegExp(`^(?:export async )?function ${name}\\([\\s\\S]*?^}`, 'm'))?.[0];
  assert.ok(body, `missing service function ${name}`);
  return body;
}

function checkService(service) {
  // Ignore diagnostic strings, but preserve literals used by the contract.
  const activate = serviceFn(service, 'setActiveProxyConfig').replace(
    /'(?:\\.|[^'\\])*'|"(?:\\.|[^"\\])*"|`(?:\\.|[^`\\])*`/g,
    value => /^'(proxy_config_set_active|switch-config|not-submitted|succeeded|failed|config_apply_failed)'$/.test(value) ? value : "''",
  );
  steps('operation ID source', serviceFn(service, 'newOperationId'),
    'const bytes = crypto.getRandomValues(new Uint8Array(16));');
  const request = "const request = invoke<ApplyOutcome>('proxy_config_set_active', { id, operationId, ...(guard && { guard }) });";
  const receipt = 'const outcome = await (guard ? request.catch(guardedFailure) : request);';
  const applied = 'const applied = checkApply(outcome);';
  steps('omit absent guards', activate,
    'export async function setActiveProxyConfig(id: string | null, guard?: ProfileOperationGuard): Promise<ApplyOutcome> {', request);
  assert.equal(activate.match(/\binvoke\b/g)?.length, 1, 'only one activation request');
  assert.equal(activate.match(/\breturn\b/g)?.length, 1, 'activation must not return before reconciliation');
  assert.equal(activate.match(/\breconcileTunAfterConfigMutation\b/g)?.length, 1, 'only one reconciliation');
  steps('guard before IPC', activate, 'if (guard) checkGuard(id, guard);', 'const operationId = newOperationId();', request);
  assert.doesNotMatch(activate.slice(0, activate.indexOf('const request')).replace(/if\s*\(guard\)\s*checkGuard\(id, guard\);/, ''),
    /\b(?:if|throw|switch|requireProMode|subscriptionAuthorized)\b/, 'activation must not gate IPC on layout or guard presence');
  steps('guarded rejection', activate, request, receipt);
  steps('apply classification', activate, receipt, applied);
  steps('missing receipt', activate, receipt, 'if (!outcome) uncertainReceipt();', applied);
  steps('guarded receipt', activate, receipt,
    "if (guard) verifyApply(outcome, id, guard.expectedRevision, 'switch-config');",
    "if (guard && outcome.status === 'failed') throw { code: 'config_apply_failed' };", applied);
  steps('unguarded receipt', activate, receipt,
    `if (!guard) {
       if (id === null) {
         if (outcome.trigger !== 'switch-config' || outcome.profileId != null || outcome.status !== 'not-submitted' ||
             outcome.coreInstanceId != null || outcome.configRevision != null) uncertainReceipt();
       } else {
         const revision = Number(outcome.configRevision);
         if (outcome.status === 'succeeded' && (!Number.isSafeInteger(revision) || revision < 1)) uncertainReceipt();
         verifyApply(outcome, id, revision, 'switch-config');
       }
       if (outcome.status === 'failed') throw { code: 'config_apply_failed' };
     }`, applied);
  steps('post-apply reconciliation', activate, applied,
    'if (applied && !guard) await reconcileTunAfterConfigMutation(', 'return outcome;');
  steps('uncertain receipt', serviceFn(service, 'uncertainReceipt'), "throw { code: 'config_apply_uncertain' };");
  const failure = serviceFn(service, 'guardedFailure');
  assert.doesNotMatch(failure, /throw\s+(?:error|failure)\b/, 'guarded failure must not expose the request');
  steps('guarded failure', failure,
    'const details = reason && operationReasons.has(reason) ? { reason } : undefined;',
    'if (code && operationCodes.has(code)) throw { code, details };',
    "if (details) throw { code: 'failed', details };", 'uncertainReceipt(); }');
  steps('guard validation', serviceFn(service, 'checkGuard'),
    'const generation = guard.expectedSelectionGeneration;',
    `if (!id || !Number.isSafeInteger(guard.expectedRevision) || guard.expectedRevision < 1 ||
       (generation !== undefined && (!Number.isSafeInteger(generation) || generation < 0)) ||
       (guard.expectedActiveId !== null && !guard.expectedActiveId?.trim())) uncertainReceipt();`);
  steps('receipt validation', serviceFn(service, 'verifyApply'),
    'if (!id || receipt?.trigger !== trigger || receipt.profileId !== id) uncertainReceipt();',
    `if (receipt.status === 'succeeded') {
       if (typeof receipt.coreInstanceId !== 'string' || !receipt.coreInstanceId.trim() ||
           receipt.configRevision !== String(revision)) uncertainReceipt();
     } else if (receipt.status === 'not-submitted' || receipt.status === 'failed') {
       if (receipt.coreInstanceId != null || receipt.configRevision != null) uncertainReceipt();
     } else { uncertainReceipt(); }`);
}

function checkDesktopActivation({ lite, pro, panel, service, command, proxy, runtime, db, state }) {
  const code = source => source.replace(/<!--[\s\S]*?-->|\/\*[\s\S]*?\*\/|\/\/[^\n]*/g, ' ');
  const overview = code(lite);
  const controller = code(pro);
  assert.match(overview, /\{#if store\.uiMode === 'pro'\}\s*<OverviewController [^>]*\/>\s*\{:else\}[\s\S]*?void activateSource\(value\);/,
    'Lite and Pro must expose the profile chooser');
  assert.match(code(panel), /bind:value=\{\(\) => profiles\.selected, actions\.chooseProfile\}/, 'Pro chooser binding');
  assert.match(controller, /<ProfessionalOverview [^>]*\{actions\}/, 'Pro chooser actions');
  for (const [mode, body] of [
    ['Lite', overview.match(/^  async function activateSource\(id: string\) \{[\s\S]*?^  }/m)?.[0]],
    ['Pro', controller.match(/^    chooseProfile: \(id\) => \{[\s\S]*?^    },/m)?.[0]],
  ]) {
    assert.ok(body && !/uiMode|requireProMode|subscriptionAuthorized/.test(body) &&
      /^\s*const activation = await setActiveProxyConfig\(id\);/m.test(body),
      `${mode} must activate without a guard or layout permission`);
  }
  checkService(code(service));
  assert.doesNotMatch(command, /subscription_authorized|require_pro_mode/,
    'profile activation must remain usable in either layout without a subscription-only authorization branch');
  checkActivation(command, proxy, runtime, db, state);
}

checkDesktopActivation(desktop);
const delegate = /let result =\s*proxy_config::set_active_tracked/;
const payload = '{ id, operationId, ...(guard && { guard }) }';
for (const [key, from, to, failure, fn = 'setActiveProxyConfig'] of [
  ['lite', 'await setActiveProxyConfig(id)', 'await setActiveProxyConfig(id, guard)', /Lite must activate/],
  ['pro', 'await setActiveProxyConfig(id)', 'await setActiveProxyConfig(id, guard)', /Pro must activate/],
  ...['{ id, operationId, guard: null }', '{ id, operationId, guard: undefined }',
    '{ id, ...(guard && { guard }) }', '{ id, ...(guard && { guard: { ...guard, operationId } }) }',
    '{ id, operationId, extra: true, ...(guard && { guard }) }',
  ].map(invalid => ['service', payload, invalid, /^omit absent guards:/]),
  ['service', 'crypto.getRandomValues(new Uint8Array(16))', 'new Uint8Array(16)', /^operation ID source:/, 'newOperationId'],
  ['service', 'if (guard) checkGuard(id, guard);', '', /^guard before IPC:/],
  ['service', 'const request =', 'if (!guard) throw new Error(); const request =', /must not gate IPC/],
  ['service', 'request.catch(guardedFailure)', 'request', /^guarded rejection:/],
  ['service', 'if (!outcome) uncertainReceipt();', '', /^missing receipt:/],
  ['service', "if (guard) verifyApply(outcome, id, guard.expectedRevision, 'switch-config');", '', /^guarded receipt:/],
  ['service', "if (guard && outcome.status === 'failed') throw { code: 'config_apply_failed' };", '', /^guarded receipt:/],
  ['service', 'const applied = checkApply(outcome);', 'const applied = true;', /^apply classification:/],
  ['service', 'if (applied && !guard)', 'if (applied)', /^post-apply reconciliation:/],
  ['service', "throw { code: 'config_apply_uncertain' };", '', /^uncertain receipt:/, 'uncertainReceipt'],
  ['service', 'operationReasons.has(reason)', 'true', /^guarded failure:/, 'guardedFailure'],
  ['service', 'operationCodes.has(code)', 'true', /^guarded failure:/, 'guardedFailure'],
  ['service', 'uncertainReceipt();', 'throw error;', /must not expose/, 'guardedFailure'],
  ['service', 'guard.expectedRevision < 1', 'false', /^guard validation:/, 'checkGuard'],
  ['service', '!guard.expectedActiveId?.trim()', 'false', /^guard validation:/, 'checkGuard'],
  ['service', 'generation < 0', 'false', /^guard validation:/, 'checkGuard'],
  ['service', 'receipt?.trigger !== trigger', 'false', /^receipt validation:/, 'verifyApply'],
  ['service', 'receipt.profileId !== id', 'false', /^receipt validation:/, 'verifyApply'],
  ['service', '!receipt.coreInstanceId.trim()', 'false', /^receipt validation:/, 'verifyApply'],
  ['service', 'receipt.configRevision !== String(revision)', 'false', /^receipt validation:/, 'verifyApply'],
  ['service', 'receipt.coreInstanceId != null || receipt.configRevision != null', 'false', /^receipt validation:/, 'verifyApply'],
  ['service', "receipt.status === 'failed'", 'false', /^receipt validation:/, 'verifyApply'],
  ['service', /else\s*\{\s*uncertainReceipt\(\);\s*\}/, '', /^receipt validation:/, 'verifyApply'],
  ['service', "verifyApply(outcome, id, revision, 'switch-config');", '', /^unguarded receipt:/],
  ['service', 'outcome.coreInstanceId != null || outcome.configRevision != null', 'false', /^unguarded receipt:/],
  ['service', '!Number.isSafeInteger(revision)', 'false', /^unguarded receipt:/],
  ['service', "if (outcome.status === 'failed') throw { code: 'config_apply_failed' };", '', /^unguarded receipt:/],
  ['command', 'guard: Option<ProfileOperationGuard>', 'guard: ProfileOperationGuard', /^activation IPC:/],
  ['command', /id\.clone\(\),\s*guard\.as_ref\(\)/, 'id.clone(), None', /^activation IPC:/],
  ['command', delegate, 'require_pro_mode()?; let result = proxy_config::set_active_tracked', /either layout/],
  ['command', delegate, 'subscription_authorized()?; let result = proxy_config::set_active_tracked', /either layout/],
  ['proxy', /None => state\s*\.get_proxy_config\(target_id\)\?/, 'None => unreachable!()', /^select_locked:/, 'select_locked'],
  ['proxy', 'select_locked(state, &target_id, guard, operation)', 'select_locked(state, &target_id, None, operation)', /^set_active_tracked:/, 'set_active_tracked'],
  ['proxy', 'runtime_apply::switch_locked(state, cfg, None, generation, operation).await', 'unreachable!()', /^select_locked:/, 'select_locked'],
  ['runtime', 'switch_fenced(', 'bypass_coordinator(', /^switch_locked:/, 'switch_locked'],
]) {
  const owner = key === 'command' ? rustFn(command, 'proxy_config_set_active') :
    key === 'service' ? serviceFn(desktop.service, fn) :
    key === 'runtime' || key === 'proxy' ? rustFn(desktop[key], fn) : desktop[key];
  const pattern = typeof from === 'string' ? from : new RegExp(from.source, 'g');
  let hits = 0;
  const broken = owner.replaceAll(pattern, () => { hits++; return to; });
  assert.equal(hits, 1, 'expected one desktop activation mutation: ' + from);
  assert.ok(broken !== owner, 'unchanged desktop activation fixture');
  const changed = desktop[key].replace(owner, () => broken);
  assert.throws(() => checkDesktopActivation({ ...desktop, [key]: changed }), { code: 'ERR_ASSERTION', message: failure });
}
assert.ok(
  !nodesTab.includes("store.uiMode === 'lite' ? 'list' : 'grid'") &&
    !nodesTab.includes('isLite={') &&
    !nodesToolbar.includes('isLite:'),
  'NodesTab should keep the same view behavior and controls in Lite and Pro modes',
);
assert.ok(
  !/class="grid-card-wrap"[\s\S]{0,100}onmouseenter/.test(nodesGridCard) &&
    /class="grid-history-trigger"[\s\S]{0,160}onmouseenter/.test(nodesGridCard),
  'grid delay history should only be triggered from the bottom status region',
);
assert.ok(
  nodesGridCard.includes('<RefreshCw />') &&
    nodesGridCard.includes('size="icon-xs"') &&
    nodesGridCard.includes('variant="ghost"') &&
    nodesGridCard.includes('onmouseenter={() => onHidePopover(0)}') &&
    !nodesGridCard.includes('{:else}测速{/if}'),
  'the grid probe action should be an unobstructed icon button',
);
assert.ok(
  /class="grid-card-header"[\s\S]{0,180}<Check \/>[\s\S]{0,180}grid-card-name/.test(
    nodesGridCard,
  ) && nodesGridCard.includes('padding-right: 20px'),
  'the selected marker should sit before the node name and reserve the probe action space',
);
assert.ok(
  nodesGroupSidebar.includes('<div class="group-list">') &&
    nodesGroupSidebar.includes('title={group.name}') &&
    nodesGroupSidebar.includes('overflow-y: auto') &&
    /<\/div>\s*\{#if getGroupKindStyle\(group.kind\)\}/.test(nodesGroupSidebar),
  'the policy-group title should stay fixed while names expose a tooltip and kinds use a second line',
);

console.log('desktop-shell: ok');
