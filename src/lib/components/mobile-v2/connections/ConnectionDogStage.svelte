<script lang="ts">
	import { onMount } from 'svelte';
	import type {
		ConnectionsStageModel,
		StageColumnCard,
		StageFocusTarget,
		StageWire,
	} from '$lib/features/mobile-v2/connections-stage';
	import {
		computeDogChoreography,
		getDogLoopDurationMs,
	} from '$lib/features/mobile-v2/dog-kinematics';
	import type { ConnectionDogStyle } from '$lib/features/mobile-v2/state.svelte';
	import RegionBadge from '../shared/RegionBadge.svelte';
	import AppServiceIcon from './AppServiceIcon.svelte';

	let {
		model,
		dogStyle,
		onResize,
		onSelectFocus,
	}: {
		model: ConnectionsStageModel;
		dogStyle: ConnectionDogStyle;
		onResize?: (width: number) => void;
		onSelectFocus?: (target: StageFocusTarget) => void;
	} = $props();

	let stageEl = $state<HTMLDivElement | null>(null);
	let dogActorEl = $state<SVGGElement | null>(null);
	let dogBodyRigEl = $state<SVGGElement | null>(null);
	let dogHeadEl = $state<SVGGElement | null>(null);
	let dogEarEl = $state<SVGGElement | null>(null);
	let dogTailEl = $state<SVGGElement | null>(null);
	let dogMeatEl = $state<SVGGElement | null>(null);
	let dogShadowEl = $state<SVGEllipseElement | null>(null);

	let legBhFill = $state<SVGPathElement | null>(null);
	let legBhStroke = $state<SVGPathElement | null>(null);
	let legBhCrease = $state<SVGPathElement | null>(null);
	let legBhToe = $state<SVGPathElement | null>(null);

	let legBfFill = $state<SVGPathElement | null>(null);
	let legBfStroke = $state<SVGPathElement | null>(null);
	let legBfCrease = $state<SVGPathElement | null>(null);
	let legBfToe = $state<SVGPathElement | null>(null);

	let legFhFill = $state<SVGPathElement | null>(null);
	let legFhStroke = $state<SVGPathElement | null>(null);
	let legFhCrease = $state<SVGPathElement | null>(null);
	let legFhToe = $state<SVGPathElement | null>(null);

	let legFfFill = $state<SVGPathElement | null>(null);
	let legFfStroke = $state<SVGPathElement | null>(null);
	let legFfCrease = $state<SVGPathElement | null>(null);
	let legFfToe = $state<SVGPathElement | null>(null);

	let activeWireEls = $state<Array<SVGPathElement | null>>([]);
	const stationCardEls = new Map<string, HTMLButtonElement>();

	const isBlackDog = $derived(dogStyle === 'black');
	const isBrownDog = $derived(dogStyle === 'brown');

	const palette = $derived(
		isBrownDog
			? {
					shadowFlood: '#3C322D',
					torsoMidOffset: '74%',
					torsoBottom: '#F7F2EC',
					farLegTop: '#D7C8B9',
					farLegMidOffset: '48%',
					farLegMid: '#E6DBD0',
					farLegBottom: '#EEE5DC',
					nearLegFill: 'url(#znet-near-leg-grad)',
					farStroke: '#9F8E7F',
					farStrokeWidth: '0.82',
					farCrease: '#BCAFA2',
					farCreaseWidth: '0.52',
					farCreaseOpacity: '0.62',
					farToe: '#AC9C8D',
					farToeWidth: '0.60',
					nearStroke: '#AA998A',
					nearStrokeWidth: '0.86',
					nearCrease: '#C9BCB0',
					nearCreaseWidth: '0.56',
					nearCreaseOpacity: '0.68',
					nearToe: '#B6A798',
					nearToeWidth: '0.62',
					coatStroke: '#C4B5A7',
					tailBase: '#8F563A',
					nose: '#3A1C14',
					earGrad: {
						x1: '0.22',
						y1: '0',
						x2: '0.62',
						y2: '1',
						stops: [
							{ offset: '0%', color: '#BC8462' },
							{ offset: '48%', color: '#945B3E' },
							{ offset: '100%', color: '#6B3C26' },
						],
					},
				}
			: isBlackDog
				? {
						shadowFlood: '#3C424D',
						torsoMidOffset: '76%',
						torsoBottom: '#F4F6FA',
						farLegTop: '#DCE2ED',
						farLegMidOffset: '42%',
						farLegMid: '#F3F6FA',
						farLegBottom: '#FFFFFF',
						nearLegFill: '#FFFFFF',
						farStroke: '#B2BCCB',
						farStrokeWidth: '0.62',
						farCrease: '#C8D0DE',
						farCreaseWidth: '0.48',
						farCreaseOpacity: '0.65',
						farToe: '#C2CAD8',
						farToeWidth: '0.52',
						nearStroke: '#B8C1D0',
						nearStrokeWidth: '0.66',
						nearCrease: '#C8D0DE',
						nearCreaseWidth: '0.52',
						nearCreaseOpacity: '0.75',
						nearToe: '#C2CAD8',
						nearToeWidth: '0.55',
						coatStroke: '#B8C1D0',
						tailBase: '#1C1F26',
						nose: '#191B21',
						earGrad: {
							x1: '0.22',
							y1: '0',
							x2: '0.68',
							y2: '1',
							stops: [
								{ offset: '0%', color: '#222631' },
								{ offset: '44%', color: '#12141C' },
								{ offset: '100%', color: '#07090D' },
							],
						},
					}
				: {
						shadowFlood: '#3C424D',
						torsoMidOffset: '76%',
						torsoBottom: '#F7F4EF',
						farLegTop: '#E2DAD1',
						farLegMidOffset: '42%',
						farLegMid: '#F6F3EE',
						farLegBottom: '#FFFFFF',
						nearLegFill: '#FFFFFF',
						farStroke: '#C0B3A5',
						farStrokeWidth: '0.62',
						farCrease: '#D8CCC0',
						farCreaseWidth: '0.48',
						farCreaseOpacity: '0.65',
						farToe: '#CFC3B6',
						farToeWidth: '0.52',
						nearStroke: '#C6B9AC',
						nearStrokeWidth: '0.66',
						nearCrease: '#D8CCC0',
						nearCreaseWidth: '0.52',
						nearCreaseOpacity: '0.75',
						nearToe: '#CFC3B6',
						nearToeWidth: '0.55',
						coatStroke: '#C6B9AC',
						tailBase: '#3E2B20',
						nose: '#231C19',
						earGrad: {
							x1: '0.25',
							y1: '0',
							x2: '0.65',
							y2: '1',
							stops: [
								{ offset: '0%', color: '#C9782F' },
								{ offset: '52%', color: '#A5541B' },
								{ offset: '100%', color: '#7F3C10' },
							],
						},
					},
	);

	function registerStationCard(node: HTMLButtonElement, id: string) {
		stationCardEls.set(id, node);
		return {
			update(nextId: string) {
				if (nextId !== id) {
					stationCardEls.delete(id);
					id = nextId;
					stationCardEls.set(id, node);
				}
			},
			destroy() {
				stationCardEls.delete(id);
			},
		};
	}

	function inactiveWireStroke(kind: StageWire['kind']): string {
		if (kind === 'inactive-rose') return 'var(--m-wire-rose-soft)';
		if (kind === 'inactive-strong') return 'var(--m-wire-strong)';
		return 'var(--m-wire-muted)';
	}

	function activeWireStroke(kind: StageWire['kind']): string {
		if (kind === 'active-app') return 'var(--m-wire-app)';
		if (kind === 'active-relay') return 'var(--m-wire-relay)';
		return 'var(--m-blue)';
	}

	function cardNeedsTwoLines(card: StageColumnCard): boolean {
		return card.width <= 120 && (card.label.includes('.') || card.label.length > 10);
	}

	function applyFrame(tNorm: number) {
		const segments = model.activeSegments;
		const frame = computeDogChoreography(segments, tNorm, dogStyle);

		for (let i = 0; i < model.activeWires.length; i += 1) {
			const el = activeWireEls[i];
			if (el) el.setAttribute('stroke-dashoffset', frame.dashOffset);
		}

		if (dogMeatEl) {
			dogMeatEl.setAttribute('opacity', frame.hasMeat ? '1' : '0');
		}

		if (dogActorEl) {
			if (frame.showDog && frame.stride) {
				dogActorEl.setAttribute('opacity', '1');
				dogActorEl.setAttribute('transform', frame.actorTransform);

				const { legs, bodyTransform, headTransform, earTransform, tailTransform, shadowRx, shadowOpacity } =
					frame.stride;

				if (dogBodyRigEl) dogBodyRigEl.setAttribute('transform', bodyTransform);
				if (dogHeadEl) dogHeadEl.setAttribute('transform', headTransform);
				if (dogEarEl) dogEarEl.setAttribute('transform', earTransform);
				if (dogTailEl) dogTailEl.setAttribute('transform', tailTransform);
				if (dogShadowEl) {
					dogShadowEl.setAttribute('rx', shadowRx);
					dogShadowEl.setAttribute('fill-opacity', shadowOpacity);
				}

				if (legBhFill) legBhFill.setAttribute('d', legs.bh.fill);
				if (legBhStroke) legBhStroke.setAttribute('d', legs.bh.stroke);
				if (legBhCrease) legBhCrease.setAttribute('d', legs.bh.crease);
				if (legBhToe) legBhToe.setAttribute('d', legs.bh.toe);

				if (legBfFill) legBfFill.setAttribute('d', legs.bf.fill);
				if (legBfStroke) legBfStroke.setAttribute('d', legs.bf.stroke);
				if (legBfCrease) legBfCrease.setAttribute('d', legs.bf.crease);
				if (legBfToe) legBfToe.setAttribute('d', legs.bf.toe);

				if (legFhFill) legFhFill.setAttribute('d', legs.fh.fill);
				if (legFhStroke) legFhStroke.setAttribute('d', legs.fh.stroke);
				if (legFhCrease) legFhCrease.setAttribute('d', legs.fh.crease);
				if (legFhToe) legFhToe.setAttribute('d', legs.fh.toe);

				if (legFfFill) legFfFill.setAttribute('d', legs.ff.fill);
				if (legFfStroke) legFfStroke.setAttribute('d', legs.ff.stroke);
				if (legFfCrease) legFfCrease.setAttribute('d', legs.ff.crease);
				if (legFfToe) legFfToe.setAttribute('d', legs.ff.toe);
			} else {
				dogActorEl.setAttribute('opacity', '0');
			}
		}

		const stationIds = model.activeStationIds;
		for (let i = 0; i < stationIds.length; i += 1) {
			const el = stationCardEls.get(stationIds[i]);
			if (!el) continue;
			const glow = frame.stationGlows[i] ?? 0;
			if (glow <= 0.01) {
				el.style.boxShadow = '';
				continue;
			}
			el.style.boxShadow = `var(--m-stage-active-shadow), 0 0 0 ${(1 + 0.35 * glow).toFixed(2)}px rgb(var(--m-stage-active-ring-rgb) / ${(0.28 + 0.16 * glow).toFixed(3)})`;
		}
	}

	let currentT = 0.105;

	onMount(() => {
		let ro: ResizeObserver | null = null;
		if (stageEl && typeof ResizeObserver !== 'undefined') {
			const measure = () => {
				if (!stageEl) return;
				const next = Math.round(stageEl.clientWidth);
				if (next > 0) onResize?.(next);
			};
			measure();
			ro = new ResizeObserver(measure);
			ro.observe(stageEl);
		}

		const reducedMotion =
			typeof window !== 'undefined' &&
			typeof window.matchMedia === 'function' &&
			window.matchMedia('(prefers-reduced-motion: reduce)').matches;

		if (reducedMotion) {
			applyFrame(0.105);
			return () => {
				ro?.disconnect();
			};
		}

		let rafId: number | null = null;
		let startTs: number | null = null;

		const tick = (ts: number) => {
			if (typeof document !== 'undefined' && document.visibilityState === 'hidden') {
				startTs = null;
				rafId = null;
				return;
			}
			const loopMs = getDogLoopDurationMs(model.activeSegments.length);
			if (startTs === null) startTs = ts - currentT * loopMs;
			currentT = ((ts - startTs) % loopMs) / loopMs;
			applyFrame(currentT);
			rafId = requestAnimationFrame(tick);
		};

		const startLoop = () => {
			if (rafId !== null) return;
			rafId = requestAnimationFrame(tick);
		};

		const onVisibility = () => {
			if (document.visibilityState === 'visible') {
				startTs = null;
				startLoop();
			} else if (rafId !== null) {
				cancelAnimationFrame(rafId);
				rafId = null;
			}
		};

		document.addEventListener('visibilitychange', onVisibility);
		startLoop();

		return () => {
			document.removeEventListener('visibilitychange', onVisibility);
			if (rafId !== null) cancelAnimationFrame(rafId);
			ro?.disconnect();
		};
	});

	$effect(() => {
		// Re-apply pose immediately when dog style or active path changes
		void dogStyle;
		void model.activeSegments;
		applyFrame(currentT);
	});
