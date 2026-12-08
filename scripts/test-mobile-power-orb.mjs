import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { compile } from 'svelte/compiler';

const POWER_ORB_PATH = 'src/lib/components/mobile-v2/shared/PowerOrb.svelte';
const HOME_VIEW_PATH = 'src/lib/components/mobile-v2/home/HomeView.svelte';
const APP_CSS_PATH = 'src/app.css';

const powerOrbSrc = readFileSync(POWER_ORB_PATH, 'utf8');
const homeViewSrc = readFileSync(HOME_VIEW_PATH, 'utf8');
const appCssSrc = readFileSync(APP_CSS_PATH, 'utf8');

test('PowerOrb compiles cleanly with zero Svelte warnings and respects Mobile v2 no-<style> rule', () => {
	const result = compile(powerOrbSrc, { filename: POWER_ORB_PATH, generate: 'client' });
	assert.equal(
		result.warnings.length,
		0,
		`expected 0 Svelte compiler warnings, got: ${result.warnings.map((w) => `${w.code}: ${w.message}`).join('; ')}`,
	);
	assert.doesNotMatch(powerOrbSrc, /<style\b/, 'mobile-v2 components must keep CSS keyframes in src/app.css');
	assert.doesNotMatch(powerOrbSrc, /backdrop-filter|backdrop-blur/, 'PowerOrb must not use backdrop blur filters');
});

test('PowerOrb always keeps the Power icon and never swaps to a checkmark on connect', () => {
	assert.doesNotMatch(powerOrbSrc, /\bCheck\b/, 'PowerOrb must not import or render Check icon');
	assert.doesNotMatch(powerOrbSrc, /bloomCheck/, 'PowerOrb must not contain bloomCheck state');
	assert.doesNotMatch(powerOrbSrc, /BLOOM_CHECK_MS/, 'PowerOrb must not contain BLOOM_CHECK_MS timer');
	assert.match(powerOrbSrc, /import\s+\{\s*Power\s*\}\s+from\s+'@lucide\/svelte'/);
	assert.match(powerOrbSrc, /<Power[\s\S]*?size=\{40\}/);
	// Preserve circular tactile glass power button geometry
	assert.match(powerOrbSrc, /<button[\s\S]*?data-slot="surface-button"[\s\S]*?size-\[100px\][\s\S]*?rounded-full/);
});

