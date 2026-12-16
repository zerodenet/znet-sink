// Pipe cargo test --lib active_event_tests -- --nocapture here (with pipefail).
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createInterface } from 'node:readline';
import ts from 'typescript';

const source = new URL('../src/lib/services/configuration-catalog-events.ts', import.meta.url);
const { outputText } = ts.transpileModule(readFileSync(source, 'utf8'), {
  compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
});
const effects = [];
const listeners = new Map();
const ports = {
  '@tauri-apps/api/event': {
    async listen(event, handler) {
      listeners.set(event, handler);
      return () => listeners.delete(event);
    },
  },
  './proxy-config-signal.svelte': { proxyConfigSignal: { markChanged: active => effects.push(['proxy', active]) } },
  './rule-set-signal.svelte': { ruleSetSignal: { markChanged: () => effects.push(['rules']) } },
};
const bridge = {};
new Function('require', 'exports', outputText)(name => ports[name], bridge);
const unlisten = await bridge.listenConfigurationSources();
const seen = new Set();
let count = 0;
for await (const line of createInterface({ input: process.stdin })) {
  const prefix = 'active-bridge:';
  // libtest may prefix a trace with another test's progress on the same line.
  const start = line.indexOf(prefix);
  if (start < 0) continue;
  const { name, events, expected } = JSON.parse(line.slice(start + prefix.length));
  effects.length = 0;
  for (const [event, payload] of events) {
    await listeners.get(event)?.({ event, payload });
  }
  assert.deepEqual(effects, expected ? [['proxy', true], ['rules']] : [], name);
  seen.add(name);
  count++;
}
unlisten();
for (const name of ['online', 'offline', 'clear', 'Failed', 'Unknown', 'InProgress', 'offline instance']) {
  assert.ok(seen.has(name), 'missing host trace: ' + name);
}
console.log('Active event bridge cases passed:', count);
