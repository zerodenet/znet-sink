import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { checkActivation, production, readActivation, rustFn, steps } from './profile-activation-checks.mjs';
const read = path => readFileSync(new URL(`../${path}`, import.meta.url), 'utf8');
const host = path => read(`src-tauri/src/${path}`);

const activation = readActivation(host);
const [command, proxy, runtime, db, state] = activation;

test('migrated subscription execution cannot restore its own HTTP backend', () => {
  const options = host('services/proxy_config/subscription_options.rs');
  // URL parsing in preference helpers isn't an executor. Check the entire
  // modules for backends and keep the strict ban in each fetch entry point.
  for (const source of [proxy, options]) {
    assert.doesNotMatch(source, /reqwest::(?!Url::parse\()|TcpStream::|Command::|\.send\(\)/);
  }
  const observed = production(proxy, 'sync_subscription_observed');
  assert.doesNotMatch(rustFn(proxy, 'sync_subscription_observed'), /reqwest::|TcpStream::|Command::/);
  steps('observed refresh', observed, '{ sync_tracked(state, id, observer, initial, guard, None, false).await }');
  checkRefresh(command, proxy);
  for (const [source, name] of [
    [proxy, 'sync_tracked'],
    [proxy, 'fetch_subscription_providers'],
    [options, 'fetch_site_icon_blocking_with_policy'],
  ]) {
    const fetch = production(source, name);
    assert.doesNotMatch(rustFn(source, name), /reqwest::|TcpStream::|Command::/, name + ': use the network capability');
    const routed = fetch.match(/network::get_conditional_in_batch_with_route_resolver_\w+\(/);
    assert.ok(routed, name + ': use the routed network capability');
    steps(name, fetch, 'let lease = znet_client_capabilities::subscription::web_read(',
      routed[0] + '&lease,', '.take(&lease)');
  }
});

function checkRefresh(command, proxy) {
  steps('refresh IPC', production(command, 'proxy_config_sync_subscription'),
    'id: String, request_id: Option<String>, guard: Option<ProfileOperationGuard>, operation_id: String,) -> AppResult<SyncProxyConfigOutcome>',
    'let request_id = check_progress_request_id(request_id.as_deref())?;',
    'let op = state.db().begin_operation(Some(operation_id), Kind::Refresh).map_err(operation_error)?;',
    'let result = proxy_config::sync_tracked(state.inner(), &id, request_id.map(|_| &observer as _), None, guard.as_ref(), op.as_ref(), false,).await;',
    'let mut result = proxy_config::finish_operation(state.inner(), op.as_ref(), result, |r| { r.apply_outcome.as_ref() }).map_err(operation_error)?;',
    'app.emit(', 'Ok(result) }');
  steps('refresh lease', production(proxy, 'sync_tracked'),
    'let lease = znet_client_capabilities::subscription::web_read(&capabilities, "", MAX_SUBSCRIPTION_BYTES,)',
    'network::get_conditional_in_batch_with_route_resolver_and_headers(&lease, &url, ua, MAX_SUBSCRIPTION_BYTES,',
    'Some(&batch), |hop| route(hop),)?.take(&lease)');
}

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

function checkImport(command, source, material) {
  steps('internal import', production(source, 'import'),
    '{ import_guarded(state, input, state.get_app_config()?.selection_generation).await }');
  steps('import IPC', production(command, 'proxy_config_import'),
    'let generation = preview_generation(input.expected_selection_generation, input.input.activate)?;',
    'proxy_config::import_guarded(state.inner(), input.input, generation).await.map_err(operation_error)?;');
  steps('import material', production(source, 'import_guarded'),
    'let content = crate::configuration::material::import_with_options(state.capabilities(), input.content, input.path, input.preserve_rules,)?;',
    'create_guarded(state, CreateProxyConfigInput { name: input.name, content, preserve_rules: Some(input.preserve_rules),',
    'dns_preference: input.dns_preference, activate: input.activate, }, generation,).await');
  steps('validate before save', production(source, 'create_guarded'),
    'let bundle = compose::build_runtime_config(&app, &config, state.db().data_dir(), None)?;',
    'compose::validate_kernel_candidate(&bundle)?; persist_new(state, &mut config)?;');
  steps('material import', production(material, 'import_with_options'),
    'import_for_platform(manager, content, path, preserve_rules,');
  steps('file capability', production(material, 'import_for_platform'),
    'let lease = policy.begin(', 'files::read(&lease, &selected, MAX_BYTES).and_then(|resource| resource.take(&lease))');
}

const imports = [command, proxy, host('configuration/material.rs')];
test('configuration imports delegate migrated effects', () => {
  checkImport(...imports);
  const [, source, material] = imports;
  assert.doesNotMatch(material, /std::fs|fs::read|fs::write/);
  const settings = read('src-tauri/src/services/kernel_settings.rs');
  assert.doesNotMatch(settings, /fs::read|fs::write/);
  assert.match(settings, /files::(?:read|publish)/);
  assert.doesNotMatch(source, /std::fs|fs::read|fs::write/, 'proxy_config must leave filesystem access to material');
});

function checkRegistration(registry, command, db) {
  const register = production(registry, 'register');
  for (const name of ['import', 'sync_subscription', 'set_active', 'operation_status']) {
    steps('profile registration', register, 'tauri::generate_handler![', 'proxy_config_commands::proxy_config_' + name + ',',
      ']; builder.invoke_handler(', 'handler(invoke)');
  }
  steps('operation lookup', production(command, 'proxy_config_operation_status'),
    'operation_id: String,) -> AppResult<Option<Receipt>> { state.db().operation_status(&operation_id).map_err(operation_error) }');
  steps('operation lookup', production(db, 'operation_status', 'AppDatabase'),
    'if !valid_operation_id(id) { return Err(',
    '} let conn = self.lock_conn()?; Ok(receipts(&conn, &self.dir)?.into_iter().find(|r| r.operation_id == id)) }');
}

const registration = [host('application/commands.rs'), command, db];
test('profile writes and read-only status use the registered host handler', () => {
  steps('host registration', production(host('application/mod.rs'), 'run'), 'commands::register(builder)');
  checkRegistration(...registration);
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
  assert.match(production(runtime, 'apply_ready_child'), /submit\(\s*state,\s*ApplyTrigger::Startup,/);
  assert.match(production(runtime, 'submit'), /capture_apply::apply_bundle\(/);
  checkActivation(...activation);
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

const jobs = ['application/mod.rs', 'services/tool_jobs.rs', 'services/probe/runtime.rs',
  'services/tool_job_store.rs', 'services/probe_job_store.rs'].map(host);

function checkJobs(app, tool, probe, toolStore, probeStore) {
  const restore = production(app, 'restore_deferred_runtime_jobs');
  // Separate feature gates and non-propagating errors: either runtime must
  // still restore if the other has corrupt history.
  const log = 'crate::services::file_logger::line(&format!("", error.code));';
  steps('deferred jobs', restore,
    `{ #[cfg(feature = "tool-node-probe")]
       if let Err(error) = app_state.probe_runtime().ensure_restored(app_state) { ${log} }
       #[cfg(any(feature = "tool-dns", feature = "tool-route"))]
       if let Err(error) = app_state.tool_runtime().ensure_restored(app_state.capabilities()) { ${log} } }`);
  for (const [kind, runtime, arg] of [['tool', tool, 'manager'], ['probe', probe, 'state']]) {
    const owner = kind === 'tool' ? 'ToolRuntime' : 'ProbeRuntime';
    steps(`${kind} restore`, production(runtime, 'ensure_restored', owner),
      `{ self.restored.get_or_init(|| {
           let (jobs, revision) = crate::services::${kind}_job_store::load(${arg})?;
           let had_history = !jobs.is_empty();
           self.restore(jobs, revision, crate::services::common::now_unix_ms());
           if had_history { self.persist(${arg})?; }
           Ok(())
         }).clone() }`);
  }
  steps('tool persistence', production(tool, 'persist', 'ToolRuntime'),
    '{ self.persist_with(manager, || self.lock_revision()) }');
  steps('tool save', production(tool, "persist_with<'a>", 'ToolRuntime'),
    `let mut revision = acquire(); let snapshots = self.list(None);
     crate::services::tool_job_store::save(manager, &snapshots, &mut revision) }`);
  steps('probe save', production(probe, 'persist', 'ProbeRuntime'),
    'let mut revision = self.storage_revision.lock()', 'let jobs = self.jobs.lock()',
    '.list_probe_jobs(None); crate::services::probe_job_store::save(state, &jobs, &mut revision) }');

  const put = '&[Change::Put { key: KEY.into(), expected: *revision, value, }],';
  const take = '.and_then(|value| value.take(&lease)).map_err(|_| failure())?;';
  steps('tool read', production(toolStore, 'load'),
    `let lease = lease(manager)?; let entry = storage::get(&super::data_dir()?, &lease, KEY)${take}`);
  steps('tool write', production(toolStore, 'save'),
    `let lease = lease(manager)?; let revisions = storage::change(&super::data_dir()?, &lease, ${put})${take}`);
  steps('probe read', production(probeStore, 'load'),
    `let lease = lease(state.capabilities())?;
     let entry = storage::get_with(&lease, KEY, || Ok(state.db().as_ref()))${take}`);
  steps('probe write', production(probeStore, 'save'),
    `let lease = lease(state.capabilities())?;
     let revisions = storage::change_with(&lease, ${put} || Ok(state.db().as_ref()),)${take}`);
}

test('system mutations and diagnostic jobs are admitted as native operations', () => {
  for (const path of ['commands/system_proxy.rs', 'commands/gui_core.rs', 'commands/proxy_mode.rs', 'commands/tool_jobs.rs']) {
    assert.match(read(`src-tauri/src/${path}`), /native_operation::execute_async/);
  }
  assert.match(read('src-tauri/src/commands/tool_jobs.rs'), /job:\{\}:\{:\?\}/);
  assert.match(read('src-tauri/src/services/probe/manual.rs'), /native_operation::execute_async/);
  const [app] = jobs;
  assert.match(production(app, 'run'), /restore_persisted_runtime_state\(&app_state\)/);
  assert.match(production(app, 'restore_persisted_runtime_state'), /restore_deferred_runtime_jobs\(app_state\)/);
  checkJobs(...jobs);
});

// Mutate just one production function in memory. Leave the original text in
// a comment and an unrelated test so neither can rescue the broken chain.
function counterexample(label, check, sources, source, name, pattern, replacement, failure) {
  test(`rejects ${label}`, () => {
    check(...sources); // A broken baseline must never satisfy a negative case.
    assert.equal(sources.filter(input => input === source).length, 1, label + ': ambiguous owner');
    const original = rustFn(source, name);
    const parts = pattern.match(/\w+|::|\S/g).map(part => part.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'));
    const needle = new RegExp(parts.join('\\s*'), 'g');
    assert.equal(original.match(needle)?.length, 1, label + ': expected one match in ' + name);
    const broken = original.replace(needle, match => {
      assert.notEqual(match, replacement, label + ': unchanged mutation');
      return replacement + ' /* ' + match + ' */';
    });
    const changed = source.replace(original, () => broken) + `\n#[cfg(test)]\nmod decoy {\n${original}\n}\n`;
    const inputs = sources.map(input => input === source ? changed : input);
    assert.throws(() => check(...inputs), { code: 'ERR_ASSERTION', message: failure });
  });
}

counterexample('unregistered switch', checkRegistration, registration, registration[0], 'register',
  'proxy_config_commands::proxy_config_set_active,', '', /^profile registration:/);
counterexample('status lookup writing a receipt', checkRegistration, registration, db, 'operation_status',
  'let conn = self.lock_conn()?;', 'self.record_operation(op, status)?; let conn = self.lock_conn()?;', /^operation lookup:/);
counterexample('IPC dropping the guard', checkActivation, activation, command, 'proxy_config_set_active',
  'id.clone(), guard.as_ref()', 'id.clone(), None', /^activation IPC:/);
counterexample('event dropping the guard revision', checkActivation, activation, command, 'proxy_config_set_active',
  'guard.as_ref().map(|g| g.expected_revision)', 'None', /^activation IPC:/);
counterexample('event for another target', checkActivation, activation, command, 'proxy_config_set_active',
  'id.as_deref()', 'None', /^activation IPC:/);
counterexample('unconditional active event', checkActivation, activation, command, 'proxy_config_set_active',
  'publish_selection(', 'app.emit("proxy-configs:updated", "active"); publish_selection(', /^activation IPC:/);
for (const [label, from, to] of [
  ['unchecked event receipt', 'matches_request && confirmed', 'matches_request'],
  ['event ignoring request', 'matches_request && confirmed', 'confirmed'],
  ['event on rejected or uncertain selection', 'ApplyStatus::InProgress => false', 'ApplyStatus::InProgress => true'],
  ['event ignoring revision', 'expected_revision.is_none_or(|r| r == revision)', 'true'],
  ['offline event with identity', 'outcome.core_instance_id.is_none()', 'true'],
  ['dropped confirmed event', 'emit("proxy-configs:updated", "active");', ''],
  ['dropped recovery refresh', 'refresh();', ''],
]) {
  counterexample(label, checkActivation, activation, command, 'publish_selection', from, to, /^activation event:/);
}
counterexample('target branch bypassing select_locked', checkActivation, activation, proxy, 'set_active_tracked',
  'select_locked(state, &target_id, guard, operation).await', 'unreachable!()', /^set_active_tracked:/);
counterexample('missing switch even with remove still calling the coordinator', checkActivation, activation, proxy, 'select_locked',
  'runtime_apply::switch_locked(state, cfg, None, generation, operation).await', 'unreachable!()', /^select_locked:/);

for (const [label, condition] of [
  ['revision', 'current.revision != guard.expected_revision'],
  ['active ID', 'active != guard.expected_active_id'],
  ['source', 'current.subscription.as_ref().map(|s| &s.url) != Some(url)'],
  ['generation', 'expected != app.selection_generation'],
  ['invalid empty recovery', 'guard.recover_empty'],
]) {
  counterexample('missing profile conflict on ' + label, checkActivation, activation, db, 'check_profile_guard',
    condition, 'false', /^check_profile_guard: missing conflict/);
}
for (const [label, condition] of [
  ['generation', 'current.selection_generation != app.selection_generation'],
  ['stored ID', 'active_id_tx(&tx,&self.dir)? != app.active_proxy_config_id'],
  ['memory ID', 'active.map(|p| &p.id) != app.active_proxy_config_id.as_ref()'],
  ['active revision', 'saved.revision != row.revision'],
]) {
  counterexample('missing snapshot conflict on ' + label, checkActivation, activation, db, 'check_runtime_snapshot',
    condition, 'false', /^check_runtime_snapshot: missing conflict/);
}
for (const [label, source, name, pattern, replacement, failure] of [
  ['unchecked guarded row', db, 'check_profile_guard', 'crate::services::proxy_config::require_refresh_admitted(current)?;', '', /^check_profile_guard:/],
  ['pending subscription', proxy, 'require_refresh_admitted', 'sub.pending_apply.is_some()', 'false', /^require_refresh_admitted:/],
  ['unchecked history', proxy, 'require_refresh_admitted', 'is_some_and(unclassified_history)', 'is_some_and(|_| false)', /^require_refresh_admitted:/],
  ['ignored unknown reason', proxy, 'unclassified_history', 'sub.last_error_reason == Some(Reason::Unknown)', 'false', /^unclassified_history:/],
  ['ignored error without reason', proxy, 'unclassified_history', '!e.trim().is_empty()', 'false', /^unclassified_history:/],
  ['missing admission', runtime, 'switch_fenced', 'admitted_runtime(state).map_err(admission_error(operation))?', 'state.snapshot_app_and_active()?', /^switch admission:/],
  ['pending activation', runtime, 'admitted_runtime', 'require_no_pending_activation(&app)?;', '', /^admitted_runtime:/],
  ['unchecked active row', runtime, 'admitted_runtime', 'crate::services::proxy_config::require_refresh_admitted(target)?;', '', /^admitted_runtime:/],
  ['unchecked snapshot', runtime, 'admitted_runtime', 'state.db().check_runtime_snapshot(&app,active.as_ref())?;', '', /^admitted_runtime:/],
  ['unchecked candidate', runtime, 'switch_fenced', 'compose::validate_kernel_candidate(&bundle)', 'Ok(())', /^switch preflight:/],
  ['unchecked target', runtime, 'switch_fenced', 'crate::services::proxy_config::require_refresh_admitted(&target)', 'Ok(())', /^switch preflight:/],
  ['empty commit callback', runtime, 'switch_fenced', 'db.commit_selection_fenced(fence, &id, revision, remove, marker, operation)', 'unreachable!()', /^switch commit:/],
  ['missing selection write', db, 'commit_selection_fenced', 'write_app_config_tx(&tx, &self.dir, &app)?;', '', /^commit_selection_fenced:/],
  ['missing profile commit', db, 'commit_selection_fenced', 'commit_profiles(tx, &self.dir, ())', 'unreachable!()', /^commit_selection_fenced:/],
  ['missing transaction commit', db, 'commit_profiles<T>', 'commit_and_restrict(tx, dir)?;', '', /^database commit:/],
  ['missing instance write', state, 'commit_profiles<T>', 'write(&self.db)?', 'unreachable!()', /^publish profiles:/],
  ['stale app memory', state, 'commit_profiles<T>', '*app = saved.app;', '', /^publish profiles:/],
  ['stale profile memory', state, 'commit_profiles<T>', '*configs = saved.configs;', '', /^publish profiles:/],
  ['missing core notification', state, 'commit_profiles<T>', 'self.client_core_configuration_committed(active.as_ref());', '', /^publish profiles:/],
]) {
  counterexample(label, checkActivation, activation, source, name, pattern, replacement, failure);
}

const stopped = 'CoreProcessState::NotStarted | CoreProcessState::Exited';
function checkEditAdmission(source) {
  steps('edit admission', production(source, 'apply_profile_edit_locked'),
    '{ edit_with_runtime(state, previous, candidate, trigger, runtime_state(state)).await }');
  steps('edit admission', production(source, 'edit_with_runtime'),
    'match observed.await? { CoreProcessState::Running => {',
    `} CoreProcessState::Starting => Err(AppError::conflict("", "", "",)),
       CoreProcessState::Failed => Err(AppError::conflict("", "", "",)),
       ${stopped} => {`);
}
counterexample('ambiguous pre-dispatch edit rejection', checkEditAdmission, [runtime], runtime,
  'edit_with_runtime', 'Starting => Err(AppError::conflict', 'Starting => Err(AppError::internal', /^edit admission:/);

const desktopHost = host('runtime_host/owner.rs');
function checkStopped(owner) {
  steps('desktop offline admission', production(owner, 'configuration_state', 'Host'),
    `let state = &process.status.state;
     match state {
       CoreProcessState::Running | CoreProcessState::Starting => Ok(state.clone()),
       ${stopped} if !process.stop_incomplete && process.child.is_none()
         && process.status.pid.is_none() && process.endpoint.is_none() => { Ok(state.clone()) }
       _ => Err(AppError::conflict(`);
}
test('only a clean desktop stop authorizes offline selection', () => {
  steps('desktop observation', production(runtime, 'runtime_state'),
    '#[cfg(not(target_os = ""))] state.runtime_host().configuration_state() }');
  checkStopped(desktopHost);
});
for (const predicate of ['!process.stop_incomplete', 'process.child.is_none()',
  'process.status.pid.is_none()', 'process.endpoint.is_none()']) {
  counterexample('offline admission without ' + predicate, checkStopped, [desktopHost], desktopHost,
    'configuration_state', predicate, 'true', /^desktop offline admission:/);
}

for (const [label, from, to, failure] of [
  ['wildcard offline switch', stopped, '_', /^offline switch:/],
  ['failed treated as stopped', stopped, 'CoreProcessState::Failed | ' + stopped, /^offline switch:/],
  ['starting commit', 'Starting if operation.is_some()', 'Starting => commit(None), _ if operation.is_some()', /^switch rejection:/],
  ['unclassified replacement rejection', 'operation.is_some() || remove.is_some()', 'operation.is_some()', /^switch rejection:/],
  ['unclassified tracked rejection', 'operation.is_some() || remove.is_some()', 'remove.is_some()', /^switch rejection:/],
  ['starting without rejection', 'Starting => Err', 'Starting => Ok', /^switch rejection:/],
  ['failed without rejection', 'Failed => Err', 'Failed => Ok', /^switch rejection:/],
  ['offline commit before preflight', 'preflight()?; commit(None)?;', 'commit(None)?; preflight()?;', /^offline switch:/],
  ['offline submission', 'commit(None)?;', 'commit(None)?; submit();', /^offline switch:/],
  ['wrong offline target', 'Some(id),', 'None,', /^offline switch:/],
  ['wrong intent revision', 'target_revision: revision', 'target_revision: 0', /^online switch:/],
  ['untracked intent admission', 'marker.clone()).map_err(admission_error(operation))', 'marker.clone()).map_err(admission_error(None))', /^online switch:/],
  ['premature online commit', 'let outcome = submit', 'commit(Some(&marker))?; let outcome = submit', /^switch_fenced: no premature commit/],
  ['wrong confirmation marker', 'commit(Some(&marker))', 'commit(None)', /^online switch:/],
  ['duplicate submission', 'let outcome = submit', 'submit(); let outcome = submit', /^switch_fenced: submit only once/],
  ['rejecting unknown intent', 'outcome.status == ApplyStatus::Failed', 'outcome.status == ApplyStatus::Unknown', /^online switch:/],
  ['untracked rejection', 'reject_selection(&marker, operation)', 'reject_selection(&marker, None)', /^online switch:/],
]) {
  counterexample(label, checkActivation, activation, runtime, 'switch_fenced', from, to, failure);
}

for (const [kind, name, check, inputs, failure] of [
  ['Switch', 'proxy_config_set_active', checkActivation, activation, /^activation IPC:/],
  ['Refresh', 'proxy_config_sync_subscription', checkRefresh, [command, proxy], /^refresh IPC:/],
]) {
  for (const [label, from, to] of [
    ['optional operation ID', 'operation_id: String', 'operation_id: Option<String>'],
    ['discarded ID', 'Some(operation_id)', 'None'],
    ['wrong kind', 'Kind::' + kind, kind === 'Switch' ? 'Kind::Refresh' : 'Kind::Switch'],
    ['untracked dispatch', 'guard.as_ref(), op.as_ref()', 'guard.as_ref(), None'],
    ['untracked finish', 'finish_operation(state.inner(), op.as_ref()', 'finish_operation(state.inner(), None'],
  ]) {
    counterexample(kind + ': ' + label, check, inputs, command, name, from, to, failure);
  }
}
counterexample('refresh dropping guard', checkRefresh, [command, proxy], command, 'proxy_config_sync_subscription',
  'guard.as_ref()', 'None', /^refresh IPC:/);
counterexample('refresh consuming another lease', checkRefresh, [command, proxy], proxy, 'sync_tracked',
  'route(hop),)?.take(&lease)', 'route(hop),)?.take(&other)', /^refresh lease:/);
counterexample('import dropping generation', checkImport, imports, command, 'proxy_config_import',
  'input.input, generation', 'input.input, 0', /^import IPC:/);
counterexample('import bypassing material', checkImport, imports, proxy, 'import_guarded',
  'material::import_with_options', 'material::import', /^import material:/);
counterexample('unchecked import', checkImport, imports, proxy, 'create_guarded',
  'compose::validate_kernel_candidate(&bundle)?;', '', /^validate before save:/);
counterexample('import bypassing file lease', checkImport, imports, imports[2], 'import_for_platform',
  'files::read(&lease,', 'files::read(&other,', /^file capability:/);

for (const [label, source, name, from, to, failure] of [
  ['untracked selection', proxy, 'set_active_tracked', 'guard, operation).await', 'guard, None).await', /^set_active_tracked:/],
  ['untracked switch', proxy, 'select_locked', 'generation, operation).await', 'generation, None).await', /^select_locked:/],
  ['stale generation', runtime, 'switch_fenced', 'generation != app.selection_generation', 'false', /^switch admission:/],
  ['missing online preflight', runtime, 'switch_fenced', 'preflight()?; state.db()', 'state.db()', /^online switch:/],
  ['missing offline preflight', runtime, 'switch_fenced', 'preflight()?; commit(None)?;', 'commit(None)?;', /^offline switch:/],
  ['missing confirmed callback', runtime, 'switch_fenced', '|| commit(Some(&marker))', '|| Ok(())', /^online switch:/],
  ['missing prior revision', db, 'check', 'Some(row.revision) != self.prior_revision', 'false', /^prior fence:/],
  ['unfenced intent', db, 'begin_selection_fenced', 'Some(fence)', 'None', /^begin fence:/],
  ['unfenced commit', db, 'commit_selection_fenced', 'fence.check(&tx, &self.dir, &app)?;', '', /^selection fence:/],
  ['unchecked marker', db, 'commit_selection_fenced', 'm.target_revision != revision', 'false', /^selection fence:/],
  ['unchecked target revision', db, 'commit_selection_fenced', 'cfg.revision != revision', 'false', /^selection fence:/],
  ['missing committed receipt', db, 'commit_selection_fenced', 'write_receipt_tx(&tx, &self.dir, operation, Status::Committed)?;', '', /^commit_selection_fenced:/],
]) {
  counterexample(label, checkActivation, activation, source, name, from, to, failure);
}

const [app, tool, probe, , probeStore] = jobs;
counterexample('missing tool recovery', checkJobs, jobs, app, 'restore_deferred_runtime_jobs',
  'app_state.tool_runtime().ensure_restored(app_state.capabilities())', 'Ok(())', /^deferred jobs:/);
counterexample('probe recovery through capabilities alone', checkJobs, jobs, app, 'restore_deferred_runtime_jobs',
  'ensure_restored(app_state)', 'ensure_restored(app_state.capabilities())', /^deferred jobs:/);
counterexample('probe loading via manager', checkJobs, jobs, probe, 'ensure_restored',
  'probe_job_store::load(state)', 'probe_job_store::load(manager)', /^probe restore:/);
counterexample('tool losing the restored revision', checkJobs, jobs, tool, 'ensure_restored',
  'self.restore(jobs, revision,', 'self.restore(jobs, None,', /^tool restore:/);
counterexample('probe reading under another lease', checkJobs, jobs, probeStore, 'load',
  'lease(state.capabilities())', 'lease(other.capabilities())', /^probe read:/);
counterexample('probe writing to another database', checkJobs, jobs, probeStore, 'save',
  'state.db()', 'other.db()', /^probe write:/);
counterexample('tool skipping the actual save', checkJobs, jobs, tool, "persist_with<'a>",
  'crate::services::tool_job_store::save(manager, &snapshots, &mut revision)', 'Ok(())', /^tool save:/);

test('persistent logs and exports sanitize data and use managed operations', () => {
  assert.match(read('src-tauri/src/services/logs.rs'), /redaction::(?:text|sensitive)/);
  assert.match(read('src-tauri/src/commands/debug.rs'), /native_operation::execute_async/);
  assert.match(read('src-tauri/src/commands/logs.rs'), /native_operation::execute_async/);
});
