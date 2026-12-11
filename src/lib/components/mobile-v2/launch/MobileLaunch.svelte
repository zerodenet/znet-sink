<script module lang="ts">
  const MAX_COVER_MS = 850;
  let launchClaimed = false;
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  // 128px derivative of the existing Android launcher mark, not a new logo.
  import launchLogo from './znet-launch-mark.png';

  let { pending, failed }: { pending: boolean; failed: boolean } = $props();
  let covering = $state(false);
  let skipExit = false;

  onMount(() => {
    if (launchClaimed) return;
    launchClaimed = true;
    if (!pending || failed || document.hidden) return;
    covering = true;
  });

  $effect(() => {
    if (!covering) return;
    if (!pending || failed) {
      covering = false;
      return;
    }

    // A visual deadline only. It neither completes startup nor changes the
    // shell's loading, error, navigation, or onboarding state.
    const timer = window.setTimeout(() => { covering = false; }, MAX_COVER_MS);
    return () => window.clearTimeout(timer);
  });

  function uncoverImmediately() {
    if (!covering) return;
    skipExit = true;
    covering = false;
  }

  function handoff(node: Element) {
    (node as HTMLElement).style.pointerEvents = 'none';
    if (skipExit || failed || window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      return { duration: 0 };
    }
    // Clear the mark and lettering behind an opaque, same-theme ground
    // before revealing any controls. The app already accepts input.
    node.classList.add('m-launch-leaving');
    return {
      duration: 145,
      css: (t: number) => `opacity: ${Math.min(1, (t / .56) ** 2)}`,
    };
  }

  // Original, unjoined hand lettering. Keep the counters open and preserve
  // pen order, including lifts between letters and punctuation.
  type Stroke = [d: string, delay: number, duration: number, width?: number];
  const ink: Stroke[] = [
    ['M20 17C18 35 14 53 12 68', 104, 38],
    ['M44 15C42 32 39 51 37 69', 143, 38],
    ['M17 42C24 41 33 41 41 42', 182, 24, 3.6],
    ['M51 53C59 54 71 53 72 46C73 41 68 37 63 38C55 39 50 48 50 56C49 66 57 71 66 67C69 66 71 64 73 62', 210, 53],
    ['M91 17C89 29 85 50 84 60C83 66 86 69 91 67', 266, 39],
    ['M107 16C106 28 101 50 100 61C99 67 102 70 107 67', 308, 39],
    ['M139 44C136 39 132 37 127 39C120 41 116 49 116 58C116 66 120 71 128 69C137 67 142 59 142 50C142 43 138 39 133 39', 350, 53],
    ['M153 66C153 72 151 76 147 79', 408, 26, 3.8],
    ['M174 41C171 52 171 66 177 68C183 69 188 55 190 47C189 56 187 68 193 69C200 69 204 54 207 41', 451, 53],
    ['M237 45C234 40 230 38 225 40C218 42 214 50 214 58C213 67 219 71 226 69C235 67 240 58 240 50C240 44 236 40 232 40', 508, 49],
    ['M250 40C250 49 247 61 247 68C250 56 254 42 263 43', 560, 40],
    ['M279 16C277 30 272 50 271 61C270 67 273 70 278 67', 603, 39],
    ['M307 44C304 40 299 38 294 41C287 45 283 56 286 64C289 72 298 70 303 64C307 58 307 50 308 44C311 32 313 24 315 15', 645, 55],
    ['M332 20C330 31 326 44 324 54', 703, 30],
    ['M322 67l.2 -.3', 736, 16, 5],
  ];
</script>

<svelte:window onfocusin={(event) => {
  // SvelteKit focuses the document body while completing initial navigation.
  // Only a real focus target in the app should bypass the launch layer.
  if (event.target !== document.body && event.target !== document.documentElement) uncoverImmediately();
}} />
<svelte:document onvisibilitychange={() => { if (document.hidden) uncoverImmediately(); }} />

{#if covering}
  <div
    data-mobile-launch
    class="fixed inset-0 z-[1400] grid place-items-center overflow-hidden bg-m-bg px-5 text-m-text"
    out:handoff
  >
    <div class="m-launch-brand flex w-full -translate-y-4 flex-col items-center gap-4">
      <img class="m-launch-mark rounded-[16px] ring-1 ring-m-line" src={launchLogo} width="64" height="64" alt="ZNet Sink" fetchpriority="high" />
      <svg class="block h-auto w-[min(80vw,304px)] max-w-full" viewBox="4 8 335 77"
        role="img" aria-label="Hello, world!" lang="en" fill="none" stroke="currentColor"
        stroke-linecap="round" stroke-linejoin="round">
        {#each ink as [d, delay, duration, width = 4.2] (d)}
          <path {d} pathLength="1" stroke-width={width} class="m-launch-ink" style:--ink-delay="{delay}ms" style:--ink-duration="{duration}ms" />
        {/each}
      </svg>
    </div>
    <p role="status" class="sr-only">正在加载配置…</p>
  </div>
{/if}