</script>

<div
	bind:this={stageEl}
	data-connections-dog-stage=""
	data-dog-style={dogStyle}
	data-chained-layout={model.isChainedLayout ? 'true' : 'false'}
	data-has-static-exit={model.hasStaticExit ? 'true' : 'false'}
	class="relative h-[312px] overflow-hidden rounded-[22px] border-[0.5px] border-[var(--m-stage-card-border)] bg-[var(--m-stage-bg)] {model.isChainedLayout
		? 'mx-2'
		: 'mx-3'}"
>
	<!-- Wire connections layer -->
	<svg
		class="pointer-events-none absolute inset-0 z-[1] h-full w-full"
		viewBox="0 0 {model.width} {model.height}"
		fill="none"
		aria-hidden="true"
	>
		{#each model.inactiveWires as wire (wire.id)}
			<path
				d={wire.d}
				stroke={inactiveWireStroke(wire.kind)}
				stroke-width="1.6"
				stroke-linecap="round"
			/>
		{/each}

		{#each model.activeWires as wire, idx (wire.id)}
			<path
				bind:this={activeWireEls[idx]}
				d={wire.d}
				stroke={activeWireStroke(wire.kind)}
				stroke-width="1.9"
				stroke-dasharray="3.6 3.2"
				stroke-linecap="round"
			/>
		{/each}
	</svg>

	<!-- Articulated running dog carrying white bone outbound & meat-bone returning (z-2, behind card edges, above wires) -->
	<svg
		class="pointer-events-none absolute inset-0 z-[2] h-full w-full overflow-visible"
		viewBox="0 0 {model.width} {model.height}"
		fill="none"
		aria-hidden="true"
	>
		<defs>
			<filter id="znet-dog-soft-shadow" x="-28%" y="-28%" width="168%" height="168%">
				<feDropShadow dx="0" dy="0.75" stdDeviation="0.80" flood-color={palette.shadowFlood} flood-opacity="0.16" />
			</filter>
			<filter id="znet-bone-clean-shadow" x="-28%" y="-38%" width="160%" height="180%">
				<feDropShadow dx="0" dy="0.50" stdDeviation="0.42" flood-color="#536073" flood-opacity="0.19" />
			</filter>
			<linearGradient id="znet-bone-pure-grad" x1="0" y1="0" x2="0" y2="1">
				<stop offset="0%" stop-color="#FFFFFF" />
				<stop offset="78%" stop-color="#FFFFFF" />
				<stop offset="100%" stop-color="#F2F5F9" />
			</linearGradient>
			<linearGradient id="znet-meat-rich-grad" x1="0.1" y1="0" x2="0.15" y2="1">
				<stop offset="0%" stop-color="#E5604A" />
				<stop offset="44%" stop-color="#C73B2A" />
				<stop offset="84%" stop-color="#9A2419" />
				<stop offset="100%" stop-color="#801B13" />
			</linearGradient>
			<linearGradient id="znet-torso-white-grad" x1="0" y1="0" x2="0" y2="1">
				<stop offset="0%" stop-color="#FFFFFF" />
				<stop offset={palette.torsoMidOffset} stop-color="#FFFFFF" />
				<stop offset="100%" stop-color={palette.torsoBottom} />
			</linearGradient>
			<linearGradient id="znet-far-leg-grad" x1="0" y1="0" x2="0" y2="1">
				<stop offset="0%" stop-color={palette.farLegTop} />
				<stop offset={palette.farLegMidOffset} stop-color={palette.farLegMid} />
				<stop offset="100%" stop-color={palette.farLegBottom} />
			</linearGradient>
			<linearGradient id="znet-near-leg-grad" x1="0" y1="0" x2="0" y2="1">
				<stop offset="0%" stop-color="#FFFFFF" />
				<stop offset="72%" stop-color="#FFFFFF" />
				<stop offset="100%" stop-color="#F9F4EE" />
			</linearGradient>
			<linearGradient
				id="znet-ear-grad"
				x1={palette.earGrad.x1}
				y1={palette.earGrad.y1}
				x2={palette.earGrad.x2}
				y2={palette.earGrad.y2}
			>
				{#each palette.earGrad.stops as stop (stop.offset)}
					<stop offset={stop.offset} stop-color={stop.color} />
				{/each}
			</linearGradient>
			<radialGradient id="znet-ear-plush-bloom" cx="0.45" cy="0.42" r="0.56">
				<stop offset="0%" stop-color="#CB9472" stop-opacity="0.44" />
				<stop offset="65%" stop-color="#B97E5B" stop-opacity="0.16" />
				<stop offset="100%" stop-color="#945B3E" stop-opacity="0" />
			</radialGradient>
			<linearGradient id="znet-eye-patch-grad" x1="0.15" y1="0" x2="0.85" y2="1">
				<stop offset="0%" stop-color="#C18866" />
				<stop offset="56%" stop-color="#A16646" />
				<stop offset="100%" stop-color="#844E32" />
			</linearGradient>
			<radialGradient id="znet-eye-patch-bloom" cx="0.48" cy="0.42" r="0.55">
				<stop offset="0%" stop-color="#D49E7C" stop-opacity="0.42" />
				<stop offset="100%" stop-color="#A16646" stop-opacity="0" />
			</radialGradient>
			<linearGradient id="znet-cocoa-patch-grad" x1="0.1" y1="0" x2="0.7" y2="1">
				<stop offset="0%" stop-color="#AB7151" />
				<stop offset="55%" stop-color="#8F563A" />
				<stop offset="100%" stop-color="#724129" />
			</linearGradient>
			<linearGradient id="znet-red-collar-grad" x1="0.15" y1="0" x2="0.45" y2="1">
				<stop offset="0%" stop-color="#C92B33" />
				<stop offset="52%" stop-color="#A61A23" />
				<stop offset="100%" stop-color="#761017" />
			</linearGradient>
			<clipPath id="znet-torso-clip">
				<path
					d="M 12.2 20.4 C 15.0 18.8, 21.8 19.0, 27.4 18.3 C 30.8 18.0, 34.4 19.4, 34.8 23.0 C 35.1 26.6, 32.7 29.0, 28.4 29.1 C 24.2 29.1, 20.2 27.9, 16.4 27.8 C 13.0 27.7, 10.9 26.1, 11.0 23.1 C 11.1 21.8, 11.5 20.9, 12.2 20.4 Z"
				/>
			</clipPath>
			<clipPath id="znet-tail-clip">
				<path
					d="M 1.4 2.0 C -3.3 0.2, -7.4 -3.8, -10.8 -9.0 C -11.6 -10.3, -10.0 -11.8, -8.6 -10.6 C -5.5 -8.0, -1.9 -4.3, 1.8 -1.6 Z"
				/>
			</clipPath>
			<clipPath id="znet-head-clip">
				<path
					d="M -2.5 -4.8 C -2.6 -10.8, 1.8 -13.4, 6.8 -13.0 C 9.1 -12.8, 10.7 -11.0, 11.4 -9.1 C 11.9 -7.9, 13.0 -7.6, 14.9 -7.3 C 16.4 -7.1, 17.1 -6.0, 16.9 -4.7 C 16.7 -3.5, 15.6 -3.0, 14.0 -2.9 L 8.4 -2.8 C 6.2 -2.7, 4.4 -1.4, 2.2 -0.6 L -2.5 -4.8 Z"
				/>
			</clipPath>
			<clipPath id="znet-brown-torso-clip">
				<path
					d="M 12.0 20.3 C 14.8 18.7, 21.6 18.8, 27.3 18.1 C 31.0 17.8, 34.7 19.3, 35.0 23.1 C 35.3 26.9, 32.8 29.4, 28.4 29.4 C 24.0 29.4, 20.1 28.1, 16.3 28.0 C 12.8 27.9, 10.7 26.2, 10.8 23.1 C 10.9 21.7, 11.3 20.8, 12.0 20.3 Z"
				/>
			</clipPath>
			<clipPath id="znet-brown-tail-clip">
				<path
					d="M 1.4 2.1 C -3.6 0.4, -7.8 -3.5, -11.0 -8.9 C -12.0 -10.6, -9.9 -12.6, -8.1 -11.0 C -5.0 -8.3, -1.6 -4.5, 2.0 -1.7 Z"
				/>
			</clipPath>
			<clipPath id="znet-brown-head-clip">
				<path
					d="M -2.9 -4.8 C -3.2 -11.4, 1.8 -14.6, 7.5 -14.1 C 10.2 -13.8, 11.7 -11.6, 12.2 -9.3 C 12.5 -8.1, 13.3 -7.6, 14.8 -7.3 C 16.1 -7.0, 16.6 -5.9, 16.3 -4.6 C 16.0 -3.3, 14.8 -2.7, 13.2 -2.6 L 8.3 -2.5 C 6.4 -2.2, 4.5 -0.3, 1.9 -0.1 C -0.4 0.1, -2.3 -1.6, -2.9 -4.8 Z"
				/>
			</clipPath>
		</defs>

		<g bind:this={dogActorEl} data-dog-actor="" opacity="0" transform="translate(144.5, 72.5)">
			<g transform="scale(0.55) translate(-28.1, -41.5)">
				<ellipse bind:this={dogShadowEl} cx="23.5" cy="42.1" rx="11.5" ry="1.35" fill="#1C1C1E" fill-opacity="0.10" />

				<g bind:this={dogBodyRigEl} filter="url(#znet-dog-soft-shadow)" transform="translate(0, 0)">
					<!-- 1. Far articulated hind leg -->
					<g>
						<path bind:this={legBhFill} d="" fill="url(#znet-far-leg-grad)" />
						<path bind:this={legBhStroke} d="" fill="none" stroke={palette.farStroke} stroke-width={palette.farStrokeWidth} stroke-linecap="round" stroke-linejoin="round" />
						<path bind:this={legBhCrease} d="" fill="none" stroke={palette.farCrease} stroke-width={palette.farCreaseWidth} stroke-linecap="round" opacity={palette.farCreaseOpacity} />
						<path bind:this={legBhToe} d="" fill="none" stroke={palette.farToe} stroke-width={palette.farToeWidth} stroke-linecap="round" />
					</g>

					<!-- 2. Far articulated front leg -->
					<g>
						<path bind:this={legBfFill} d="" fill="url(#znet-far-leg-grad)" />
						<path bind:this={legBfStroke} d="" fill="none" stroke={palette.farStroke} stroke-width={palette.farStrokeWidth} stroke-linecap="round" stroke-linejoin="round" />
						<path bind:this={legBfCrease} d="" fill="none" stroke={palette.farCrease} stroke-width={palette.farCreaseWidth} stroke-linecap="round" opacity={palette.farCreaseOpacity} />
						<path bind:this={legBfToe} d="" fill="none" stroke={palette.farToe} stroke-width={palette.farToeWidth} stroke-linecap="round" />
					</g>

					<!-- 3. Upward-curving puppy tail -->
					<g bind:this={dogTailEl} transform="translate(12.4, 20.8)">
						{#if isBrownDog}
							<path
								d="M 1.4 2.1 C -3.6 0.4, -7.8 -3.5, -11.0 -8.9 C -12.0 -10.6, -9.9 -12.6, -8.1 -11.0 C -5.0 -8.3, -1.6 -4.5, 2.0 -1.7 Z"
								fill="#FFFFFF"
							/>
							<g clip-path="url(#znet-brown-tail-clip)">
								<path
									d="M -5.4 -6.0 C -3.2 -4.7, -1.6 -3.4, 2.6 -2.2 L 2.4 2.8 L -3.7 1.4 C -4.7 -1.0, -5.0 -3.4, -5.4 -6.0 Z"
									fill="url(#znet-cocoa-patch-grad)"
								/>
							</g>
							<path
								d="M 1.4 2.1 C -3.6 0.4, -7.8 -3.5, -11.0 -8.9 C -12.0 -10.6, -9.9 -12.6, -8.1 -11.0 C -5.0 -8.3, -1.6 -4.5, 2.0 -1.7"
								fill="none"
								stroke={palette.coatStroke}
								stroke-width="0.64"
								stroke-linecap="round"
								stroke-linejoin="round"
							/>
						{:else}
							<path
								d="M 1.4 2.0 C -3.3 0.2, -7.4 -3.8, -10.8 -9.0 C -11.6 -10.3, -10.0 -11.8, -8.6 -10.6 C -5.5 -8.0, -1.9 -4.3, 1.8 -1.6 Z"
								fill="#FFFFFF"
							/>
							<g clip-path="url(#znet-tail-clip)">
								<path
									d="M -5.5 -5.9 C -3.4 -4.7, -1.8 -3.4, 2.6 -2.2 L 2.4 2.8 L -3.7 1.3 C -4.7 -1.0, -5.1 -3.4, -5.5 -5.9 Z"
									fill={palette.tailBase}
								/>
							</g>
							<path
								d="M 1.4 2.0 C -3.3 0.2, -7.4 -3.8, -10.8 -9.0 C -11.6 -10.3, -10.0 -11.8, -8.6 -10.6 C -5.5 -8.0, -1.9 -4.3, 1.8 -1.6"
								fill="none"
								stroke={palette.coatStroke}
								stroke-width="0.64"
								stroke-linecap="round"
								stroke-linejoin="round"
							/>
						{/if}
					</g>

					<!-- 4. White puppy torso + coat spots -->
					{#if isBrownDog}
						<path
							d="M 12.0 20.3 C 14.8 18.7, 21.6 18.8, 27.3 18.1 C 31.0 17.8, 34.7 19.3, 35.0 23.1 C 35.3 26.9, 32.8 29.4, 28.4 29.4 C 24.0 29.4, 20.1 28.1, 16.3 28.0 C 12.8 27.9, 10.7 26.2, 10.8 23.1 C 10.9 21.7, 11.3 20.8, 12.0 20.3 Z"
							fill="url(#znet-torso-white-grad)"
						/>
						<g clip-path="url(#znet-brown-torso-clip)">
							<path
								d="M 17.0 18.3 C 20.8 18.0, 24.1 19.6, 24.6 22.8 C 24.9 24.8, 23.0 26.2, 20.7 25.6 C 18.6 25.0, 17.7 22.1, 15.9 19.8 Z"
								fill="url(#znet-cocoa-patch-grad)"
							/>
							<ellipse cx="12.9" cy="20.4" rx="2.4" ry="1.6" fill="#824B30" />
						</g>
						<path
							d="M 27.0 18.2 C 21.5 18.8, 14.8 18.7, 12.0 20.3 C 11.3 20.8, 10.9 21.7, 10.8 23.1 C 10.7 26.2, 12.8 27.9, 16.3 28.0 C 20.1 28.1, 24.0 29.4, 28.4 29.4 C 32.3 29.3, 34.8 27.3, 35.0 24.3"
							fill="none"
							stroke={palette.coatStroke}
							stroke-width="0.68"
							stroke-linecap="round"
							stroke-linejoin="round"
						/>
					{:else}
						<path
							d="M 12.2 20.4 C 15.0 18.8, 21.8 19.0, 27.4 18.3 C 30.8 18.0, 34.4 19.4, 34.8 23.0 C 35.1 26.6, 32.7 29.0, 28.4 29.1 C 24.2 29.1, 20.2 27.9, 16.4 27.8 C 13.0 27.7, 10.9 26.1, 11.0 23.1 C 11.1 21.8, 11.5 20.9, 12.2 20.4 Z"
							fill="url(#znet-torso-white-grad)"
						/>
						<g clip-path="url(#znet-torso-clip)">
							{#if isBlackDog}
								<path
									d="M 14.3 20.4 C 17.6 19.1, 21.6 19.9, 22.9 22.5 C 23.8 24.3, 22.4 26.9, 19.5 27.3 C 16.8 27.7, 14.0 26.4, 13.1 24.2 C 12.6 22.6, 13.0 21.1, 14.3 20.4 Z"
									fill="#1E2128"
								/>
								<ellipse cx="27.2" cy="19.1" rx="1.9" ry="1.2" fill="#1E2128" />
							{:else}
								<path
									d="M 18.0 18.5 C 21.0 18.3, 23.0 20.3, 23.4 23.0 C 23.6 24.6, 22.3 25.5, 20.9 25.0 C 19.3 24.3, 18.8 21.8, 17.0 19.9 Z"
									fill="#3E2B20"
								/>
								<ellipse cx="12.9" cy="20.3" rx="2.3" ry="1.5" fill="#3E2B20" />
							{/if}
						</g>
						<path
							d="M 27.0 18.3 C 21.6 19.0, 15.0 18.8, 12.2 20.4 C 11.5 20.9, 11.1 21.8, 11.0 23.1 C 10.9 26.1, 13.0 27.7, 16.4 27.8 C 20.2 27.9, 24.2 29.1, 28.4 29.1 C 32.2 29.0, 34.5 27.1, 34.8 24.2"
							fill="none"
							stroke={palette.coatStroke}
							stroke-width="0.68"
							stroke-linecap="round"
							stroke-linejoin="round"
						/>
					{/if}

					<!-- 5. Near articulated hind leg -->
					<g>
						<path bind:this={legFhFill} d="" fill={palette.nearLegFill} />
						<path bind:this={legFhStroke} d="" fill="none" stroke={palette.nearStroke} stroke-width={palette.nearStrokeWidth} stroke-linecap="round" stroke-linejoin="round" />
						<path bind:this={legFhCrease} d="" fill="none" stroke={palette.nearCrease} stroke-width={palette.nearCreaseWidth} stroke-linecap="round" opacity={palette.nearCreaseOpacity} />
						<path bind:this={legFhToe} d="" fill="none" stroke={palette.nearToe} stroke-width={palette.nearToeWidth} stroke-linecap="round" />
					</g>

					<!-- 6. Near articulated front leg -->
					<g>
						<path bind:this={legFfFill} d="" fill={palette.nearLegFill} />
						<path bind:this={legFfStroke} d="" fill="none" stroke={palette.nearStroke} stroke-width={palette.nearStrokeWidth} stroke-linecap="round" stroke-linejoin="round" />
						<path bind:this={legFfCrease} d="" fill="none" stroke={palette.nearCrease} stroke-width={palette.nearCreaseWidth} stroke-linecap="round" opacity={palette.nearCreaseOpacity} />
						<path bind:this={legFfToe} d="" fill="none" stroke={palette.nearToe} stroke-width={palette.nearToeWidth} stroke-linecap="round" />
					</g>

					<!-- 7. Seamless Neck + Puppy Head + Broad Soft Drop-Ear + Horizontal Bone -->
					<g bind:this={dogHeadEl} transform="translate(30.2, 20.0)">
						{#if isBrownDog}
							<!-- Seamless plush white neck into white chest -->
							<path
								d="M -4.9 -1.1 C -4.3 -3.9, -3.5 -6.0, -2.3 -7.1 L 4.6 -4.6 C 6.2 -1.9, 6.6 1.5, 4.9 5.5 C 3.6 7.5, 0.2 8.2, -3.3 7.2 C -5.7 6.3, -5.7 2.1, -4.9 -1.1 Z"
								fill="#FFFFFF"
							/>
							<path d="M -4.2 -1.7 C -3.6 -3.8, -3.0 -5.2, -2.4 -6.2" fill="none" stroke={palette.coatStroke} stroke-width="0.66" stroke-linecap="round" />
							<path d="M 5.6 0.2 C 6.0 2.0, 5.6 3.9, 4.6 5.4" fill="none" stroke={palette.coatStroke} stroke-width="0.66" stroke-linecap="round" />

							<!-- Compact velvety deep-crimson knit collar -->
							<path d="M -4.9 2.1 C -2.1 4.1, 2.1 4.5, 5.1 3.6 L 4.8 4.4 C 1.8 5.2, -2.3 4.8, -5.0 2.9 Z" fill="#6F1018" fill-opacity="0.14" />
							<path
								d="M -4.6 -0.7 C -2.0 1.2, 2.0 1.7, 5.3 0.8 C 5.6 1.6, 5.6 2.6, 5.1 3.3 C 1.9 4.2, -2.2 3.8, -4.9 1.9 C -5.1 1.0, -5.0 0.0, -4.6 -0.7 Z"
								fill="url(#znet-red-collar-grad)"
								stroke="#6B0D14"
								stroke-width="0.40"
								stroke-linejoin="round"
							/>
							<path d="M -4.0 -0.2 C -1.7 1.4, 1.8 1.9, 4.7 1.1" stroke="#DF5A60" stroke-width="0.54" stroke-linecap="round" fill="none" opacity="0.56" />

							<!-- White lower jaw clasping underneath bone -->
							<path d="M 4.4 -1.7 L 12.2 -1.4 C 12.3 0.5, 10.5 1.8, 7.6 1.6 L 3.9 0.9 Z" fill="#FFFFFF" stroke={palette.coatStroke} stroke-width="0.64" stroke-linejoin="round" />
							<path d="M 7.7 -2.7 L 12.3 -2.3 L 11.9 -0.7 L 7.5 -0.9 Z" fill="#DFB8B4" fill-opacity="0.50" />

							<!-- Plush rounder puppy skull with wide white forehead & white muzzle -->
							<path
								d="M -2.9 -4.8 C -3.2 -11.4, 1.8 -14.6, 7.5 -14.1 C 10.2 -13.8, 11.7 -11.6, 12.2 -9.3 C 12.5 -8.1, 13.3 -7.6, 14.8 -7.3 C 16.1 -7.0, 16.6 -5.9, 16.3 -4.6 C 16.0 -3.3, 14.8 -2.7, 13.2 -2.6 L 8.3 -2.5 C 6.4 -2.2, 4.5 -0.3, 1.9 -0.1 C -0.4 0.1, -2.3 -1.6, -2.9 -4.8 Z"
								fill="#FFFFFF"
							/>
							<g clip-path="url(#znet-brown-head-clip)">
								<path
									d="M 2.2 -10.6 C 4.1 -12.1, 7.4 -12.1, 9.5 -10.7 C 10.7 -9.6, 10.9 -7.5, 9.8 -6.1 C 8.6 -4.9, 6.0 -4.8, 4.0 -5.6 C 2.3 -6.3, 1.5 -8.8, 2.2 -10.6 Z"
									fill="url(#znet-eye-patch-grad)"
								/>
								<ellipse cx="7.2" cy="-9.1" rx="2.7" ry="1.85" fill="url(#znet-eye-patch-bloom)" />
								<path d="M 8.8 -4.0 C 11.4 -3.8, 13.7 -3.9, 15.9 -4.4 L 15.9 -2.2 L 8.4 -2.2 Z" fill="#F2E9DF" fill-opacity="0.50" />
								<path d="M -2.2 -1.9 C 0.3 -0.9, 3.0 -0.8, 5.4 -1.8 L 4.4 0.7 L -2.4 0.3 Z" fill="#F3EBE2" fill-opacity="0.48" />
							</g>
							<path
								d="M -2.9 -4.8 C -3.2 -11.4, 1.8 -14.6, 7.5 -14.1 C 10.2 -13.8, 11.7 -11.6, 12.2 -9.3 C 12.5 -8.1, 13.3 -7.6, 14.8 -7.3 C 16.1 -7.0, 16.6 -5.9, 16.3 -4.6 C 16.0 -3.3, 14.8 -2.7, 13.2 -2.6 L 8.3 -2.5"
								fill="none"
								stroke={palette.coatStroke}
								stroke-width="0.66"
								stroke-linecap="round"
								stroke-linejoin="round"
							/>
							<path d="M 5.6 -1.6 C 4.2 -0.6, 2.6 -0.2, 0.9 -0.3" fill="none" stroke="#DDD1C5" stroke-width="0.55" stroke-linecap="round" />
						{:else}
							<path
								d="M -4.7 -1.2 C -4.1 -4.0, -3.3 -6.0, -2.2 -7.0 L 4.5 -4.6 C 6.0 -2.0, 6.4 1.3, 4.7 5.2 C 3.5 7.2, 0.2 7.9, -3.1 7.0 C -5.5 6.2, -5.5 2.0, -4.7 -1.2 Z"
								fill="#FFFFFF"
							/>
							<path d="M -4.0 -1.8 C -3.4 -3.8, -2.9 -5.2, -2.4 -6.1" fill="none" stroke={palette.coatStroke} stroke-width="0.66" stroke-linecap="round" />
							<path d="M 5.4 -0.3 C 5.9 1.6, 5.5 3.6, 4.5 5.1" fill="none" stroke={palette.coatStroke} stroke-width="0.66" stroke-linecap="round" />

							<!-- White lower jaw clasping underneath bone -->
							<path d="M 4.4 -1.8 L 12.4 -1.5 C 12.5 0.4, 10.6 1.8, 7.6 1.6 L 3.9 0.9 Z" fill="#FFFFFF" stroke={palette.coatStroke} stroke-width="0.64" stroke-linejoin="round" />
							<path d="M 7.8 -2.8 L 12.5 -2.4 L 12.1 -0.8 L 7.6 -1.0 Z" fill="#DFB8B4" fill-opacity="0.52" />

							<!-- Puppy skull & clean white muzzle -->
							<path
								d="M -2.5 -4.8 C -2.6 -10.8, 1.8 -13.4, 6.8 -13.0 C 9.1 -12.8, 10.7 -11.0, 11.4 -9.1 C 11.9 -7.9, 13.0 -7.6, 14.9 -7.3 C 16.4 -7.1, 17.1 -6.0, 16.9 -4.7 C 16.7 -3.5, 15.6 -3.0, 14.0 -2.9 L 8.4 -2.8 C 6.2 -2.7, 4.4 -1.4, 2.2 -0.6 L -2.5 -4.8 Z"
								fill="#FFFFFF"
							/>
							<g clip-path="url(#znet-head-clip)">
								{#if isBlackDog}
									<path
										d="M -3.0 -6.5 C -3.1 -12.0, 1.6 -14.0, 8.1 -13.6 C 10.9 -13.3, 12.4 -11.0, 12.5 -8.3 C 11.2 -7.9, 10.2 -6.8, 9.7 -5.7 C 8.8 -5.1, 6.9 -5.3, 4.6 -5.7 C 2.0 -6.0, -0.5 -6.2, -3.0 -6.5 Z"
										fill="#343C4D"
									/>
									<path d="M 2.4 -12.0 C 4.5 -13.0, 7.0 -13.0, 8.8 -11.9" stroke="#5A6680" stroke-width="1.05" stroke-linecap="round" fill="none" opacity="0.72" />
									<path d="M 9.7 -7.7 C 10.1 -8.9, 10.0 -10.1, 9.6 -11.0 C 10.4 -10.1, 10.7 -8.9, 10.9 -7.7 Z" fill="#FFFFFF" opacity="0.94" />
									<path d="M 5.4 -5.7 C 7.2 -5.5, 8.8 -5.9, 9.7 -6.6 C 10.0 -5.4, 9.3 -4.4, 8.1 -3.9 C 6.8 -3.5, 5.4 -4.1, 4.9 -5.0 Z" fill="#D8944B" opacity="0.96" />
									<path d="M 10.0 -4.3 C 12.3 -4.1, 14.3 -4.1, 16.4 -4.5 L 16.4 -2.6 L 9.6 -2.6 Z" fill="#EDF0F6" fill-opacity="0.58" />
								{:else}
									<path
										d="M -3.0 -6.4 C -3.1 -12.0, 1.5 -14.0, 6.0 -13.6 C 7.5 -13.4, 8.4 -11.9, 9.2 -9.5 C 9.9 -7.4, 9.2 -5.8, 7.1 -5.6 C 5.1 -5.4, 2.4 -5.8, -3.0 -6.4 Z"
										fill="#E3A154"
									/>
									<ellipse cx="6.6" cy="-7.9" rx="2.3" ry="1.5" fill="#F2BE7B" fill-opacity="0.52" />
									<path d="M 8.6 -13.9 C 11.2 -13.0, 12.6 -10.8, 12.4 -8.2 C 11.1 -8.9, 10.1 -10.6, 8.6 -13.9 Z" fill="#C47A35" />
									<path d="M 5.4 -13.9 C 7.1 -12.3, 8.5 -10.3, 9.7 -7.9 L 11.8 -7.7 C 10.7 -10.4, 9.5 -12.4, 8.3 -14.0 Z" fill="#FFFFFF" />
									<path d="M 9.6 -4.3 C 12.0 -4.1, 14.2 -4.1, 16.4 -4.5 L 16.4 -2.6 L 9.2 -2.6 Z" fill="#F2EDE7" fill-opacity="0.50" />
								{/if}
							</g>
							<path
								d="M -2.5 -4.8 C -2.6 -10.8, 1.8 -13.4, 6.8 -13.0 C 9.1 -12.8, 10.7 -11.0, 11.4 -9.1 C 11.9 -7.9, 13.0 -7.6, 14.9 -7.3 C 16.4 -7.1, 17.1 -6.0, 16.9 -4.7 C 16.7 -3.5, 15.6 -3.0, 14.0 -2.9 L 8.4 -2.8"
								fill="none"
								stroke={palette.coatStroke}
								stroke-width="0.66"
								stroke-linecap="round"
								stroke-linejoin="round"
							/>
						{/if}

						<!-- Horizontal clean white bone held in mouth + meat chunk on return trip -->
						<g transform={isBrownDog ? 'translate(15.6, -1.7)' : 'translate(15.8, -1.7)'} filter="url(#znet-bone-clean-shadow)">
							<path
								d="M -4.2 -1.7 L 4.2 -1.7 C 4.5 -3.7, 6.6 -4.5, 8.1 -3.4 C 9.3 -2.5, 9.2 -0.65, 7.6 0 C 9.2 0.65, 9.3 2.5, 8.1 3.4 C 6.6 4.5, 4.5 3.7, 4.2 1.7 L -4.2 1.7 C -4.5 3.7, -6.6 4.5, -8.1 3.4 C -9.3 2.5, -9.2 0.65, -7.6 0 C -9.2 -0.65, -9.3 -2.5, -8.1 -3.4 C -6.6 -4.5, -4.5 -3.7, -4.2 -1.7 Z"
								fill="url(#znet-bone-pure-grad)"
								stroke="#A2B0C2"
								stroke-width="0.68"
								stroke-linejoin="round"
							/>
							<path d="M -3.5 -0.65 L 3.5 -0.65" stroke="#FFFFFF" stroke-width="1.10" stroke-linecap="round" />

							<g bind:this={dogMeatEl} data-dog-meat="" opacity="0">
								<path
									d="M -0.7 -1.8 C 0.2 -2.45, 1.5 -2.25, 2.7 -2.4 C 3.55 -2.5, 4.15 -1.7, 4.15 -0.45 C 4.15 0.95, 3.55 2.25, 2.35 2.25 C 1.25 2.25, 0.05 2.3, -0.65 1.55 C -1.0 1.0, -1.05 -1.15, -0.7 -1.8 Z"
									fill="url(#znet-meat-rich-grad)"
									stroke="#862117"
									stroke-width="0.34"
									stroke-linejoin="round"
								/>
								<path d="M -0.1 -1.45 C 0.9 -1.85, 2.3 -1.85, 3.35 -1.35" stroke="#F19B86" stroke-width="0.82" stroke-linecap="round" fill="none" opacity="0.84" />
								<path d="M 1.55 -1.95 C 2.0 -0.65, 2.0 0.7, 1.5 1.9" stroke="#801B13" stroke-width="0.46" stroke-linecap="round" fill="none" opacity="0.40" />
								<path d="M 0.2 1.25 C 1.2 1.65, 2.5 1.65, 3.4 1.1" stroke="#6E140E" stroke-width="0.50" stroke-linecap="round" fill="none" opacity="0.45" />
							</g>
						</g>

						{#if isBrownDog}
							<!-- Crisp white upper-lip clasp gripping rear-middle of bone shaft -->
							<path d="M 11.1 -3.8 C 12.3 -3.7, 13.4 -3.6, 14.3 -3.3 C 13.9 -2.1, 12.6 -1.8, 11.4 -2.1 Z" fill="#FFFFFF" stroke={palette.coatStroke} stroke-width="0.58" stroke-linejoin="round" />
							<ellipse cx="12.5" cy="-3.7" rx="1.6" ry="0.85" fill="#FFFFFF" />

							<!-- Plump dark chocolate-brown button nose -->
							<ellipse cx="15.3" cy="-5.9" rx="1.68" ry="1.34" fill={palette.nose} />
							<ellipse cx="15.6" cy="-6.3" rx="0.50" ry="0.35" fill="#825A4D" />

							<!-- Expressive focused dark chocolate eye + plush brow -->
							<ellipse cx="7.65" cy="-7.80" rx="1.88" ry="1.44" fill="#FCF9F5" />
							<circle cx="8.30" cy="-7.88" r="1.46" fill="#1F110C" />
							<circle cx="8.80" cy="-8.34" r="0.52" fill="#FFFFFF" />
							<path d="M 5.7 -9.12 C 7.0 -9.38, 8.6 -9.32, 9.95 -8.84 L 9.75 -9.95 C 8.35 -10.50, 6.75 -10.42, 5.55 -9.75 Z" fill="#A16646" />
							<path d="M 5.9 -9.00 C 7.2 -9.24, 8.6 -9.20, 9.85 -8.80" stroke="#5E321E" stroke-width="0.42" stroke-linecap="round" fill="none" />

							<!-- Plush rounded-bell warm cocoa-brown drop ear -->
							<g bind:this={dogEarEl} transform="translate(2.0, -12.0)">
								<path
									d="M 2.5 0.6 C 3.4 2.7, 3.2 6.0, 2.0 8.2 C 1.0 9.6, -1.0 9.9, -2.5 9.1 C -4.3 8.1, -5.5 5.8, -5.8 3.2 C -6.0 1.2, -5.2 -0.3, -4.0 -0.7 Z"
									fill="#462010"
									fill-opacity="0.18"
								/>
								<path d="M 2.3 0.1 C 3.1 1.2, 3.3 3.2, 2.7 5.2 L 1.7 4.7 C 2.2 3.0, 2.1 1.3, 1.5 0.2 Z" fill="#542815" fill-opacity="0.38" />
								<path
									d="M 2.3 0.1 C 1.3 -1.7, -1.6 -2.1, -4.3 -0.7 C -5.5 0.0, -5.8 2.1, -5.0 4.6 C -4.2 6.8, -2.8 8.3, -1.1 8.8 C 0.3 9.1, 1.7 8.4, 2.3 7.0 C 3.0 5.4, 3.1 2.9, 2.8 1.2 C 2.7 0.6, 2.5 0.3, 2.3 0.1 Z"
									fill="url(#znet-ear-grad)"
									stroke="#5E331F"
									stroke-width="0.54"
									stroke-linejoin="round"
								/>
								<path d="M 1.4 -0.7 C -0.3 -1.6, -2.3 -1.5, -4.0 -0.4" stroke="#DDB090" stroke-width="1.05" stroke-linecap="round" fill="none" opacity="0.62" />
								<ellipse cx="-1.3" cy="3.4" rx="2.8" ry="2.5" transform="rotate(-14 -1.3 3.4)" fill="url(#znet-ear-plush-bloom)" />
							</g>
						{:else}
							<!-- Crisp white upper-lip clasp gripping rear-middle of bone shaft -->
							<path d="M 11.4 -3.9 C 12.6 -3.8, 13.7 -3.7, 14.6 -3.4 C 14.2 -2.2, 12.9 -1.9, 11.7 -2.2 Z" fill="#FFFFFF" stroke={palette.coatStroke} stroke-width="0.58" stroke-linejoin="round" />
							<ellipse cx="12.8" cy="-3.8" rx="1.6" ry="0.85" fill="#FFFFFF" />

							<!-- Cute glossy dark puppy nose button -->
							<ellipse cx="15.8" cy="-6.2" rx="1.60" ry="1.28" fill={palette.nose} />
							<ellipse cx="16.1" cy="-6.6" rx="0.48" ry="0.34" fill="#635A55" />

							<!-- Eyes & brow markings + Jack Russell folded drop-ear -->
							{#if isBlackDog}
								<ellipse cx="6.4" cy="-10.8" rx="1.32" ry="0.95" transform="rotate(-15 6.4 -10.8)" fill="#EBA44E" />
								<ellipse cx="11.0" cy="-10.5" rx="1.08" ry="0.82" transform="rotate(18 11.0 -10.5)" fill="#DF9844" />
								<circle cx="7.9" cy="-7.9" r="1.56" fill="#090B0F" />
								<circle cx="7.9" cy="-7.9" r="1.70" stroke="#535D73" stroke-width="0.42" fill="none" opacity="0.68" />
								<circle cx="8.45" cy="-8.45" r="0.60" fill="#FFFFFF" />
								<g bind:this={dogEarEl} transform="translate(2.4, -11.7)">
									<path
										d="M 2.5 0.5 C 3.3 2.5, 3.0 5.6, 1.8 7.8 C 1.0 9.0, -0.5 9.1, -1.5 8.2 C -2.8 7.0, -4.0 5.0, -4.5 2.7 C -4.9 1.0, -4.5 -0.2, -3.5 -0.6 Z"
										fill="#080A0F"
										fill-opacity="0.26"
									/>
									<path
										d="M 2.2 0.0 C 3.2 0.9, 3.3 2.5, 2.6 3.8 C 2.1 3.5, 1.9 1.9, 1.5 0.4 Z"
										fill="#B8937A"
										fill-opacity="0.72"
									/>
									<path
										d="M 2.3 -0.1 C 1.3 -1.9, -1.4 -2.2, -4.0 -1.0 C -5.0 -0.4, -5.0 1.2, -4.2 3.3 C -3.4 5.1, -2.3 6.8, -1.2 7.8 C -0.4 8.5, 0.9 8.4, 1.6 7.4 C 2.4 6.0, 2.8 3.6, 2.7 1.6 C 2.7 0.7, 2.5 0.2, 2.3 -0.1 Z"
										fill="url(#znet-ear-grad)"
										stroke="#0D1017"
										stroke-width="0.54"
										stroke-linejoin="round"
									/>
									<path d="M 1.5 -0.8 C 0.0 -1.8, -2.0 -1.7, -3.8 -0.6" stroke="#8C99B5" stroke-width="0.88" stroke-linecap="round" fill="none" opacity="0.90" />
									<path d="M 2.3 1.4 C 2.6 3.2, 2.3 5.2, 1.5 6.5" stroke="#7E8BA6" stroke-width="0.68" stroke-linecap="round" fill="none" opacity="0.78" />
									<ellipse cx="-1.1" cy="2.3" rx="1.55" ry="1.35" transform="rotate(-12 -1.1 2.3)" fill="#32394A" fill-opacity="0.38" />
								</g>
							{:else}
								<circle cx="8.0" cy="-8.0" r="1.58" fill="#1C1512" />
								<circle cx="8.55" cy="-8.55" r="0.58" fill="#FFFFFF" />
								<g bind:this={dogEarEl} transform="translate(2.5, -11.6)">
									<path
										d="M 2.5 0.5 C 3.3 2.5, 3.0 5.6, 1.8 7.8 C 1.0 9.0, -0.5 9.1, -1.5 8.2 C -2.8 7.0, -4.0 5.0, -4.5 2.7 C -4.9 1.0, -4.5 -0.2, -3.5 -0.6 Z"
										fill="#4E2307"
										fill-opacity="0.22"
									/>
									<path d="M 2.3 0.0 C 3.1 1.1, 3.2 3.0, 2.5 4.8 L 1.6 4.4 C 2.1 2.8, 2.1 1.2, 1.5 0.1 Z" fill="#5E2A0A" fill-opacity="0.45" />
									<path
										d="M 2.4 0.0 C 1.4 -1.6, -1.2 -1.9, -3.8 -0.8 C -4.8 -0.3, -4.9 1.3, -4.1 3.3 C -3.4 5.1, -2.3 6.8, -1.2 7.8 C -0.4 8.5, 0.9 8.4, 1.6 7.4 C 2.4 6.0, 2.9 3.6, 2.8 1.6 C 2.8 0.8, 2.6 0.3, 2.4 0.0 Z"
										fill="url(#znet-ear-grad)"
										stroke="#6B310B"
										stroke-width="0.58"
										stroke-linejoin="round"
									/>
									<path d="M 1.6 -0.6 C 0.1 -1.5, -1.9 -1.4, -3.6 -0.4" stroke="#F5CE93" stroke-width="0.90" stroke-linecap="round" fill="none" opacity="0.86" />
									<ellipse cx="-1.0" cy="2.4" rx="1.65" ry="1.45" transform="rotate(-12 -1.0 2.4)" fill="#DC8F46" fill-opacity="0.28" />
								</g>
							{/if}
						{/if}
					</g>
				</g>
			</g>
		</g>
	</svg>

	<!-- Column captions -->
	{#each model.columnCaptions as cap (cap.label)}
		<div
			class="pointer-events-none absolute top-[8px] z-[3] text-center text-[10px] leading-[12px] font-normal tracking-normal text-m-muted"
			style="left: {cap.left}px; width: {cap.width}px;"
		>
			{cap.label}
		</div>
	{/each}

	<!-- Left column: Apps / Hosts -->
	{#each model.apps as card (card.id)}
		{@const twoLine = cardNeedsTwoLines(card)}
		<button
			use:registerStationCard={card.id}
			data-slot="surface-button"
			data-mobile-compact=""
			data-stage-card="app"
			data-active={card.active ? 'true' : 'false'}
			type="button"
			onclick={() => onSelectFocus?.({ column: 'app', id: card.id })}
			style="left: {card.x}px; top: {card.y}px; width: {card.width}px; height: {card.height}px;"
			class="absolute z-[3] flex items-center gap-[3px] overflow-hidden rounded-[11px] border-[0.5px] bg-[var(--m-stage-card)] px-[4px] text-left transition-shadow focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue {card.active
				? 'border-[var(--m-stage-active-border)] shadow-[var(--m-stage-active-shadow)]'
				: 'border-[var(--m-stage-card-border)] shadow-[var(--m-stage-app-shadow)]'}"
		>
			{#if card.iconId}
				<span class="flex size-[16px] flex-none items-center justify-center">
					<AppServiceIcon id={card.iconId} size={16} />
				</span>
			{/if}
			{#if twoLine}
				<span class="min-w-0 flex-1 overflow-hidden">
					<span class="block truncate text-[10.5px] leading-[13px] font-medium text-m-text">
						{card.label}
					</span>
					<span
						class="font-num tnum block truncate text-[9px] leading-[11px] font-medium {card.active
							? 'text-m-sub'
							: 'text-m-muted'}"
					>
						{card.count} 个连接
					</span>
				</span>
			{:else}
				<span class="flex min-w-0 flex-1 items-baseline justify-start gap-[3px] overflow-hidden">
					<span class="min-w-0 shrink truncate text-[10.5px] leading-[14px] font-medium tracking-[-0.015em] text-m-text">
						{card.label}
					</span>
					<span
						class="font-num tnum flex-none whitespace-nowrap text-[9px] leading-[13px] font-medium tracking-[-0.01em] {card.active
							? 'text-m-sub'
							: 'text-m-muted'}"
					>
						{card.count} 个连接
					</span>
				</span>
			{/if}
		</button>
	{/each}

	<!-- Middle column: Matched Rules (no redundant "规则" subtitle inside card) -->
	{#each model.rules as card (card.id)}
		<button
			use:registerStationCard={card.id}
			data-slot="surface-button"
			data-mobile-compact=""
			data-stage-card="rule"
			data-active={card.active ? 'true' : 'false'}
			type="button"
			onclick={() => onSelectFocus?.({ column: 'rule', id: card.id })}
			style="left: {card.x}px; top: {card.y}px; width: {card.width}px; height: {card.height}px;"
			class="absolute z-[3] flex flex-col items-center justify-center gap-[3px] overflow-hidden rounded-[16px] border-[0.5px] bg-[var(--m-stage-card)] px-[4px] text-center transition-shadow focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue {card.active
				? 'border-[var(--m-stage-active-border)] shadow-[var(--m-stage-active-shadow)]'
				: 'border-[var(--m-stage-card-border)] shadow-[var(--m-stage-card-shadow)]'}"
		>
			<span class="max-w-full truncate font-medium text-m-text {card.label.length > 5 ? 'text-[11px] leading-[14px]' : 'text-[12.5px] leading-[16px]'}">
				{card.label}
			</span>
			<span class="font-num tnum whitespace-nowrap text-[10px] leading-[12px] text-m-muted">
				{card.count} 个连接
			</span>
		</button>
	{/each}

	<!-- Optional relay column for chained proxy routes (smaller badge, no count, no redundant "中转" text) -->
	{#each model.relays as card (card.id)}
		<button
			use:registerStationCard={card.id}
			data-slot="surface-button"
			data-mobile-compact=""
			data-stage-card="relay"
			data-active={card.active ? 'true' : 'false'}
			type="button"
			onclick={() => onSelectFocus?.({ column: 'relay', id: card.id })}
			style="left: {card.x}px; top: {card.y}px; width: {card.width}px; height: {card.height}px;"
			class="absolute z-[3] flex flex-col items-center justify-center gap-[3px] overflow-hidden rounded-[14px] border-[0.5px] bg-[var(--m-stage-card)] px-[3px] py-[5px] text-center transition-shadow focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue {card.active
				? 'border-[var(--m-stage-active-border)] shadow-[var(--m-stage-active-shadow)]'
				: 'border-[var(--m-stage-card-border)] shadow-[var(--m-stage-app-shadow)]'}"
		>
			<RegionBadge name={card.rawNodeName ?? card.label} size="relay" />
			<span class="max-w-full truncate text-[11px] leading-[14px] font-semibold text-m-text">
				{card.label}
			</span>
		</button>
	{/each}

	<!-- Right column: Nodes / Static Exits / Landing Exits -->
	{#each model.nodes as card (card.id)}
		{#if model.isChainedLayout}
			<button
				use:registerStationCard={card.id}
				data-slot="surface-button"
				data-mobile-compact=""
				data-stage-card="node"
				data-active={card.active ? 'true' : 'false'}
				type="button"
				onclick={() => onSelectFocus?.({ column: 'node', id: card.id })}
				style="left: {card.x}px; top: {card.y}px; width: {card.width}px; height: {card.height}px;"
				class="absolute z-[3] flex flex-col items-center justify-center overflow-hidden rounded-[14px] border-[0.5px] bg-[var(--m-stage-card)] px-[3px] text-center transition-shadow focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue {card.height <= 64
					? 'gap-[1px] py-[3px]'
					: 'gap-[3px] py-[5px]'} {card.active
					? 'border-[var(--m-stage-active-border)] shadow-[var(--m-stage-active-shadow)]'
					: 'border-[var(--m-stage-card-border)] shadow-[var(--m-stage-app-shadow)]'}"
			>
				<RegionBadge name={card.isDirect ? '直连' : (card.rawNodeName ?? card.label)} size="land" />
				<span class="max-w-full truncate text-[11px] leading-[14px] font-semibold text-m-text">
					{card.label}
				</span>
				<span class="font-num tnum max-w-full truncate text-[9px] leading-[12px] text-m-muted">
					{card.count} 个连接
				</span>
			</button>
		{:else}
			<button
				use:registerStationCard={card.id}
				data-slot="surface-button"
				data-mobile-compact=""
				data-stage-card="node"
				data-active={card.active ? 'true' : 'false'}
				type="button"
				onclick={() => onSelectFocus?.({ column: 'node', id: card.id })}
				style="left: {card.x}px; top: {card.y}px; width: {card.width}px; height: {card.height}px;"
				class="absolute z-[3] flex items-center gap-[5px] overflow-hidden rounded-[15px] border-[0.5px] bg-[var(--m-stage-card)] px-[5px] text-left transition-shadow focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue {card.active
					? 'border-[var(--m-stage-active-border)] shadow-[var(--m-stage-active-shadow)]'
					: 'border-[var(--m-stage-card-border)] shadow-[var(--m-stage-card-shadow)]'}"
			>
				<RegionBadge name={card.isDirect ? '直连' : (card.rawNodeName ?? card.label)} size="stage" />
				<span class="min-w-0 flex-1 overflow-hidden">
					<span class="block truncate text-[11.5px] leading-[15px] font-semibold text-m-text">
						{card.label}
					</span>
					{#if card.secondaryLabel}
						<span class="mt-[1px] block truncate text-[10px] leading-[13px] text-m-muted">
							{card.secondaryLabel}
						</span>
					{/if}
					<span class="font-num tnum mt-[1px] block truncate text-[10px] leading-[13px] text-m-muted">
						{card.countLabel ?? `${card.count} 个连接`}
					</span>
					<span class="mt-[3px] block h-[3px] w-[50px] max-w-full overflow-hidden rounded-full bg-[var(--m-bar-track)]">
						<span
							class="block h-full rounded-full {card.active ? 'bg-m-blue' : 'bg-[var(--m-wire-strong)]'}"
							style="width: {card.sharePercent ?? 50}%;"
						></span>
					</span>
				</span>
			</button>
		{/if}
	{/each}
</div>
