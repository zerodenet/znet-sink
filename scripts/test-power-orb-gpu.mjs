import assert from 'node:assert/strict';
import { mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium } from '@playwright/test';
import { createServer } from 'vite';

// Local Vite fixture: render the shipping component and CSS, without invoking a native host.
const root = fileURLToPath(new URL('../', import.meta.url));
const [mode, destination] = process.argv.slice(2);
const calmPreview = process.env.POWER_ORB_CALM_PREVIEW;
assert(!mode || (['before', 'after'].includes(mode) && destination),
  'Usage: node scripts/test-power-orb-gpu.mjs [before|after output-directory]');
const viewport = { width: 390, height: 844 };
const phases = ['disconnected', 'connecting', 'connected'];
const fixture = '/__power-orb-gpu.html';
const entry = '/__power-orb-gpu.js';
const cacheDir = await mkdtemp(resolve(tmpdir(), 'power-orb-vite-'));
const server = await createServer({
  configFile: resolve(root, 'tests/ui-controls/vite.config.ts'),
  cacheDir,
  optimizeDeps: { include: ['svelte', 'svelte/store', '@lucide/svelte'] },
  server: { port: 0, hmr: false },
  plugins: [{
    name: 'power-orb-gpu-fixture',
    enforce: 'pre',
    configureServer(server) {
      server.middlewares.use(async (req, res, next) => {
        if (req.url?.split('?')[0] !== fixture) return next();
        const query = new URL(req.url, 'http://localhost').searchParams;
        const html = await server.transformIndexHtml(fixture, query.has('preview') ? `<!doctype html>
          <meta charset="utf-8">
          <meta name="viewport" content="width=device-width, initial-scale=1">
          <style>
            body { margin: 0; display: flex; background: #e8edf2; font: 500 12px system-ui; }
            article { flex: 1; position: relative; padding-top: 22px; background: #efeff4; color: #536274; }
            article + article { border-left: 1px solid #e8edf2; background: #0a0a0c; color: #aeb6c2; }
            header { position: absolute; inset: 16px 0 auto; text-align: center; letter-spacing: .08em; }
            iframe { width: 100%; height: 238px; border: 0; display: block; }
          </style>
          <article><header>浅色 · 稳态</header><iframe title="浅色" src="${fixture}?phase=connected&amp;theme=light&amp;compact"></iframe></article>
          <article><header>深色 · 稳态</header><iframe title="深色" src="${fixture}?phase=connected&amp;theme=dark&amp;compact"></iframe></article>` : `<!doctype html>
          <meta charset="utf-8">
          <meta name="viewport" content="width=device-width, initial-scale=1">
          <script>
            const theme = new URLSearchParams(location.search).get('theme') ?? 'light';
            localStorage.setItem('zero.mobile.theme', theme);
            document.documentElement.dataset.mobileTheme = theme;
          </script>
          <link rel="stylesheet" href="/styles.css">
          <main id="orb" class="bg-m-bg ${query.has('compact') ? 'pt-7' : 'pt-24'} min-h-screen"></main>
          <script type="module" src="${entry}"></script>`);
        res.setHeader('Content-Type', 'text/html; charset=utf-8');
        res.end(html);
      });
    },
    resolveId(id) { if (id === entry) return `\0${entry}`; },
    load(id) {
      const baseline = process.env.POWER_ORB_PRE_EDIT_SOURCE;
      if (mode === 'before' && baseline) {
        if (id === resolve(root, 'src/lib/components/mobile-v2/shared/PowerOrb.svelte')) return readFile(resolve(baseline, 'PowerOrb.svelte'), 'utf8');
        if (id.split('?')[0] === resolve(root, 'tests/ui-controls/styles.css')) return readFile(resolve(baseline, 'app.css'), 'utf8')
          .then((css) => css.replace('./lib/components/ui/controls.css', '../../src/lib/components/ui/controls.css')
            + '\n@source "../../src";\n@source "./";');
      }
      if (id !== `\0${entry}`) return;
      return `import { mount } from 'svelte';
        import { fromStore, writable } from 'svelte/store';
        import PowerOrb from '$lib/components/mobile-v2/shared/PowerOrb.svelte';
        const query = new URLSearchParams(location.search);
        const state = writable(query.get('phase') ?? 'disconnected');
        const reactive = fromStore(state);
        window.setOrbPhase = state.set;
        mount(PowerOrb, { target: document.querySelector('#orb'),
          props: { get state() { return reactive.current; }, mode: 'rule', uptimeSeconds: 3726, onToggle() {} } });`;
    },
  }],
});

