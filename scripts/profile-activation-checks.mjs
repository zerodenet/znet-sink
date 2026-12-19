import assert from 'node:assert/strict';

// Match a rustfmt function through its same-indent closing brace. A call in
// another function (including a test) cannot satisfy an ownership check.
export function rustFn(source, name) {
  const match = source.match(new RegExp(`^( *)(?:pub(?:\\(crate\\))? )?(?:async )?fn ${name}\\([\\s\\S]*?^\\1}`, 'm'));
  assert.ok(match, `missing Rust function ${name}`);
  return match[0];
}

// Only compare code tokens from the owning rustfmt function. Keep feature
// names and the selection event, but not comments or diagnostic strings.
export function production(source, name, owner) {
  const code = source.replace(/\/\/[^\n]*|\/\*[\s\S]*?\*\/|r(#+)"[\s\S]*?"\1|"(?:\\.|[^"\\])*"/g, token => {
    if (token.startsWith('/')) return ' ';
    if (name === 'publish_selection' && /^"(proxy-configs:updated|active)"$/.test(token)) return token;
    return /^"tool-(dns|route|node-probe)"$/.test(token) ? token : '""';
  });
  const fn = rustFn(code, name);
  assert.equal(fn.indexOf(fn.trimStart()), owner ? 4 : 0, `${name}: expected production owner`);
  const before = code.slice(0, code.indexOf(fn));
  if (owner) {
    const enclosing = before.trimEnd().split('\n').findLast(line => /^\S/.test(line));
    assert.equal(enclosing, `impl ${owner} {`, `${name}: expected ${owner} method`);
  }
  assert.ok(!/#\[cfg\(test\)\]\s*(?:#\[[^\]]*\]\s*)*$/.test(before), `${name}: test-only owner`);
  assert.doesNotMatch(fn, /#\[cfg\(test\)\]|#\[test\]/, `${name}: keep test code outside the checked path`);
  return fn;
}

function tokens(code) {
  return ` ${code.match(/\w+|::|=>|\|\||!=|\S/g).join(' ')} `;
}

export function steps(owner, body, ...expected) {
  const code = tokens(body);
  let start = 0;
  for (const step of expected) {
    const needle = tokens(step);
    const at = code.indexOf(needle, start);
    assert.notEqual(at, -1, `${owner}: expected in order: ${step}`);
    start = at + needle.length - 1;
  }
}

// Only independent alternatives of the same conflict branch count. A term
// nested under recover_empty cannot protect normal selection.
function conflict(owner, body, ...required) {
  const predicate = tokens(body).match(/ if ([^;]+?) \{ return Err \( AppError :: conflict \(/)?.[1];
  assert.ok(predicate, owner + ': missing conflict branch');
  const terms = [''];
  let depth = 0;
  for (const token of predicate.split(' ')) {
    if (token === '||' && depth === 0) {
      terms.push('');
      continue;
    }
    if ('({['.includes(token)) depth++;
    if (')}]'.includes(token)) depth--;
    terms[terms.length - 1] += ' ' + token;
  }
  for (const term of required) {
    assert.ok(terms.includes(tokens(term).trimEnd()), owner + ': missing conflict for ' + term);
  }
}

function checkAdmission(proxy, db, runtime) {
  const guard = production(db, 'check_profile_guard');
  for (const read of ['let app = writable_app_tx(tx, dir)?;', 'let active = active_id_tx(tx, dir)?;',
    'crate::services::proxy_config::require_refresh_admitted(current)?;']) {
    steps('check_profile_guard', guard, read, 'if');
  }
  conflict('check_profile_guard', guard,
    'current.revision != guard.expected_revision', 'active != guard.expected_active_id',
    'guard.expected_url.as_ref().is_some_and(|url| current.subscription.as_ref().map(|s| &s.url) != Some(url))',
    'guard.expected_selection_generation.is_some_and(|expected| expected != app.selection_generation)',
    `(guard.recover_empty && (current.is_managed() || current.content.is_some() || active.as_ref() == Some(&current.id)
      || !current.subscription.as_ref().and_then(|s| s.last_error.as_deref()).is_some_and(|m| !m.trim().is_empty())))`);

  const admission = production(proxy, 'require_refresh_admitted');
  for (const predicate of ['|sub| sub.pending_apply.is_some()', 'unclassified_history']) {
    steps('require_refresh_admitted', admission,
      'if config.subscription.as_ref().is_some_and(' + predicate + ') { return Err(');
  }
  const history = production(proxy, 'unclassified_history');
  const unknown = 'sub.last_error_reason == Some(Reason::Unknown)';
  const missing = '(sub.last_error_reason.is_none() && sub.last_error.as_ref().is_some_and(|e| !e.trim().is_empty()))';
  assert.ok([`${unknown} || ${missing}`, `${missing} || ${unknown}`].some(condition =>
    tokens(history).endsWith(tokens(`{ ${condition} }`))), 'unclassified_history: reject unknown and unexplained errors');

  const admitted = production(runtime, 'admitted_runtime');
  for (const check of ['require_no_pending_activation(&app)?;',
    'if let Some(target) = active.as_ref() { crate::services::proxy_config::require_refresh_admitted(target)?; }',
    'state.db().check_runtime_snapshot(&app, active.as_ref())?;']) {
    steps('admitted_runtime', admitted, 'let (app, active) = state.snapshot_app_and_active()?;', check, 'Ok((app, active))');
  }
  const snapshot = production(db, 'check_runtime_snapshot', 'AppDatabase');
  steps('check_runtime_snapshot', snapshot, 'let current = writable_app_tx(&tx, &self.dir)?;', 'if');
  conflict('check_runtime_snapshot', snapshot,
    'current.selection_generation != app.selection_generation',
    'active_id_tx(&tx, &self.dir)? != app.active_proxy_config_id',
    'active.map(|p| &p.id) != app.active_proxy_config_id.as_ref()',
    'match active { Some(row) => load_proxy_config_by_id_tx(&tx, &self.dir, &row.id)?.is_none_or(|saved| saved.revision != row.revision), None => false, }');
}

function checkProfileCommit(db, state) {
  conflict('prior fence', production(db, 'check', "SelectionFence<'_>"),
    'app.selection_generation != self.generation', 'active_id_tx(tx, dir)?.as_deref() != self.prior',
    'match self.prior { Some(id) => load_proxy_config_by_id_tx(tx, dir, id)?.is_none_or(|row| Some(row.revision) != self.prior_revision), None => self.prior_revision.is_some(), }');
  steps('begin fence', production(db, 'begin_selection_fenced', 'AppDatabase'),
    'self.change_pending_activation(None, Some(next), Some(fence), None)');
  steps('begin fence', production(db, 'change_pending_activation', 'AppDatabase'),
    'expected.check(&tx, &self.dir, &app)?;', 'row.revision != marker.target_revision',
    'return Err(AppError::conflict(', 'app.pending_proxy_config_activation = next;');
  const commit = production(db, 'commit_selection_fenced', 'AppDatabase');
  steps('selection fence', commit, 'let tx = immediate_transaction(&mut conn, &self.dir)?;',
    'fence.check(&tx, &self.dir, &app)?;', 'let prior = fence.prior;',
    'app.active_proxy_config_id = active_id_tx(&tx, &self.dir)?;');
  conflict('selection fence', commit,
    'app.active_proxy_config_id.as_deref() != prior',
    'app.pending_proxy_config_activation.as_ref() != expected_pending',
    'expected_pending.is_some_and(|m| m.target_id != target || m.target_revision != revision)',
    'remove.is_some_and(|id| Some(id) != prior || id == target)',
    'load_proxy_config_by_id_tx(&tx, &self.dir, target)?.is_none_or(|cfg| cfg.revision != revision || cfg.content.is_none())');
  steps('commit_selection_fenced', commit, 'return Err(AppError::conflict(',
    'app.active_proxy_config_id = Some(target.to_owned());', 'app.pending_proxy_config_activation = None;',
    'write_app_config_tx(&tx, &self.dir, &app)?;',
    'write_receipt_tx(&tx, &self.dir, operation, Status::Committed)?;', 'commit_profiles(tx, &self.dir, ()) }');
  steps('database commit', production(db, 'commit_profiles<T>'),
    'let configs = load_proxy_configs_tx(&tx, dir)?;', 'let app = load_or_init_app_config_tx(&tx, dir, &configs)?;',
    'commit_and_restrict(tx, dir)?;', 'Ok(ProfileCommit { app, configs, value, })');
  const publish = production(state, 'commit_profiles<T>', 'AppState');
  for (const field of ['app', 'configs']) {
    steps('publish profiles', publish, 'let mut app = self.app_config.write()', 'let mut configs = self.proxy_configs.write()',
      'let saved = write(&self.db)?;', `*${field} = saved.${field};`, 'let active = app.active_proxy_config_id.as_ref()',
      `drop(${field});`, 'self.client_core_configuration_committed(active.as_ref());', 'Ok(saved.value)');
  }
}

export function checkActivation(command, proxy, runtime, db, state) {
  const ipc = production(command, 'proxy_config_set_active');
  const guarded = production(proxy, 'set_active_guarded');
  const tracked = production(proxy, 'set_active_tracked');
  const select = production(proxy, 'select_locked');
  for (const body of [ipc, guarded, tracked, select]) {
    assert.doesNotMatch(body, /subscription_authorized|require_pro_mode|ui_mode/,
      'activation must not require a subscription or a particular layout');
  }
  steps('activation IPC', ipc,
    "pub async fn proxy_config_set_active(app: AppHandle, state: State<'_, AppState>, id: Option<String>,",
    'guard: Option<ProfileOperationGuard>, operation_id: String,) -> AppResult<ApplyOutcome> {',
    'let op = state.db().begin_operation(Some(operation_id), Kind::Switch).map_err(operation_error)?;',
    'let result = proxy_config::set_active_tracked(state.inner(), id.clone(), guard.as_ref(), op.as_ref()).await;',
    'let outcome = proxy_config::finish_operation(state.inner(), op.as_ref(), result, |r| Some(r)).map_err(operation_error)?;',
    `publish_selection(&outcome, id.as_deref(), guard.as_ref().map(|g| g.expected_revision),
       |event, payload| { let _ = app.emit(event, payload); },
       || schedule_refresh(&app, RefreshScope::Full),);
     Ok(outcome) }`);
  assert.equal(ipc.match(/\bemit\s*\(/g)?.length, 1, 'activation IPC: no unconditional active event');
  const publication = production(command, 'publish_selection');
  steps('activation event', publication,
    'let matches_request = outcome.trigger == ApplyTrigger::SwitchConfig && outcome.profile_id.as_deref() == target',
    'let confirmed = match outcome.status { ApplyStatus::Succeeded => {',
    'target.is_some() && !instance.trim().is_empty()',
    '&& raw == revision.to_string() && expected_revision.is_none_or(|r| r == revision)',
    `ApplyStatus::NotSubmitted => { outcome.core_instance_id.is_none() && outcome.config_revision.is_none() }
     ApplyStatus::Failed | ApplyStatus::Unknown | ApplyStatus::InProgress => false,
     };
     if matches_request && confirmed { emit("proxy-configs:updated", "active"); }
     refresh(); }`);
  assert.equal(publication.match(/\bemit\s*\(/g)?.length, 1, 'activation event: only emit on confirmation');
  steps('set_active', production(proxy, 'set_active'), '{ set_active_guarded(state, id, None).await }');
  steps('set_active_guarded', guarded, '{ set_active_tracked(state, id, guard, None).await }');
  steps('set_active_tracked', tracked,
    '{ let _guard = state.runtime_apply_lock().lock().await;',
    'runtime_apply::require_no_pending_activation(&state.get_app_config()?).map_err(admission_error(operation))?;',
    'if let Some(target_id) = id { return select_locked(state, &target_id, guard, operation).await; }',
    'if guard.is_some() { return Err(');
  steps('select_locked', select,
    '{ let generation = guard.and_then(|g| g.expected_selection_generation).unwrap_or(state.get_app_config()?.selection_generation);',
    'let _flight = state.sync_registry().try_begin(target_id).ok_or_else(',
    ')?; let cfg = match guard { Some(g) => {',
    'if g.recover_empty || state.get_app_config()?.active_proxy_config_id != g.expected_active_id { return Err(',
    `} state.db().guarded_profile(target_id, g).map_err(admission_error(operation))? }
     None => state.get_proxy_config(target_id)?.ok_or_else(|| AppError::not_found("", target_id))?,`,
    '}; require_refresh_admitted(&cfg).map_err(admission_error(operation))?; require_routing_ready(&cfg).map_err(admission_error(operation))?; if cfg.content.is_none() { return Err(',
    '} runtime_apply::switch_locked(state, cfg, None, generation, operation).await }');
  steps('guarded_profile', production(db, 'guarded_profile', 'AppDatabase'),
    'let current = load_proxy_config_by_id_tx(&tx, &self.dir, id)?',
    'check_profile_guard(&tx, &self.dir, &current, guard)?; Ok(current) }');
  checkAdmission(proxy, db, runtime);
  steps('switch_locked', production(runtime, 'switch_locked'),
    '{ switch_fenced(state, target, remove, generation, operation, runtime_state(state),).await }');
  const switching = production(runtime, 'switch_fenced');
  steps('switch admission', switching, 'let (app, active) = admitted_runtime(state).map_err(admission_error(operation))?;',
    'let prior = app.active_proxy_config_id.clone();',
    'let fence = crate::services::app_database::SelectionFence { prior: prior.as_deref(), generation, prior_revision: active.as_ref().map(|p| p.revision), };',
    'if generation != app.selection_generation || remove.is_some_and(|(id, rev)| {',
    'Some(id) != fence.prior || Some(rev) != fence.prior_revision || id == target.id }) { return Err(AppError::conflict(',
    'let remove = remove.map(|(id, _)| id); let id = target.id.clone(); let revision = target.revision;',
    'match observed.await? {');
  steps('switch preflight', switching, 'let preflight = || {',
    'compose::build_runtime_config(&app, &target, state.db().data_dir(), None).and_then(|bundle| compose::validate_kernel_candidate(&bundle))',
    '})?; crate::services::proxy_config::require_refresh_admitted(&target).map_err(admission_error(operation)) };',
    'match observed.await? {');
  steps('switch commit', switching, 'let commit = |marker:',
    'state.commit_profiles(|db| { db.commit_selection_fenced(fence, &id, revision, remove, marker, operation) }) };',
    'match observed.await? {');
  checkProfileCommit(db, state);
  const running = switching
    .match(/match observed\.await\? \{\s*^( *)CoreProcessState::Running => \{[\s\S]*?^\1}/m);
  assert.ok(running, 'switch_fenced: missing running branch');
  steps('online switch', running[0],
    'target_id: id.clone(), target_revision: revision,',
    'preflight()?; state.db().begin_selection_fenced(fence, marker.clone()).map_err(admission_error(operation))?;',
    `let outcome = submit(state, ApplyTrigger::SwitchConfig, app, target, options, None,
       || commit(Some(&marker)),).await; match outcome {`,
    'Ok((mut outcome, _)) => { if outcome.status == ApplyStatus::Failed {',
    'state.db().reject_selection(&marker, operation).and_then(|_| state.sync_memory_from_db())',
    '.map_err(|_| pending_activation_error())?; } else if matches!(outcome.status, ApplyStatus::Unknown | ApplyStatus::InProgress) {',
    '} Ok(outcome) } Err(_) => Err(pending_activation_error()),');
  assert.equal(switching.match(/\breject_selection\s*\(/g)?.length, 1, 'online switch: reject only a definite failure');

  // Compare complete arms after Running, not fragments spanning different
  // states. production() has already stripped comments and diagnostics.
  const rest = switching.slice(running.index + running[0].length);
  const offline = rest.match(/^( *)CoreProcessState::NotStarted \| CoreProcessState::Exited => \{[\s\S]*?^\1}/m);
  assert.ok(offline, 'offline switch: only NotStarted and Exited may commit');
  const rejected = rest.slice(0, offline.index).trim();
  assert.ok(rejected, 'switch rejection: missing rejection arms');
  assert.equal(tokens(rejected), tokens(`
    CoreProcessState::Starting if operation.is_some() || remove.is_some() => Err(AppError::conflict("", "", ""),),
    CoreProcessState::Starting => Err(AppError::internal("")),
    CoreProcessState::Failed => Err(AppError::conflict("", "", "",)),`), 'switch rejection: refuse starting and failed');
  assert.equal(tokens(offline[0]), tokens(`
    CoreProcessState::NotStarted | CoreProcessState::Exited => {
      preflight()?;
      commit(None)?;
      if let Some(old) = remove { state.sync_registry().cancel(old); }
      Ok(ApplyOutcome::not_submitted(ApplyTrigger::SwitchConfig, Some(id), "",))
    }`), 'offline switch: preflight, save selection and return not-submitted');
  assert.match(rest.slice(offline.index + offline[0].length), /^\s*}\s*}\s*$/, 'offline switch: unexpected extra arm');
  assert.equal(switching.match(/\bcommit\s*\(/g)?.length, 2, 'switch_fenced: no premature commit');
  assert.equal(switching.match(/\bsubmit\s*\(/g)?.length, 1, 'switch_fenced: submit only once, online');
}

export const readActivation = host => ['commands/proxy_config.rs', 'services/proxy_config.rs',
  'configuration/runtime_apply.rs', 'services/app_database.rs', 'state/app_state.rs'].map(host);
