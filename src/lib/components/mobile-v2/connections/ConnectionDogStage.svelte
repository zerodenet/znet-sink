<script lang="ts">
	import { onMount, untrack } from 'svelte';
	import {
		buildActiveRunLayouts,
		evaluateStageRunMotion,
		type ConnectionsStageModel,
		type StageAnimationRun,
		type StageColumnCard,
		type StageFocusTarget,
		type StageWire,
	} from '$lib/features/mobile-v2/connections-stage';
	import {
		computeStageAnimationFrame,
		type SkinnedLegPaths,
	} from '$lib/features/mobile-v2/dog-kinematics';
	import type { ConnectionDogStyle } from '$lib/features/mobile-v2/state.svelte';
	import crabCupIdleImg from '$lib/assets/connection-crab/crab-cup-idle.png';
	import crabCupWalk1Img from '$lib/assets/connection-crab/crab-cup-walk1.png';
	import crabCupWalk2Img from '$lib/assets/connection-crab/crab-cup-walk2.png';
	import crabNocupIdleImg from '$lib/assets/connection-crab/crab-nocup-idle.png';
	import crabNocupWalk1Img from '$lib/assets/connection-crab/crab-nocup-walk1.png';
	import crabNocupWalk2Img from '$lib/assets/connection-crab/crab-nocup-walk2.png';
	import RegionBadge from '../shared/RegionBadge.svelte';
	import AppServiceIcon from './AppServiceIcon.svelte';

	let {
		model,
		runs = [],
		dogStyle,
		onResize,
		onSelectFocus,
		onStageTransitions,
	}: {
		model: ConnectionsStageModel;
		runs?: readonly StageAnimationRun[];
		dogStyle: ConnectionDogStyle;
		onResize?: (width: number) => void;
		onSelectFocus?: (target: StageFocusTarget) => void;
		onStageTransitions?: (payload: { nowMs: number; droppedRunIds: number[] }) => void;
	} = $props();

	interface DogLegDomRefs {
		fill: SVGPathElement | null;
		stroke: SVGPathElement | null;
		crease: SVGPathElement | null;
		toe: SVGPathElement | null;
	}

	interface CrabPoseDomRefs {
		idle: SVGImageElement | null;
		walk1: SVGImageElement | null;
		walk2: SVGImageElement | null;
	}

	interface DogActorDomRefs {
		actor: SVGGElement;
		bodyRig: SVGGElement | null;
		head: SVGGElement | null;
		ear: SVGGElement | null;
		tail: SVGGElement | null;
		meat: SVGGElement | null;
		shadow: SVGEllipseElement | null;
		bh: DogLegDomRefs;
		bf: DogLegDomRefs;
		fh: DogLegDomRefs;
		ff: DogLegDomRefs;
		crabShadow: SVGEllipseElement | null;
		crabNocup: SVGGElement | null;
		crabCup: SVGGElement | null;
		crabNocupPoses: CrabPoseDomRefs;
		crabCupPoses: CrabPoseDomRefs;
	}

	let stageEl = $state<HTMLDivElement | null>(null);
	const dogActorRefs = new Map<number, DogActorDomRefs>();
	const runningWireEls = new Map<string, SVGPathElement>();
	const stationCardEls = new Map<string, HTMLButtonElement>();

	const isBlackDog = $derived(dogStyle === 'black');
	const isBrownDog = $derived(dogStyle === 'brown');
	const isCrab = $derived(dogStyle === 'crab');

	const waitingRunCount = $derived(runs.filter((run) => run.phase === 'waiting').length);

	const activeRunLayouts = $derived(buildActiveRunLayouts(runs, model));

	const runningWires = $derived(activeRunLayouts.wires);

	const runningBridges = $derived(activeRunLayouts.bridges);

	const runningPathKeys = $derived(new Set(runningWires.map((entry) => entry.pathKey)));

	const runningRouteKeys = $derived(new Set(runningWires.map((entry) => entry.routeKey)));

	const focusedOnlyWires = $derived(
		model.activeWires.filter(
			(wire) => !runningPathKeys.has(`${wire.routeKey ?? ''}::${wire.edgeKey ?? wire.id}`),
		),
	);

	const focusedOnlyBridges = $derived(
		model.activeBridges.filter((bridge) => !runningRouteKeys.has(bridge.routeKey ?? '')),
	);

	const traversedCardIds = $derived.by(() => {
		const set = new Set<string>(activeRunLayouts.traversedCardIds);
		for (const bridge of focusedOnlyBridges) {
			if (bridge.bridgeCardId) set.add(bridge.bridgeCardId);
		}
		return set;
	});

	const highlightedEdgeKeys = $derived.by(() => {
		const set = new Set<string>(activeRunLayouts.activeEdgeKeys);
		for (const wire of model.activeWires) {
			set.add(wire.edgeKey ?? wire.id);
		}
		return set;
	});

	const highlightedRouteKeys = $derived.by(() => {
		const set = new Set<string>();
		for (const entry of runningWires) {
			if (entry.routeKey) set.add(entry.routeKey);
		}
		for (const wire of model.activeWires) {
			if (wire.routeKey) set.add(wire.routeKey);
		}
		return set;
	});

	const hasForegroundRoutes = $derived(runningWires.length > 0 || focusedOnlyWires.length > 0);

	const backgroundWires = $derived(
		model.backgroundWires.filter((wire) => {
			if (wire.routeKey && wire.routeKey.includes('|')) {
				return !highlightedRouteKeys.has(wire.routeKey);
			}
			return !highlightedEdgeKeys.has(wire.edgeKey ?? wire.id);
		}),
	);

	const activeBandRuleIds = $derived.by(() => {
		const set = new Set<string>();
		for (const entry of runningWires) {
			if (entry.wire.bandRuleId) set.add(entry.wire.bandRuleId);
		}
		for (const wire of focusedOnlyWires) {
			if (wire.bandRuleId) set.add(wire.bandRuleId);
		}
		return set;
	});

	const calmBackgroundWires = $derived(
		backgroundWires.filter((wire) => !wire.bandRuleId || !activeBandRuleIds.has(wire.bandRuleId)),
	);

	const activeCorridorBackgroundWires = $derived(
		backgroundWires.filter((wire) => Boolean(wire.bandRuleId && activeBandRuleIds.has(wire.bandRuleId))),
	);

	const calmBgOpacity = $derived(backgroundWires.length > 60 ? 0.64 : 0.56);

	const activeBgOpacity = $derived(backgroundWires.length > 36 ? 0.46 : 0.50);

	const staticWires = $derived(model.inactiveWires);

	const staticCurveWires = $derived(staticWires.filter((wire) => !wire.isBus));

	const staticBusWires = $derived(staticWires.filter((wire) => Boolean(wire.isBus)));

	function backgroundWireStroke(wire: StageWire): string {
		if (wire.color) return wire.color;
		return 'var(--m-wire-strong)';
	}

	function backgroundWireWidthFor(wire: StageWire): number {
		return wire.isBus ? 1.25 : 1.2;
	}

	const staticWireWidth = $derived(
		staticWires.length > 56 ? 1.35 : staticWires.length > 16 ? 1.45 : 1.55,
	);

	const staticWireOpacity = $derived(
		staticWires.length > 56 ? 0.88 : staticWires.length > 16 ? 0.90 : 0.92,
	);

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

	function collectDogActorRefs(node: SVGGElement): DogActorDomRefs {
		const qLeg = (leg: 'bh' | 'bf' | 'fh' | 'ff'): DogLegDomRefs => ({
			fill: node.querySelector<SVGPathElement>(`[data-dog-leg="${leg}-fill"]`),
			stroke: node.querySelector<SVGPathElement>(`[data-dog-leg="${leg}-stroke"]`),
			crease: node.querySelector<SVGPathElement>(`[data-dog-leg="${leg}-crease"]`),
			toe: node.querySelector<SVGPathElement>(`[data-dog-leg="${leg}-toe"]`),
		});
		const qCrabPoses = (layer: 'nocup' | 'cup'): CrabPoseDomRefs => ({
			idle: node.querySelector<SVGImageElement>(`[data-crab-sprite="${layer}-idle"]`),
			walk1: node.querySelector<SVGImageElement>(`[data-crab-sprite="${layer}-walk1"]`),
			walk2: node.querySelector<SVGImageElement>(`[data-crab-sprite="${layer}-walk2"]`),
		});
		return {
			actor: node,
			bodyRig: node.querySelector<SVGGElement>('[data-dog-part="body-rig"]'),
			head: node.querySelector<SVGGElement>('[data-dog-part="head"]'),
			ear: node.querySelector<SVGGElement>('[data-dog-part="ear"]'),
			tail: node.querySelector<SVGGElement>('[data-dog-part="tail"]'),
			meat: node.querySelector<SVGGElement>('[data-dog-meat]'),
			shadow: node.querySelector<SVGEllipseElement>('[data-dog-part="shadow"]'),
			bh: qLeg('bh'),
			bf: qLeg('bf'),
			fh: qLeg('fh'),
			ff: qLeg('ff'),
			crabShadow: node.querySelector<SVGEllipseElement>('[data-crab-part="shadow"]'),
			crabNocup: node.querySelector<SVGGElement>('[data-crab-layer="nocup"]'),
			crabCup: node.querySelector<SVGGElement>('[data-crab-layer="cup"]'),
			crabNocupPoses: qCrabPoses('nocup'),
			crabCupPoses: qCrabPoses('cup'),
		};
	}

	function registerDogActor(
		node: SVGGElement,
		params: { runId: number; dogStyle: ConnectionDogStyle },
	) {
		let current = params;
		dogActorRefs.set(current.runId, collectDogActorRefs(node));
		return {
			update(next: { runId: number; dogStyle: ConnectionDogStyle }) {
				if (next.runId !== current.runId) {
					dogActorRefs.delete(current.runId);
				}
				current = next;
				dogActorRefs.set(current.runId, collectDogActorRefs(node));
			},
			destroy() {
				dogActorRefs.delete(current.runId);
			},
		};
	}

	function registerRunningWire(node: SVGPathElement, edgeKey: string) {
		runningWireEls.set(edgeKey, node);
		return {
			update(nextKey: string) {
				if (nextKey !== edgeKey) {
					runningWireEls.delete(edgeKey);
					edgeKey = nextKey;
					runningWireEls.set(edgeKey, node);
				}
			},
			destroy() {
				runningWireEls.delete(edgeKey);
			},
		};
	}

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

	function inactiveWireStroke(wire: StageWire): string {
		if (wire.color) return wire.color;
		if (wire.kind === 'inactive-rose') return 'var(--m-wire-rose-soft)';
		if (wire.kind === 'inactive-strong') return 'var(--m-wire-strong)';
		return 'var(--m-wire-muted)';
	}

	function activeWireStroke(wire: StageWire): string {
		if (wire.color) return wire.color;
		if (wire.kind === 'active-app') return 'var(--m-wire-app)';
		if (wire.kind === 'active-relay') return 'var(--m-wire-relay)';
		return 'var(--m-blue)';
	}

	function cardNeedsTwoLines(card: StageColumnCard): boolean {
		if (card.width > 120) return false;
		if (card.label.includes('.') || card.label.length > 10) return true;
		if (
			card.iconId &&
			(card.label.length >= 9 || (card.label.length >= 8 && /[WMQ]/.test(card.label)) || card.count >= 10)
		) {
			return true;
		}
		return false;
	}

	function isReducedMotion(): boolean {
		return (
			typeof window !== 'undefined' &&
			typeof window.matchMedia === 'function' &&
			window.matchMedia('(prefers-reduced-motion: reduce)').matches
		);
	}

	function writeLegPaths(refs: DogLegDomRefs, paths: SkinnedLegPaths) {
		if (refs.fill) refs.fill.setAttribute('d', paths.fill);
		if (refs.stroke) refs.stroke.setAttribute('d', paths.stroke);
		if (refs.crease) refs.crease.setAttribute('d', paths.crease);
		if (refs.toe) refs.toe.setAttribute('d', paths.toe);
	}

	function clearAllStationGlows() {
		for (const el of stationCardEls.values()) {
			if (el.style.boxShadow) el.style.boxShadow = '';
		}
	}

	function applyAllRuns(nowMs: number): { droppedRunIds: number[]; needsTransition: boolean } {
		const reducedMotion = isReducedMotion();
		const droppedRunIds: number[] = [];
		let needsTransition = false;
		const glowByStation = new Map<string, number>();
		const dashOffsetByPath = new Map<string, { offset: string; moving: boolean }>();

		for (const run of runs) {
			const live = activeRunLayouts.byRunId.get(run.runId);
			let refs = dogActorRefs.get(run.runId);
			if (
				refs &&
				((refs.ear && !refs.ear.isConnected) ||
					(refs.crabCup && !refs.crabCup.isConnected) ||
					(dogStyle === 'crab' && !refs.crabCup) ||
					(dogStyle !== 'crab' && !refs.bodyRig))
			) {
				refs = collectDogActorRefs(refs.actor);
				dogActorRefs.set(run.runId, refs);
			}

			if (!live) {
				droppedRunIds.push(run.runId);
				if (refs) refs.actor.setAttribute('opacity', '0');
				continue;
			}

			const motion = evaluateStageRunMotion(run, nowMs, { reducedMotion });
			const frame =
				run.phase === 'waiting'
					? computeStageAnimationFrame(live.segments, 'waiting', 0, dogStyle, {
							reducedMotion,
							waitElapsedMs: nowMs - run.phaseStartedAtMs,
						})
					: computeStageAnimationFrame(
							live.segments,
							run.phase,
							motion.progress,
							dogStyle,
							{ reducedMotion },
						);

			if (frame.phaseDone) {
				needsTransition = true;
			}

			const isMoving = run.phase !== 'waiting' && !frame.done;
			if (!frame.done) {
				for (const pathKey of live.pathKeys) {
					const existing = dashOffsetByPath.get(pathKey);
					if (!existing || isMoving || !existing.moving) {
						dashOffsetByPath.set(pathKey, { offset: frame.dashOffset, moving: isMoving });
					}
				}

				for (let i = 0; i < live.stationIds.length; i += 1) {
					const glow = frame.stationGlows[i] ?? 0;
					if (glow > 0.01) {
						const stationId = live.stationIds[i];
						const prev = glowByStation.get(stationId) ?? 0;
						if (glow > prev) glowByStation.set(stationId, glow);
					}
				}
			}

			if (!refs) continue;
			refs.actor.setAttribute('data-speed-multiplier', motion.speedMultiplier.toFixed(3));
			refs.actor.setAttribute('data-segment-duration-ms', String(motion.segmentDurationMs));
			refs.actor.setAttribute(
				'data-effective-rate-bps',
				motion.effectiveRateBps !== null ? String(Math.round(motion.effectiveRateBps)) : '',
			);
			refs.actor.setAttribute(
				'data-leg-progress',
				run.phase === 'waiting'
					? '0.000'
					: Math.max(0, Math.min(1, motion.progress)).toFixed(3),
			);
			refs.actor.setAttribute('data-gait-phase', frame.gaitPhaseRad.toFixed(3));
			if (refs.meat) {
				refs.meat.setAttribute('opacity', frame.hasMeat ? '1' : '0');
			}

			if (frame.showDog && frame.crab) {
				refs.actor.setAttribute('opacity', frame.opacity.toFixed(3));
				refs.actor.setAttribute('transform', frame.actorTransform);
				refs.actor.setAttribute('data-crab-cup', frame.crab.hasCup ? 'true' : 'false');
				refs.actor.setAttribute('data-crab-pose', frame.crab.pose);

				if (refs.crabNocup) refs.crabNocup.setAttribute('opacity', frame.crab.hasCup ? '0' : '1');
				if (refs.crabCup) refs.crabCup.setAttribute('opacity', frame.crab.hasCup ? '1' : '0');
				if (refs.crabShadow) {
					refs.crabShadow.setAttribute('rx', frame.crab.hasCup ? '10.8' : '8.6');
					refs.crabShadow.setAttribute('fill-opacity', frame.crab.hasCup ? '0.13' : '0.12');
				}

				const activePoses = frame.crab.hasCup ? refs.crabCupPoses : refs.crabNocupPoses;
				if (activePoses.idle) {
					activePoses.idle.setAttribute('opacity', frame.crab.pose === 'idle' ? '1' : '0');
				}
				if (activePoses.walk1) {
					activePoses.walk1.setAttribute('opacity', frame.crab.pose === 'walk1' ? '1' : '0');
				}
				if (activePoses.walk2) {
					activePoses.walk2.setAttribute('opacity', frame.crab.pose === 'walk2' ? '1' : '0');
				}
			} else if (frame.showDog && frame.stride) {
				refs.actor.setAttribute('opacity', frame.opacity.toFixed(3));
				refs.actor.setAttribute('transform', frame.actorTransform);

				const {
					legs,
					bodyTransform,
					headTransform,
					earTransform,
					tailTransform,
					shadowRx,
					shadowOpacity,
				} = frame.stride;

				if (refs.bodyRig) refs.bodyRig.setAttribute('transform', bodyTransform);
				if (refs.head) refs.head.setAttribute('transform', headTransform);
				if (refs.ear) refs.ear.setAttribute('transform', earTransform);
				if (refs.tail) refs.tail.setAttribute('transform', tailTransform);
				if (refs.shadow) {
					refs.shadow.setAttribute('rx', shadowRx);
					refs.shadow.setAttribute('fill-opacity', shadowOpacity);
				}

				writeLegPaths(refs.bh, legs.bh);
				writeLegPaths(refs.bf, legs.bf);
				writeLegPaths(refs.fh, legs.fh);
				writeLegPaths(refs.ff, legs.ff);
			} else {
				refs.actor.setAttribute('opacity', '0');
				if (dogStyle === 'crab') {
					refs.actor.setAttribute('data-crab-cup', run.phase === 'returning' ? 'true' : 'false');
					if (refs.crabNocup) refs.crabNocup.setAttribute('opacity', run.phase === 'returning' ? '0' : '1');
					if (refs.crabCup) refs.crabCup.setAttribute('opacity', run.phase === 'returning' ? '1' : '0');
				}
			}
		}

		for (const [pathKey, el] of runningWireEls.entries()) {
			const entry = dashOffsetByPath.get(pathKey);
			if (entry !== undefined) {
				el.setAttribute('stroke-dashoffset', entry.offset);
			}
		}

		for (const [stationId, el] of stationCardEls.entries()) {
			const glow = glowByStation.get(stationId) ?? 0;
			if (glow <= 0.01) {
				if (el.style.boxShadow) el.style.boxShadow = '';
				continue;
			}
			el.style.boxShadow = `var(--m-stage-active-shadow), 0 0 0 ${(1 + 0.35 * glow).toFixed(2)}px rgb(var(--m-stage-active-ring-rgb) / ${(0.28 + 0.16 * glow).toFixed(3)})`;
		}

		return { droppedRunIds, needsTransition };
	}

	function shouldContinueAnimating(currentRuns: readonly StageAnimationRun[]): boolean {
		if (currentRuns.length === 0) return false;
		if (isReducedMotion() && currentRuns.every((run) => run.phase === 'waiting')) {
			return false;
		}
		return true;
	}

	let mounted = false;
	let rafId: number | null = null;

	function stopLoop() {
		if (rafId !== null) {
			cancelAnimationFrame(rafId);
			rafId = null;
		}
	}

	function tick() {
		rafId = null;
		if (!mounted) return;
		if (typeof document !== 'undefined' && document.visibilityState === 'hidden') {
			clearAllStationGlows();
			return;
		}
		if (runs.length === 0) {
			clearAllStationGlows();
			return;
		}
		const nowMs = typeof performance !== 'undefined' ? performance.now() : Date.now();
		const { droppedRunIds, needsTransition } = applyAllRuns(nowMs);
		if (droppedRunIds.length > 0 || needsTransition) {
			onStageTransitions?.({ nowMs, droppedRunIds });
		}
		if (shouldContinueAnimating(runs)) {
			rafId = requestAnimationFrame(tick);
		} else if (runs.length === 0) {
			clearAllStationGlows();
		}
	}

	function ensureLoop() {
		if (!mounted || rafId !== null || !shouldContinueAnimating(runs)) return;
		if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
		rafId = requestAnimationFrame(tick);
	}

	onMount(() => {
		mounted = true;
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

		const onVisibility = () => {
			if (document.visibilityState === 'visible') {
				if (shouldContinueAnimating(runs)) ensureLoop();
			} else {
				stopLoop();
				clearAllStationGlows();
			}
		};

		document.addEventListener('visibilitychange', onVisibility);
		if (runs.length > 0) {
			const nowMs = typeof performance !== 'undefined' ? performance.now() : Date.now();
			const { droppedRunIds, needsTransition } = applyAllRuns(nowMs);
			if (droppedRunIds.length > 0 || needsTransition) {
				queueMicrotask(() => onStageTransitions?.({ nowMs, droppedRunIds }));
			}
			if (shouldContinueAnimating(runs)) {
				ensureLoop();
			}
		}

		return () => {
			mounted = false;
			document.removeEventListener('visibilitychange', onVisibility);
			stopLoop();
			clearAllStationGlows();
			ro?.disconnect();
		};
	});

	$effect(() => {
		const currentRuns = runs;
		void dogStyle;
		void model;
		untrack(() => {
			if (!mounted) return;
			if (currentRuns.length === 0) {
				stopLoop();
				clearAllStationGlows();
				return;
			}
			const nowMs = typeof performance !== 'undefined' ? performance.now() : Date.now();
			const { droppedRunIds, needsTransition } = applyAllRuns(nowMs);
			if (droppedRunIds.length > 0 || needsTransition) {
				queueMicrotask(() => onStageTransitions?.({ nowMs, droppedRunIds }));
			}
			if (shouldContinueAnimating(currentRuns)) {
				ensureLoop();
			} else {
				stopLoop();
			}
		});
	});