test('PowerOrb runs lively outward network pulse only when connected and stays still when disconnected', () => {
	assert.match(powerOrbSrc, /const isConnected = \$derived\(visualPhase === 'connected'\);/);
	assert.match(powerOrbSrc, /data-power-pulse=\{isConnected \? 'active' : 'idle'\}/);

	// Outward signal waves & active collar must be gated behind {#if isConnected}
	const connectedBlock = powerOrbSrc.match(/\{#if isConnected\}([\s\S]*?)\{\/if\}/);
	assert.ok(connectedBlock, 'PowerOrb must gate outward pulse waves behind {#if isConnected}');
	assert.match(connectedBlock[1], /data-power-wave="primary"/);
	assert.match(connectedBlock[1], /data-power-wave="secondary"/);
	assert.match(connectedBlock[1], /data-power-wave="echo"/);
	assert.match(connectedBlock[1], /data-power-collar="active"/);

	// Concentric rings and mist bind is-connected only when connected
	assert.equal(
		(powerOrbSrc.match(/class:is-connected=\{isConnected\}/g) ?? []).length,
		4,
		'mist and 3 concentric rings must toggle is-connected exclusively from isConnected',
	);

	// Staggered outward relay delays (inner -> mid -> outer) and staggered wave launches in app.css
	assert.match(appCssSrc, /\.m-power-ring-inner\.is-connected[\s\S]*?animation-delay:\s*80ms;/);
	assert.match(appCssSrc, /\.m-power-ring-mid\.is-connected[\s\S]*?animation-delay:\s*240ms;/);
	assert.match(appCssSrc, /\.m-power-ring-outer\.is-connected[\s\S]*?animation-delay:\s*400ms;/);
	assert.match(appCssSrc, /m-power-wave-primary[\s\S]*?0ms infinite backwards;/);
	assert.match(appCssSrc, /m-power-wave-secondary[\s\S]*?440ms infinite backwards;/);
	assert.match(appCssSrc, /m-power-wave-tertiary[\s\S]*?1020ms infinite backwards;/);

	// All 5 themes & 3 proxy mode palettes remain intact
	for (const token of [
		'CONNECTED_PALETTES',
		'DARK_CONNECTED',
		'OFF_PALETTE',
		'DARK_OFF',
		'ORANGE_OFF',
		'PINK_OFF',
		'LAVENDER_OFF',
		'mobileTheme.resolved',
	]) {
		assert.ok(powerOrbSrc.includes(token), `expected theme palette token ${token}`);
	}
});

test('PowerOrb respects prefers-reduced-motion and does not leak pulse animations to System Proxy or TUN switches', () => {
	const reducedMotionIdx = appCssSrc.indexOf('@media (prefers-reduced-motion: reduce)');
	assert.ok(reducedMotionIdx > 0, 'app.css must define @media (prefers-reduced-motion: reduce)');
	const reducedBlock = appCssSrc.slice(reducedMotionIdx, reducedMotionIdx + 1200);
	assert.match(reducedBlock, /\.m-power-wave[\s\S]*?animation:\s*none\s*!important;/);
	assert.match(reducedBlock, /\.m-power-wave,\s*\.m-power-launch-wave,\s*\.m-power-dot-beacon\s*\{\s*display:\s*none;\s*\}/);

	// HomeView System Proxy & TUN switches stay untouched without power pulse classes
	assert.doesNotMatch(homeViewSrc, /m-power-wave|m-power-ring|m-power-collar|m-power-dot-beacon/);
});

test('PowerOrb preserves original connecting phase animation and ring opacities without extra connecting keyframes', () => {
	assert.doesNotMatch(powerOrbSrc, /class:is-connecting/, 'PowerOrb must not add custom is-connecting classes');
	assert.doesNotMatch(appCssSrc, /m-power-connecting-mist/, 'app.css must not replace connecting animate-pulse with m-power-connecting-mist');
	assert.doesNotMatch(appCssSrc, /\.m-power-(?:mist|ring-(?:inner|mid|outer))\.is-connecting/, 'app.css must not override connecting mist/ring opacity or animation');

	// Baseline connecting phase mist & 3 concentric rings preserved with concentric baseline positioning
	assert.match(powerOrbSrc, /isSpinning\s*\?\s*'scale-105 animate-pulse motion-reduce:animate-none'\s*:\s*'scale-100'/);
	assert.match(powerOrbSrc, /isSpinning\s*\?\s*'scale-\[1\.03\] opacity-90'\s*:\s*'scale-100'/);
	assert.match(powerOrbSrc, /isSpinning\s*\?\s*'scale-\[1\.025\] opacity-95'\s*:\s*'scale-100'/);
	assert.match(powerOrbSrc, /isSpinning\s*\?\s*'scale-\[1\.02\]'\s*:\s*'scale-100'/);
	assert.match(powerOrbSrc, /const orbRings = \$derived\(isSpinning \? palette\.connectingRings : palette\.rings\);/);
	assert.match(powerOrbSrc, /const orbMist = \$derived\(isSpinning \? palette\.connectingMist : palette\.mist\);/);

	// Mist and 3 rings must use baseline Tailwind translate centering (not .m-power-layer transform) so scale-* stays concentric
	const mistRingBlock = powerOrbSrc.slice(
		powerOrbSrc.indexOf('<!-- 190px 3-stop diffuse mist'),
		powerOrbSrc.indexOf('<!-- Connected lively outward network signal waves'),
	);
	assert.doesNotMatch(
		mistRingBlock,
		/\bm-power-layer\b/,
		'mist and 3 concentric rings must not combine .m-power-layer transform with Tailwind scale-*',
	);
	assert.equal(
		(mistRingBlock.match(/absolute top-1\/2 left-1\/2[\s\S]*?-translate-x-1\/2 -translate-y-1\/2/g) ?? []).length,
		4,
		'mist and 3 concentric rings must keep baseline absolute top-1/2 left-1/2 -translate-x-1/2 -translate-y-1/2 centering',
	);

	// Connected pulse keyframes for mist and rings must scale only (translate is already applied by Tailwind classes)
	const mistKeyframes = appCssSrc.match(/@keyframes m-power-mist-pulse \{[\s\S]*?\n\}/);
	const ringKeyframes = appCssSrc.match(/@keyframes m-power-ring-relay \{[\s\S]*?\n\}/);
	assert.ok(mistKeyframes && ringKeyframes, 'connected mist and ring pulse keyframes must remain present');
	assert.doesNotMatch(mistKeyframes[0], /translate\(-50%,\s*-50%\)/, 'm-power-mist-pulse must not double-translate');
	assert.doesNotMatch(ringKeyframes[0], /translate\(-50%,\s*-50%\)/, 'm-power-ring-relay must not double-translate');
});