let browser;
try {
  await server.listen();
  const origin = `http://127.0.0.1:${server.httpServer.address().port}`;
  browser = await chromium.launch({ executablePath: process.env.PLAYWRIGHT_CHROMIUM_EXECUTABLE });
  const page = await browser.newPage({ viewport, deviceScaleFactor: 2 });
  const errors = [];
  page.on('pageerror', (error) => errors.push(error.message));
  const failedResponses = [];
  page.on('response', (response) => {
    if (response.status() >= 400) failedResponses.push(`${response.status()} ${response.url()}`);
  });
  const open = async (phase, theme) => {
    await page.goto(`${origin}${fixture}?phase=${phase}&theme=${theme}`);
    await page.locator(`[data-power-phase="${phase}"]`).waitFor({ timeout: 10000 }).catch((error) => {
      throw new Error([...errors, ...failedResponses].join('\n') || 'PowerOrb fixture did not mount', { cause: error });
    });
  };

  if (mode) {
    const path = resolve(destination, mode);
    await mkdir(path, { recursive: true });
    const results = {};
    for (const theme of ['light', 'dark']) {
      for (const phase of phases) {
        const key = `${theme}-${phase}`;
        await open(phase, theme);
        const cdp = await page.context().newCDPSession(page);
        await cdp.send('DOM.enable');
        let layers = [];
        cdp.on('LayerTree.layerTreeDidChange', (event) => { layers = event.layers ?? []; });
        await cdp.send('LayerTree.enable');
        await page.evaluate(() => document.fonts.ready);
        const motion = await page.evaluate(() => {
          return document.getAnimations().filter((animation) => animation instanceof CSSAnimation)
            .map((animation) => ({
              name: animation.animationName,
              duration: animation.effect.getTiming().duration,
              target: animation.effect.target.getAttribute('class'),
              delay: animation.effect.getTiming().delay,
              properties: [...new Set(animation.effect.getKeyframes().flatMap(Object.keys))]
                .filter((key) => !['offset', 'easing', 'composite', 'computedOffset'].includes(key)),
            }));
        });
        // Headless may defer a compositor frame until a capture requests one.
        await page.screenshot();
        await page.evaluate(() => new Promise((done) => setTimeout(done, 500)));
        const composited = [];
        for (const layer of layers.filter(({ drawsContent }) => drawsContent)) {
          const description = layer.backendNodeId
            ? (await cdp.send('DOM.describeNode', { backendNodeId: layer.backendNodeId })).node
            : {};
          const reasons = await cdp.send('LayerTree.compositingReasons', { layerId: layer.layerId });
          const classIndex = description.attributes?.indexOf('class') ?? -1;
          composited.push({
            node: description.nodeName,
            class: classIndex < 0 ? null : description.attributes[classIndex + 1],
            width: layer.width, height: layer.height, reasons: reasons.compositingReasonIds,
          });
        }
        // Freeze the same timeline instant, including all original CSS delays.
        await page.evaluate(() => {
          for (const animation of document.getAnimations()) {
            animation.pause();
            animation.currentTime = 1234;
          }
        });
        await page.screenshot({ path: resolve(path, `${key}.png`) });
        results[key] = { motion, composited };
        if (phase === 'connecting' && theme === 'dark' && process.env.POWER_ORB_VIDEO_FRAMES) {
          const frames = resolve(path, 'motion-frames');
          await mkdir(frames, { recursive: true });
          for (let i = 0; i < 150; i += 1) {
            await page.evaluate((ms) => {
              for (const animation of document.getAnimations()) animation.currentTime = ms;
            }, i * 1000 / 30);
            await page.screenshot({
              path: resolve(frames, `${String(i).padStart(3, '0')}.png`),
              clip: { x: 75, y: 0, width: 240, height: 220 },
            });
          }
        }
        await cdp.detach();
      }
    }
    await writeFile(resolve(path, 'animation-layers.json'), JSON.stringify(results, null, 2) + '\n');
    console.log(`PowerOrb ${mode}: six ${viewport.width}×${viewport.height} screenshots at DPR 2: ${path}`);
  }

  if (mode !== 'before') {
    const edges = '.m-power-liquid-edge';
    const waitForEdges = (count) => page.waitForFunction(
      ({ edges, count }) => document.querySelectorAll(edges).length === count, { edges, count },
    );
    const setPhase = (phase) => page.evaluate((phase) => window.setOrbPhase(phase), phase);
    const activeAnimations = () => page.evaluate(() => document.getAnimations()
      .filter((animation) => animation.playState === 'running' || animation.pending).length);
    const infiniteAnimations = () => page.evaluate(() => document.getAnimations()
      .filter((animation) => animation.effect?.getTiming().iterations === Infinity)
      .map((animation) => animation.animationName));
    const assertSteady = async (phase) => {
      await page.locator(`[data-power-phase="${phase}"][data-power-pulse="idle"]`).waitFor();
      // The glyph can finish its delayed color fade after the liquid is drained.
      await page.waitForFunction(() => document.getAnimations().every((animation) =>
        !(animation instanceof CSSTransition) || animation.playState === 'finished'));
      assert.equal(await activeAnimations(), 0, `${phase}: active animations`);
      assert.deepEqual(await infiniteAnimations(), [], `${phase}: infinite animations`);
      assert.equal(await page.locator('[data-power-wave]').count(), 0);
    };
    await open('disconnected', 'light');
    assert.equal(await page.locator(edges).count(), 0);
    await assertSteady('disconnected');
    await setPhase('connecting');
    await waitForEdges(2);
    const drifts = await page.locator(edges).evaluateAll((edges) => edges.map((edge) => {
      const [animation] = edge.getAnimations();
      const { duration, delay } = animation.effect.getTiming();
      const frames = animation.effect.getKeyframes();
      const style = getComputedStyle(edge);
      return [animation.animationName, duration, delay, style.animationTimingFunction,
        frames[0].transform, frames[1].transform, style.width, style.willChange];
    }));
    assert.deepEqual(drifts, [
      ['m-power-liquid-drift-back', 5000, -1700, 'linear', 'translate3d(0px, 0px, 0px)', 'translate3d(-72px, 0px, 0px)', '172px', 'transform'],
      ['m-power-liquid-drift-front', 4200, 0, 'linear', 'translate3d(0px, 0px, 0px)', 'translate3d(100px, 0px, 0px)', '200px', 'transform'],
    ]);
    await setPhase('connected');
    await page.locator('[data-power-phase="connected"]').waitFor();
    await waitForEdges(2);
    const pulse = page.locator('[data-power-wave="celebration"]');
    assert.deepEqual(await pulse.evaluate((el) => {
      const [animation] = el.getAnimations();
      const { iterations, fill } = animation.effect.getTiming();
      const style = getComputedStyle(el);
      return [iterations, fill, style.boxShadow, style.willChange,
        [...new Set(animation.effect.getKeyframes().flatMap(Object.keys))].sort()];
    }), [2, 'forwards', 'none', 'auto',
      ['composite', 'computedOffset', 'easing', 'offset', 'opacity', 'transform']]);
    assert.deepEqual(await infiniteAnimations(), [], 'connecting loops stop at connected entry');
    await pulse.waitFor({ state: 'detached' });
    await waitForEdges(0);
    await assertSteady('connected');
    assert.equal(await page.locator('[data-power-collar="static"]').count(), 1);
    await setPhase('disconnected');
    await waitForEdges(2);
    // Interrupt the drain mid-flight, exercising transitioncancel + transitionrun.
    await setPhase('connected');
    await page.waitForFunction(() => {
      const rise = document.querySelector('.m-power-liquid-rise');
      return rise.getBoundingClientRect().height === 115 && !rise.getAnimations().length;
    });
    await waitForEdges(0);
    await setPhase('disconnected');
    await waitForEdges(2);
    await waitForEdges(0);
    await assertSteady('disconnected');
    assert.equal(await page.locator('.m-power-liquid-rise').evaluate((el) => el.offsetHeight), 0);

    for (const theme of ['light', 'dark', 'orange', 'pink', 'lavender', 'mint', 'peach']) {
      await open('connected', theme);
      await assertSteady('connected');
    }
    await page.emulateMedia({ reducedMotion: 'reduce' });
    await open('connecting', 'dark');
    await waitForEdges(2);
    for (const edge of await page.locator(edges).all()) {
      assert.deepEqual(await edge.evaluate((el) => [el.getAnimations().length, getComputedStyle(el).willChange]), [0, 'auto']);
    }
    await setPhase('connected');
    await page.locator('[data-power-phase="connected"]').waitFor();
    await waitForEdges(0);
    await assertSteady('connected');
    if (calmPreview) {
      await page.emulateMedia({ reducedMotion: 'no-preference' });
      await page.setViewportSize({ width: 640, height: 260 });
      await page.goto(`${origin}${fixture}?preview=calm`);
      for (const theme of ['light', 'dark']) {
        const frame = page.frameLocator(`iframe[src*="theme=${theme}"]`);
        await frame.locator('[data-power-phase="connected"][data-power-pulse="idle"]').waitFor();
        await frame.locator('body').evaluate(() => document.fonts.ready);
      }
      await page.screenshot({ path: resolve(calmPreview) });
    }
    console.log('PowerOrb GPU regression: 2 finite pulses, 0 steady animations, 7 themes, rise/drain/reversal, and reduced motion passed');
  }

  assert.deepEqual(errors, []);
} finally {
  await browser?.close();
  await server.close();
  await rm(cacheDir, { recursive: true, force: true });
}