</script>

<div
	bind:this={stageEl}
	data-connections-dog-stage=""
	data-dog-style={dogStyle}
	data-active-dog-count={runs.length}
	data-waiting-dog-count={waitingRunCount}
	data-stage-height={model.height}
	data-route-count={model.routeCount}
	data-chained-layout={model.isChainedLayout ? 'true' : 'false'}
	data-rule-banded={model.isRuleBanded ? 'true' : 'false'}
	data-has-static-exit={model.hasStaticExit ? 'true' : 'false'}
	style="height: {model.height}px;"
	class="relative overflow-hidden rounded-[22px] border-[0.5px] border-[var(--m-stage-card-border)] bg-[var(--m-stage-bg)] {model.isChainedLayout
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
		{#if hasForegroundRoutes}
			<!-- Receded background relationship wires stay colored & uniform (group opacity prevents bus alpha stacking) -->
			{#if calmBackgroundWires.length > 0}
				<g data-stage-wire-group="background-calm" opacity={calmBgOpacity}>
					{#each calmBackgroundWires as wire (wire.id)}
						<path
							data-stage-wire="background"
							data-wire-bus={wire.isBus ? 'true' : undefined}
							data-wire-id={wire.edgeKey ?? wire.id}
							data-route-key={wire.routeKey}
							data-route-color={wire.color}
							data-effective-opacity={calmBgOpacity}
							d={wire.d}
							stroke={backgroundWireStroke(wire)}
							stroke-width={backgroundWireWidthFor(wire)}
							stroke-linecap="round"
							stroke-linejoin="round"
						/>
					{/each}
				</g>
			{/if}
			{#if activeCorridorBackgroundWires.length > 0}
				<g data-stage-wire-group="background-active" opacity={activeBgOpacity}>
					{#each activeCorridorBackgroundWires as wire (wire.id)}
						<path
							data-stage-wire="background"
							data-wire-bus={wire.isBus ? 'true' : undefined}
							data-wire-id={wire.edgeKey ?? wire.id}
							data-route-key={wire.routeKey}
							data-route-color={wire.color}
							data-effective-opacity={activeBgOpacity}
							d={wire.d}
							stroke={backgroundWireStroke(wire)}
							stroke-width={backgroundWireWidthFor(wire)}
							stroke-linecap="round"
							stroke-linejoin="round"
						/>
					{/each}
				</g>
			{/if}
		{:else}
			<!-- Static mode: traceable route-colored curves + crisp uniform Metro-Bus rails -->
			{#each staticCurveWires as wire (wire.id)}
				{#if (wire.orderIndex ?? 0) > 0 || staticWires.length <= 24}
					<path
						data-stage-wire="halo"
						d={wire.d}
						stroke="var(--m-stage-bg)"
						stroke-width={staticWireWidth + 1.5}
						opacity="0.74"
						stroke-linecap="round"
					/>
				{/if}
				<path
					data-stage-wire="base"
					data-wire-id={wire.edgeKey ?? wire.id}
					data-route-key={wire.routeKey}
					data-route-color={wire.color}
					d={wire.d}
					stroke={inactiveWireStroke(wire)}
					stroke-width={staticWireWidth}
					opacity={staticWireOpacity}
					stroke-linecap="round"
				/>
			{/each}
			{#if staticBusWires.length > 0}
				<g data-stage-wire-group="static-bus" opacity={staticWireOpacity}>
					{#each staticBusWires as wire (wire.id)}
						<path
							data-stage-wire="base"
							data-wire-bus="true"
							data-wire-id={wire.edgeKey ?? wire.id}
							data-route-key={wire.routeKey}
							data-route-color={wire.color}
							d={wire.d}
							stroke={inactiveWireStroke(wire)}
							stroke-width={Math.min(1.35, staticWireWidth)}
							stroke-linecap="round"
							stroke-linejoin="round"
						/>
					{/each}
				</g>
			{/if}
		{/if}

		{#each focusedOnlyWires as wire (wire.id)}
			<path
				data-stage-wire="focused-halo"
				d={wire.d}
				stroke="var(--m-stage-bg)"
				stroke-width="3.4"
				opacity="0.78"
				stroke-linecap="round"
			/>
			<path
				data-stage-wire="focused"
				data-wire-id={wire.edgeKey ?? wire.id}
				data-route-key={wire.routeKey}
				data-route-color={wire.color}
				d={wire.d}
				stroke={activeWireStroke(wire)}
				stroke-width="1.85"
				stroke-dasharray="4.2 3.2"
				stroke-linecap="round"
			/>
		{/each}

		{#each focusedOnlyBridges as bridge (bridge.id)}
			<path
				data-stage-wire="focused-bridge"
				data-wire-id={bridge.edgeKey ?? bridge.id}
				data-route-key={bridge.routeKey}
				data-route-color={bridge.color}
				d={bridge.d}
				stroke={activeWireStroke(bridge)}
				stroke-width="2.0"
				stroke-dasharray="4.2 3.2"
				stroke-linecap="round"
			/>
		{/each}

		{#each runningWires as entry (entry.pathKey)}
			<path
				data-stage-wire="running-halo"
				d={entry.wire.d}
				stroke="var(--m-stage-bg)"
				stroke-width="3.8"
				opacity="0.86"
				stroke-linecap="round"
			/>
			<path
				use:registerRunningWire={entry.pathKey}
				data-stage-wire="running"
				data-wire-id={entry.edgeKey}
				data-route-key={entry.routeKey}
				data-route-color={entry.color}
				d={entry.wire.d}
				stroke={entry.color}
				stroke-width="2.1"
				stroke-dasharray="4.4 3.2"
				stroke-linecap="round"
			/>
		{/each}

		{#each runningBridges as entry (entry.pathKey)}
			<path
				use:registerRunningWire={entry.pathKey}
				data-stage-wire="running-bridge"
				data-wire-id={entry.edgeKey}
				data-route-key={entry.routeKey}
				data-route-color={entry.color}
				d={entry.wire.d}
				stroke={entry.color}
				stroke-width="2.2"
				stroke-dasharray="4.4 3.2"
				stroke-linecap="round"
			/>
		{/each}
	</svg>

	<!-- Articulated dogs & teacup crab: outbound -> visible destination wait -> return on real download data -> repeat while still transferring (z-2, behind card edges, above wires) -->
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
			<filter id="znet-crab-soft-shadow" x="-24%" y="-24%" width="148%" height="148%">
				<feDropShadow dx="0" dy="0.55" stdDeviation="0.55" flood-color="#3A2B1F" flood-opacity="0.14" />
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

		{#each runs as run (run.runId)}
			<g
				use:registerDogActor={{ runId: run.runId, dogStyle }}
				data-dog-actor=""
				data-dog-run-id={run.runId}
				data-flow-id={run.flowId}
				data-run-phase={run.phase}
				data-trip-count={run.tripCount}
				data-return-ready={run.returnReady ? 'true' : 'false'}
				data-continue-transferring={run.continueTransferring ? 'true' : 'false'}
				data-speed-multiplier={run.speedMultiplier.toFixed(3)}
				data-segment-duration-ms={run.lockedSegmentDurationMs}
				data-effective-rate-bps={run.effectiveRateBps !== null ? String(Math.round(run.effectiveRateBps)) : ''}
				data-waiting-station={run.phase === 'waiting'
					? run.stationIds[run.stationIds.length - 1]
					: undefined}
				data-route-stations={run.stationIds.join('|')}
				opacity="0"
				transform="translate(0, 0)"
			>
				{#if isCrab}
					<ellipse
						data-crab-part="shadow"
						cx="0"
						cy="1.0"
						rx="8.6"
						ry="1.25"
						fill="#2C221A"
						fill-opacity="0.12"
					/>
					<!-- Outbound: cup-less orange-red hermit crab walking along request route -->
					<g data-crab-layer="nocup" opacity="1" filter="url(#znet-crab-soft-shadow)">
						<g transform="translate(0, 0.8) scale(0.125) translate(-168, -248)">
							<image
								data-crab-sprite="nocup-idle"
								href={crabNocupIdleImg}
								x="0"
								y="0"
								width="280"
								height="260"
								opacity="1"
								preserveAspectRatio="none"
							/>
							<image
								data-crab-sprite="nocup-walk1"
								href={crabNocupWalk1Img}
								x="0"
								y="0"
								width="280"
								height="260"
								opacity="0"
								preserveAspectRatio="none"
							/>
							<image
								data-crab-sprite="nocup-walk2"
								href={crabNocupWalk2Img}
								x="0"
								y="0"
								width="280"
								height="260"
								opacity="0"
								preserveAspectRatio="none"
							/>
						</g>
					</g>
					<!-- Return: hermit crab carrying the lying cream blue-and-white teacup -->
					<g data-crab-layer="cup" opacity="0" filter="url(#znet-crab-soft-shadow)">
						<g transform="translate(0, 0.8) scale(0.11071) translate(-136, -248)">
							<image
								data-crab-sprite="cup-idle"
								href={crabCupIdleImg}
								x="0"
								y="0"
								width="280"
								height="260"
								opacity="1"
								preserveAspectRatio="none"
							/>
							<image
								data-crab-sprite="cup-walk1"
								href={crabCupWalk1Img}
								x="0"
								y="0"
								width="280"
								height="260"
								opacity="0"
								preserveAspectRatio="none"
							/>
							<image
								data-crab-sprite="cup-walk2"
								href={crabCupWalk2Img}
								x="0"
								y="0"
								width="280"
								height="260"
								opacity="0"
								preserveAspectRatio="none"
							/>
						</g>
					</g>
				{:else}
					<g transform="scale(0.55) translate(-28.1, -41.5)">
					<ellipse data-dog-part="shadow" cx="23.5" cy="42.1" rx="11.5" ry="1.35" fill="#1C1C1E" fill-opacity="0.10" />

					<g data-dog-part="body-rig" filter="url(#znet-dog-soft-shadow)" transform="translate(0, 0)">
						<!-- 1. Far articulated hind leg -->
						<g>
							<path data-dog-leg="bh-fill" d="" fill="url(#znet-far-leg-grad)" />
							<path data-dog-leg="bh-stroke" d="" fill="none" stroke={palette.farStroke} stroke-width={palette.farStrokeWidth} stroke-linecap="round" stroke-linejoin="round" />
							<path data-dog-leg="bh-crease" d="" fill="none" stroke={palette.farCrease} stroke-width={palette.farCreaseWidth} stroke-linecap="round" opacity={palette.farCreaseOpacity} />
							<path data-dog-leg="bh-toe" d="" fill="none" stroke={palette.farToe} stroke-width={palette.farToeWidth} stroke-linecap="round" />
						</g>

						<!-- 2. Far articulated front leg -->
						<g>
							<path data-dog-leg="bf-fill" d="" fill="url(#znet-far-leg-grad)" />
							<path data-dog-leg="bf-stroke" d="" fill="none" stroke={palette.farStroke} stroke-width={palette.farStrokeWidth} stroke-linecap="round" stroke-linejoin="round" />
							<path data-dog-leg="bf-crease" d="" fill="none" stroke={palette.farCrease} stroke-width={palette.farCreaseWidth} stroke-linecap="round" opacity={palette.farCreaseOpacity} />
							<path data-dog-leg="bf-toe" d="" fill="none" stroke={palette.farToe} stroke-width={palette.farToeWidth} stroke-linecap="round" />
						</g>

						<!-- 3. Upward-curving puppy tail -->
						<g data-dog-part="tail" transform="translate(12.4, 20.8)">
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
							<path data-dog-leg="fh-fill" d="" fill={palette.nearLegFill} />
							<path data-dog-leg="fh-stroke" d="" fill="none" stroke={palette.nearStroke} stroke-width={palette.nearStrokeWidth} stroke-linecap="round" stroke-linejoin="round" />
							<path data-dog-leg="fh-crease" d="" fill="none" stroke={palette.nearCrease} stroke-width={palette.nearCreaseWidth} stroke-linecap="round" opacity={palette.nearCreaseOpacity} />
							<path data-dog-leg="fh-toe" d="" fill="none" stroke={palette.nearToe} stroke-width={palette.nearToeWidth} stroke-linecap="round" />
						</g>

						<!-- 6. Near articulated front leg -->
						<g>
							<path data-dog-leg="ff-fill" d="" fill={palette.nearLegFill} />
							<path data-dog-leg="ff-stroke" d="" fill="none" stroke={palette.nearStroke} stroke-width={palette.nearStrokeWidth} stroke-linecap="round" stroke-linejoin="round" />
							<path data-dog-leg="ff-crease" d="" fill="none" stroke={palette.nearCrease} stroke-width={palette.nearCreaseWidth} stroke-linecap="round" opacity={palette.nearCreaseOpacity} />
							<path data-dog-leg="ff-toe" d="" fill="none" stroke={palette.nearToe} stroke-width={palette.nearToeWidth} stroke-linecap="round" />
						</g>

						<!-- 7. Seamless Neck + Puppy Head + Broad Soft Drop-Ear + Horizontal Bone -->
						<g data-dog-part="head" transform="translate(30.2, 20.0)">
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

								<g data-dog-meat="" opacity="0">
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
								<g data-dog-part="ear" transform="translate(2.0, -12.0)">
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
									<g data-dog-part="ear" transform="translate(2.4, -11.7)">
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
									<g data-dog-part="ear" transform="translate(2.5, -11.6)">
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
				{/if}
			</g>
		{/each}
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
			data-stage-card-id={card.id}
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
		{@const traversed = traversedCardIds.has(card.id)}
		<button
			use:registerStationCard={card.id}
			data-slot="surface-button"
			data-mobile-compact=""
			data-stage-card="rule"
			data-stage-card-id={card.id}
			data-active={card.active ? 'true' : 'false'}
			data-route-traversed={traversed ? 'true' : 'false'}
			type="button"
			onclick={() => onSelectFocus?.({ column: 'rule', id: card.id })}
			style="left: {card.x}px; top: {card.y}px; width: {card.width}px; height: {card.height}px;{traversed
				? ' background-color: color-mix(in srgb, var(--m-stage-card) 68%, transparent);'
				: ''}"
			class="absolute z-[3] flex flex-col items-center justify-center gap-[3px] overflow-hidden rounded-[16px] border-[0.5px] bg-[var(--m-stage-card)] px-[4px] text-center transition-shadow focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue {card.active
				? 'border-[var(--m-stage-active-border)] shadow-[var(--m-stage-active-shadow)]'
				: 'border-[var(--m-stage-card-border)] shadow-[var(--m-stage-card-shadow)]'}"
		>
			<span
				style={traversed ? 'text-shadow: 0 0 7px var(--m-stage-card), 0 0 3px var(--m-stage-card), 0 0 1px var(--m-stage-card);' : undefined}
				class="max-w-full truncate font-medium text-m-text {card.label.length > 5 ? 'text-[11px] leading-[14px]' : 'text-[12.5px] leading-[16px]'}"
			>
				{card.label}
			</span>
			<span
				style={traversed ? 'text-shadow: 0 0 6px var(--m-stage-card), 0 0 3px var(--m-stage-card), 0 0 1px var(--m-stage-card);' : undefined}
				class="font-num tnum whitespace-nowrap text-[10px] leading-[12px] text-m-muted"
			>
				{card.count} 个连接
			</span>
		</button>
	{/each}

	<!-- Optional relay column for chained proxy routes (smaller badge, no count, no redundant "中转" text) -->
	{#each model.relays as card (card.id)}
		{@const traversed = traversedCardIds.has(card.id)}
		<button
			use:registerStationCard={card.id}
			data-slot="surface-button"
			data-mobile-compact=""
			data-stage-card="relay"
			data-stage-card-id={card.id}
			data-active={card.active ? 'true' : 'false'}
			data-route-traversed={traversed ? 'true' : 'false'}
			type="button"
			onclick={() => onSelectFocus?.({ column: 'relay', id: card.id })}
			style="left: {card.x}px; top: {card.y}px; width: {card.width}px; height: {card.height}px;{traversed
				? ' background-color: color-mix(in srgb, var(--m-stage-card) 68%, transparent);'
				: ''}"
			class="absolute z-[3] flex flex-col items-center justify-center gap-[3px] overflow-hidden rounded-[14px] border-[0.5px] bg-[var(--m-stage-card)] px-[3px] py-[5px] text-center transition-shadow focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-m-blue {card.active
				? 'border-[var(--m-stage-active-border)] shadow-[var(--m-stage-active-shadow)]'
				: 'border-[var(--m-stage-card-border)] shadow-[var(--m-stage-app-shadow)]'}"
		>
			<RegionBadge name={card.rawNodeName ?? card.label} size="relay" />
			<span
				style={traversed ? 'text-shadow: 0 0 6px var(--m-stage-card), 0 0 3px var(--m-stage-card), 0 0 1px var(--m-stage-card);' : undefined}
				class="max-w-full truncate text-[11px] leading-[14px] font-semibold text-m-text"
			>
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
				data-stage-card-id={card.id}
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
				data-stage-card-id={card.id}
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
				</span>
			</button>
		{/if}
	{/each}
</div>
