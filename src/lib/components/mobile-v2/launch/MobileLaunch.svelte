<script module lang="ts">
  const INK_TIMING_SCALE = 1.2;
  const COMPLETED_GREETING_HOLD_MS = 300;
  const MAX_COVER_MS = 1500;
  let launchClaimed = false;
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  // 128px derivative of the existing Android launcher mark, not a new logo.
  import launchLogo from './znet-launch-mark.png';

  let { pending, failed }: { pending: boolean; failed: boolean } = $props();
  let covering = $state(false);
  let reducedMotion = $state(false);
  let lastStrokeFinished = $state(false);
  let greetingShown = $state(false);
  let skipExit = false;

  onMount(() => {
    if (launchClaimed) return;
    launchClaimed = true;
    const motion = window.matchMedia('(prefers-reduced-motion: reduce)');
    reducedMotion = motion.matches;
    if (failed || document.hidden || (reducedMotion && !pending)) return;
    covering = true;
    const syncMotion = () => { reducedMotion = motion.matches; };
    motion.addEventListener('change', syncMotion);

    // Allow the shell to recover if the host or browser never settles.
    // This deadline does not complete startup or consume any navigation intent.
    const deadline = window.setTimeout(() => { covering = false; }, MAX_COVER_MS);
    return () => {
      window.clearTimeout(deadline);
      motion.removeEventListener('change', syncMotion);
    };
  });

  $effect(() => {
    if (!covering) return;
    if (failed || (!pending && (greetingShown || reducedMotion))) {
      covering = false;
    }
  });

  $effect(() => {
    if (!covering || !lastStrokeFinished || reducedMotion) return;
    const timer = window.setTimeout(() => { greetingShown = true; }, COMPLETED_GREETING_HOLD_MS);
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

  // Keep optical tracking separate from the original pen paths so spacing
  // doesn't change the letterforms or the timing of the pen lifts.
  type Stroke = [d: string, x: number, delay: number, duration: number, width?: number];
  const ink: Stroke[] = [
    ['M20 17C18 35 14 53 12 68', 0, 104, 38],
    ['M44 15C42 32 39 51 37 69', 0, 143, 38],
    ['M17 42C24 41 33 41 41 42', 0, 182, 24, 3.4],
    ['M51 53C59 54 71 53 72 46C73 41 68 37 63 38C55 39 50 48 50 56C49 66 57 71 66 67C69 66 71 64 73 62', 3, 210, 53],
    ['M91 17C89 29 85 50 84 60C83 66 86 69 91 67', 5, 266, 39],
    ['M107 16C106 28 101 50 100 61C99 67 102 70 107 67', 8, 308, 39],
    ['M139 44C136 39 132 37 127 39C120 41 116 49 116 58C116 66 120 71 128 69C137 67 142 59 142 50C142 43 138 39 133 39', 10, 350, 53],
    ['M153 66C153 72 151 76 147 79', 11, 408, 26, 3.5],
    ['M174 41C171 52 171 66 177 68C183 69 188 55 190 47C189 56 187 68 193 69C200 69 204 54 207 41', 20, 451, 53],
    ['M237 45C234 40 230 38 225 40C218 42 214 50 214 58C213 67 219 71 226 69C235 67 240 58 240 50C240 44 236 40 232 40', 22, 508, 49],
    ['M250 40C250 49 247 61 247 68C250 56 254 42 263 43', 24, 560, 40],
    ['M279 16C277 30 272 50 271 61C270 67 273 70 278 67', 26, 603, 39],
    ['M307 44C304 40 299 38 294 41C287 45 283 56 286 64C289 72 298 70 303 64C307 58 307 50 308 44C311 32 313 24 315 15', 29, 645, 55],
    ['M332 20C330 31 326 44 324 54', 32, 703, 30],
    ['M322 67l.2 -.3', 32, 736, 16, 4.7],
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
    <div class="m-launch-brand flex w-full -translate-y-4 flex-col items-center gap-7">
      <img class="m-launch-mark rounded-[14px] ring-1 ring-m-line" src={launchLogo} width="56" height="56" alt="ZNet Sink" fetchpriority="high" />
      <svg class="block h-auto w-[min(84vw,316px)] max-w-full" viewBox="4 8 367 77"
        role="img" aria-label="Hello, world!" lang="en" fill="none" stroke="currentColor"
        stroke-linecap="round" stroke-linejoin="round"
        onanimationend={(event) => {
          if (event.animationName === 'm-launch-write' && event.target === event.currentTarget.lastElementChild) {
            lastStrokeFinished = true;
          }
        }}>
        {#each ink as [d, x, delay, duration, width = 3.9] (d)}
          <path {d} transform={x ? `translate(${x} 0)` : undefined} pathLength="1" stroke-width={width} class="m-launch-ink" style:--ink-delay="{delay * INK_TIMING_SCALE}ms" style:--ink-duration="{duration * INK_TIMING_SCALE}ms" />
        {/each}
      </svg>
    </div>
    <p role="status" class="sr-only">正在加载配置…</p>
  </div>
{/if}
