import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const read = (path) => readFileSync(path, 'utf8');

const versionPanel = read('src/lib/components/settings/CoreConfigPanel.svelte');
const versionCard = read('src/lib/components/core/KernelVersionCard.svelte');
const draggableModal = read('src/lib/components/DraggableModal.svelte');
const kernelVersionService = read('src/lib/services/kernel-version.ts');
const releaseCheckPolicy = read('src/lib/services/release-check-policy.ts');
const updaterService = read('src/lib/services/updater.svelte.ts');
const advancedPanel = read('src/lib/components/settings/ConfigEditorPanel.svelte');
const transfer = read('src/lib/components/settings/KernelSettingsTransfer.svelte');
const service = read('src/lib/services/core.ts');
const commandRegistry = read('src-tauri/src/application/commands.rs');
const model = read('src-tauri/src/models/app_config.rs');
const migration = read('src-tauri/src/services/kernel_settings.rs');
const compose = read('src-tauri/src/configuration/compose.rs');
const appConfigService = read('src-tauri/src/services/app_config.rs');
const tunRuntime = read('src-tauri/src/kernel/zero/runtime.rs');
const tunPanel = read('src/lib/components/settings/TunSettingsPanel.svelte');

assert.ok(
  advancedPanel.includes('<KernelSettingsTransfer />') &&
    transfer.includes('配置迁移') &&
    transfer.includes('importSettings') &&
    transfer.includes('exportSettings') &&
    transfer.includes('导入或导出 DNS、TUN 和客户端运行偏好'),
  'advanced settings must expose the portable migration actions with concise copy',
);
assert.ok(
  !versionPanel.includes('KernelSettingsTransfer') &&
    !versionPanel.includes('importClientKernelSettings') &&
    !versionPanel.includes('exportClientKernelSettings'),
  'kernel version management must not contain client settings migration',
);
assert.ok(
  draggableModal.includes('destroy()') && draggableModal.includes('node.remove()'),
  'portaled version dialogs must release their document.body node when navigation unmounts the owner',
);
assert.ok(
  releaseCheckPolicy.includes('RELEASE_CHECK_INTERVAL_MS = 6 * 60 * 60 * 1000') &&
    kernelVersionService.includes('cachedVersionList') &&
    kernelVersionService.includes('pendingVersionList') &&
    kernelVersionService.includes('RELEASE_CHECK_FAILURE_RETRY_MS') &&
    updaterService.includes('UPDATE_CHECK_INTERVAL_MS = RELEASE_CHECK_INTERVAL_MS') &&
    updaterService.includes("document.visibilityState === 'visible') this.runScheduledCheck();") &&
    versionPanel.includes('listKernelVersions({ force })') &&
    versionPanel.includes('onclick={() => loadVersions(true)}') &&
    versionCard.includes('更新信息暂不可用'),
  'app and kernel release checks must share a six-hour cadence, cache results, deduplicate requests, and reserve bypass for manual refresh',
);
assert.ok(
  service.includes("invoke<[AppConfig, ApplyOutcome | null]>('app_config_import_kernel_settings'") &&
    service.includes("invoke('app_config_export_kernel_settings'"),
  'the frontend service must use typed import/export commands',
);
assert.ok(
  commandRegistry.includes('app_config_import_kernel_settings') &&
    commandRegistry.includes('app_config_export_kernel_settings'),
  'Tauri must register both kernel settings commands',
);
assert.match(model, /CLIENT_SETTINGS_EXPORT_SCHEMA: &str = "znet\.client-settings\.v2"/);
assert.match(model, /pub struct ClientSettingsBundle \{/);
assert.match(model, /pub system_proxy: AppSystemProxyConfig/);
assert.match(model, /pub dns: ClientDnsConfig/);
assert.match(model, /pub url_test: AppUrlTestConfig/);
assert.match(model, /pub include_cidrs: Vec<String>/);
assert.match(model, /pub bypass_rules: Vec<String>/);
assert.match(
  model.slice(model.indexOf('impl Default for AppTunConfig'), model.indexOf('impl AppTunConfig')),
  /enabled: false/,
  'new installs must keep privileged TUN explicitly disabled while retaining prepared defaults',
);
assert.ok(
  tunRuntime.includes('"include_cidrs"') &&
    tunRuntime.includes('"exclude_cidrs"') &&
    tunPanel.includes('TUN 接管网段') &&
    tunPanel.includes('管理绕过规则'),
  'portable TUN route inclusion and exclusion must reach tun.start and remain manageable',
);
assert.ok(
  migration.includes('MAX_IMPORT_BYTES') &&
    migration.includes('CLIENT_SETTINGS_EXPORT_SCHEMA') &&
    compose.includes('pub fn build_runtime_config('),
  'v2 portable settings must reject oversized/unknown schemas and feed the single deterministic runtime generator',
);

assert.ok(migration.includes('prepare_update(current, patch)'));
assert.ok(appConfigService.includes('compose::build_runtime_config('));
assert.ok(appConfigService.includes('compose::validate_kernel_candidate(&bundle)'));
assert.ok(compose.includes('compose_dns_layers(&mut config, app, Some(proxy_config), &effective_endpoints)'));
for (const key of ['dns_customized', 'dns_disabled']) {
  assert.ok(migration.includes(`${key}: config.${key},`));
  assert.ok(migration.includes(`${key}: Some(bundle.${key}),`));
}
assert.ok(compose.includes('apply_runtime_defaults(&mut config, app)'));
console.log('kernel-settings: ok');
