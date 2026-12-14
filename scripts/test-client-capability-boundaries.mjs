import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
const read = path => readFileSync(new URL(`../${path}`, import.meta.url), 'utf8');
const host = path => read(`src-tauri/src/${path}`);

// Match a rustfmt function through its same-indent closing brace. A call in
// another function (including a test) cannot satisfy an ownership check.
function rustFn(source, name) {
  const match = source.match(new RegExp(`^( *)(?:pub(?:\\(crate\\))? )?(?:async )?fn ${name}\\([\\s\\S]*?^\\1}`, 'm'));
  assert.ok(match, `missing Rust function ${name}`);
  return match[0];
}

test('migrated subscription execution cannot restore its own HTTP backend', () => {
  const proxy = host('services/proxy_config.rs');
  const options = host('services/proxy_config/subscription_options.rs');
  // URL parsing in preference helpers isn't an executor. Check the entire
  // modules for backends and keep the strict ban in each fetch entry point.
  for (const source of [proxy, options]) {
    assert.doesNotMatch(source, /reqwest::(?!Url::parse\()|TcpStream::|Command::|\.send\(\)/);
  }
  for (const [source, name] of [
    [proxy, 'sync_subscription_observed'],
    [proxy, 'fetch_subscription_providers'],
    [options, 'fetch_site_icon_blocking_with_policy'],
  ]) {
    const fetch = rustFn(source, name);
    assert.doesNotMatch(fetch, /reqwest::|TcpStream::|Command::/, `${name}: use the network capability`);
    assert.match(fetch, /network::get_conditional_in_batch_with_route_resolver_\w+\(/);
  }
});
test('VM execution and admission adapters cannot own native IO or kernel channels', () => {
  for (const file of ['runtime.rs', 'bridge.rs', 'policy.rs']) {
    assert.doesNotMatch(read(`src-tauri/crates/plugin-sandbox/src/${file}`), /reqwest::|std::fs|TcpStream|UnixStream|kernel::|std::process/);
  }
});
test('management remains runtime neutral and client execution cannot depend on plugin runtime', () => {
  assert.doesNotMatch(read('src-tauri/crates/client-core/Cargo.toml'), /reqwest|tauri|rquickjs|znet-plugin/);
  assert.doesNotMatch(read('src-tauri/crates/client-capabilities/Cargo.toml'), /tauri|rquickjs|znet-plugin|znet-engine/);
});
test('remote rules use bounded network capabilities and builtins stay embedded', () => {
  const artifacts = host('services/rule_artifact.rs');
  const users = host('services/user_rules.rs');
  assert.doesNotMatch(artifacts, /reqwest::|\.send\(\)/);
  assert.doesNotMatch(users, /reqwest::|\.send\(\)/);
  const remote = rustFn(artifacts, 'refresh_remote_rule_set_routed');
  const user = rustFn(users, 'refresh_remote_user_rule_set');
  for (const fetch of [remote, user]) {
    assert.match(fetch, /subscription::web_read\(/);
    assert.match(fetch, /store_verified_zrs\(&db,/);
  }
  assert.match(remote, /network::get_conditional\(\s*&lease,[^)]*MAX_RULE_INPUT_BYTES/);
  assert.match(remote, /network::get_conditional_in_batch_with_route_resolver_headers_and_policy\(\s*&lease,[^)]*MAX_RULE_INPUT_BYTES/);
  assert.match(user, /network::get_conditional\(\s*&lease,[^)]*MAX_REMOTE_RULE_BYTES/);
  const builtins = host('services/builtin_rules.rs');
  assert.doesNotMatch(builtins, /reqwest::|\.send\(\)|network::|download::/);
  assert.match(rustFn(builtins, 'embedded_file'), /include_bytes!\(/);
  assert.match(rustFn(builtins, 'install_embedded_catalog'), /embedded_file\([^;]+;\s*validate_asset\([^;]+;\s*let meta = rule_artifact::store_verified_zrs\(/);
});

test('remote and embedded rule publication uses the file capability', () => {
  const store = rustFn(host('services/rule_artifact.rs'), 'store_verified_zrs');
  assert.match(store, /files::publish\(/, 'store_verified_zrs must delegate publication to files::publish');
  assert.doesNotMatch(store, /fs::(?:write|rename)\(/);
});

test('configuration imports delegate migrated effects', () => {
  const source = host('services/proxy_config.rs');
  assert.match(rustFn(source, 'import'), /material::import_with_options\(/);
  const material = host('configuration/material.rs');
  assert.match(material, /files::read\(/);
  assert.doesNotMatch(material, /std::fs|fs::read/);
  const settings = read('src-tauri/src/services/kernel_settings.rs');
  assert.doesNotMatch(settings, /fs::read|fs::write/);
  assert.match(settings, /files::(?:read|publish)/);
  assert.doesNotMatch(source, /std::fs|fs::read/, 'proxy_config must leave filesystem access to material');
});
test('automatic startup and activation never export full configuration', () => {
  for (const path of [
    'runtime_host/start.rs', 'runtime_host/spawn.rs', 'capture/connection.rs',
    'commands/proxy_config.rs', 'commands/gui_core/dns_apply.rs', 'commands/gui_core.rs',
    'services/proxy_config.rs', 'services/user_rules.rs', 'configuration/route_editor.rs',
    'configuration/compose.rs', 'configuration/runtime_apply.rs',
    'configuration/capture_apply.rs', 'configuration/apply.rs',
  ]) {
    assert.doesNotMatch(host(path), /export_active/, `${path}: use runtime_apply, not export_active`);
  }
  assert.match(host('runtime_host/spawn.rs'), /runtime_apply::apply_ready_child\(/);
  const runtime = host('configuration/runtime_apply.rs');
  assert.match(rustFn(runtime, 'apply_ready_child'), /submit\(\s*state,\s*ApplyTrigger::Startup,/);
  assert.match(rustFn(runtime, 'submit'), /capture_apply::apply_bundle\(/);
  assert.match(rustFn(host('services/proxy_config.rs'), 'set_active'), /runtime_apply::switch_locked\(/);
  assert.match(read('src-tauri/src/kernel/configuration.rs'), /config\.apply_runtime/);
  assert.doesNotMatch(read('src-tauri/src/kernel/zero/commands.rs'), /pub async fn apply_config/);
});

test('component admission and shutdown use the shared lifecycle owner', () => {
  assert.match(read('src-tauri/crates/plugin-sandbox/src/policy.rs'), /\.admit_component\(/);
  assert.doesNotMatch(read('src-tauri/crates/plugin-sandbox/src/policy.rs'), /\.admit\(/);
  for (const path of ['runtime_host/shutdown.rs', 'application/mod.rs']) {
    assert.match(read(`src-tauri/src/${path}`), /capabilities.*\.shutdown\(\)|capabilities\(\)\.shutdown\(\)/s);
  }
});

test('desktop host cannot enable experimental guest network or accept a custom registry', () => {
  const host = read('src-tauri/src/services/plugins.rs') + read('src-tauri/src/services/plugins/operations.rs');
  assert.doesNotMatch(host, /execute_network_lab|Remote::new|reqwest::/);
  assert.match(read('src-tauri/src/services/plugins/io.rs'), /network::get/);
  const commands = read('src-tauri/src/commands/plugins.rs');
  assert.doesNotMatch(commands, /directory_url|registry_url|source: String|public_key/);
  assert.match(commands, /plugins_supported/);
});

test('native downloads and probes cannot restore private HTTP executors', () => {
  for (const path of [
    'services/kernel_manager.rs',
    'services/network_probe.rs',
    'services/download/mod.rs',
    'services/download/transfer.rs',
    'services/plugins/io.rs',
    'commands/app_update/download.rs',
  ]) {
    assert.doesNotMatch(read(`src-tauri/src/${path}`), /reqwest::blocking::Client|reqwest::Proxy|\.send\(\)/);
  }
  assert.match(read('src-tauri/src/services/download/transfer.rs'), /network::stream_get/);
  assert.match(read('src-tauri/src/services/network_probe.rs'), /network::get/);
});

test('desktop UI routes opener and clipboard effects through host commands', () => {
  const componentPaths = [
    'components/settings/CoreConfigPanel.svelte',
    'components/settings/AboutPanel.svelte',
    'components/settings/AppConfigPanel.svelte',
    'components/tabs/RulesTab.svelte',
    'components/tabs/PluginsTab.svelte',
    'components/tabs/PluginCatalog.svelte',
    'components/tabs/ConnectionInspectorWorkspace.svelte',
  ];
  for (const path of componentPaths) {
    assert.doesNotMatch(read(`src/lib/${path}`), /@tauri-apps\/plugin-opener/);
  }
  assert.match(read('src/lib/services/platform.ts'), /platform_open_url/);
  assert.match(read('src/lib/services/clipboard.ts'), /platform_clipboard_write/);
});

test('system mutations and diagnostic jobs are admitted as native operations', () => {
  for (const path of ['commands/system_proxy.rs', 'commands/gui_core.rs', 'commands/proxy_mode.rs', 'commands/tool_jobs.rs']) {
    assert.match(read(`src-tauri/src/${path}`), /native_operation::execute_async/);
  }
  assert.match(read('src-tauri/src/commands/tool_jobs.rs'), /job:\{\}:\{:\?\}/);
  assert.match(read('src-tauri/src/services/probe/manual.rs'), /native_operation::execute_async/);
  const app = host('application/mod.rs');
  assert.match(rustFn(app, 'run'), /restore_persisted_runtime_state\(&app_state\)/);
  assert.match(rustFn(app, 'restore_persisted_runtime_state'), /restore_deferred_runtime_jobs\(app_state\)/);
  const restore = rustFn(app, 'restore_deferred_runtime_jobs');
  for (const [kind, path] of [['tool', 'services/tool_jobs.rs'], ['probe', 'services/probe/runtime.rs']]) {
    assert.ok(restore.includes(`app_state.${kind}_runtime().ensure_restored(app_state.capabilities())`),
      `restore ${kind} jobs through the runtime with app capabilities`);
    const runtime = host(path);
    const ensure = rustFn(runtime, 'ensure_restored');
    assert.match(ensure, new RegExp(`${kind}_job_store::load\\(manager\\)`));
    assert.match(ensure, /self\.restore\(jobs, revision,/);
    assert.match(runtime, new RegExp(`${kind}_job_store::save\\(`));
  }
});

test('persistent logs and exports sanitize data and use managed operations', () => {
  assert.match(read('src-tauri/src/services/logs.rs'), /redaction::(?:text|sensitive)/);
  assert.match(read('src-tauri/src/commands/debug.rs'), /native_operation::execute_async/);
  assert.match(read('src-tauri/src/commands/logs.rs'), /native_operation::execute_async/);
});
