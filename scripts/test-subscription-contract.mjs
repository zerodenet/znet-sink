import fs from 'node:fs';
import assert from 'node:assert/strict';

const parser = fs.readFileSync('src-tauri/src/services/subscription_parser.rs', 'utf8');
const proxyConfigService = fs.readFileSync('src-tauri/src/services/proxy_config.rs', 'utf8');
const editor = fs.readFileSync('src/lib/components/configuration/SubscriptionEditor.svelte', 'utf8');
const sourceCard = fs.readFileSync('src/lib/components/configuration/ConfigurationSource.svelte', 'utf8');

assert.match(parser, /plaintext Zero JSON subscriptions are not supported/);
assert.match(parser, /SubscriptionFormat::ZeroBase64Json => parse_base64_json\(trimmed\)\?/);
assert.match(proxyConfigService, /const DEFAULT_USER_AGENT: &str/);
assert.match(proxyConfigService, /\.unwrap_or\(DEFAULT_USER_AGENT\)/);

assert.match(editor, /\{ value: 'auto', label: '自动检测' \}/);
assert.match(editor, /\{ value: 'zero-base64-json', label: 'Zero' \}/);
assert.match(editor, /\{ value: 'clash-yaml', label: 'Clash' \}/);
assert.doesNotMatch(editor, /value: 'zero-json'/);
assert.doesNotMatch(editor, /DraggableModal/);
assert.match(editor, /\$lib\/components\/ui\/dialog/);
assert.match(editor, /填写后完全覆盖默认 User-Agent/);
assert.match(editor, /<Dialog\.Body class="grid gap-\[15px\]">/);

assert.match(sourceCard, /subscriptionUsage\(sub\)/);
assert.doesNotMatch(sourceCard, /sub\.(?:uploadBytes|downloadBytes) \?\? 0/);

console.log('subscription contract checks passed');
