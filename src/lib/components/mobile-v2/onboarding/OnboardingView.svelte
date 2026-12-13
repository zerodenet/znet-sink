<script lang="ts" module>
	import type { ProxyMode } from '$lib/types/gui-api';

	export type OnboardingImportTab = 'remote' | 'local';
	export type OnboardingTabId = 'home' | 'nodes' | 'connections';
	export type TourTargetId =
		| 'profile'
		| 'mode'
		| 'node-probe'
		| 'node-select'
		| 'system-proxy'
		| 'power'
		| 'connections';
	export type TourInteractiveKind =
		| 'import'
		| 'mode'
		| 'probe'
		| 'passthrough'
		| 'system-proxy'
		| 'power'
		| 'none';

	export interface TourStepMeta {
		step: number;
		tab: OnboardingTabId;
		target: TourTargetId;
		shape: 'rect' | 'circle';
		pad: number;
		radius: number;
		lineStyle: 'straight' | 'curve';
		interactive: TourInteractiveKind;
		maxHeightRatio?: number;
	}

	/**
	 * Plan A — Mode 1: No profile imported yet (4-step Home-only preview).
	 * Steps 3 and 4 are strictly read-only so users never hit missing-profile errors
	 * or premature VPN permission dialogs while browsing.
	 */
	export const PREVIEW_TOUR_STEPS: readonly TourStepMeta[] = [
		{
			step: 1,
			tab: 'home',
			target: 'profile',
			shape: 'rect',
			pad: 6,
			radius: 24,
			lineStyle: 'straight',
			interactive: 'import',
		},
		{
			step: 2,
			tab: 'home',
			target: 'mode',
			shape: 'rect',
			pad: 6,
			radius: 15,
			lineStyle: 'straight',
			interactive: 'mode',
		},
		{
			step: 3,
			tab: 'home',
			target: 'system-proxy',
			shape: 'rect',
			pad: 6,
			radius: 20,
			lineStyle: 'straight',
			interactive: 'none',
		},
		{
			step: 4,
			tab: 'home',
			target: 'power',
			shape: 'circle',
			pad: 12,
			radius: 62,
			lineStyle: 'curve',
			interactive: 'none',
		},
	];

	/**
	 * Plan A — Mode 2: Profile imported (7-step cross-tab interactive follow-through).
	 */
	export const INTERACTIVE_TOUR_STEPS: readonly TourStepMeta[] = [
		{
			step: 1,
			tab: 'home',
			target: 'profile',
			shape: 'rect',
			pad: 6,
			radius: 24,
			lineStyle: 'straight',
			interactive: 'import',
		},
		{
			step: 2,
			tab: 'home',
			target: 'mode',
			shape: 'rect',
			pad: 6,
			radius: 15,
			lineStyle: 'straight',
			interactive: 'mode',
		},
		{
			step: 3,
			tab: 'nodes',
			target: 'node-probe',
			shape: 'circle',
			pad: 8,
			radius: 22,
			lineStyle: 'straight',
			interactive: 'probe',
		},
		{
			step: 4,
			tab: 'nodes',
			target: 'node-select',
			shape: 'rect',
			pad: 6,
			radius: 16,
			lineStyle: 'straight',
			interactive: 'passthrough',
			maxHeightRatio: 0.44,
		},
		{
			step: 5,
			tab: 'home',
			target: 'system-proxy',
			shape: 'rect',
			pad: 6,
			radius: 20,
			lineStyle: 'straight',
			interactive: 'system-proxy',
		},
		{
			step: 6,
			tab: 'home',
			target: 'power',
			shape: 'circle',
			pad: 12,
			radius: 62,
			lineStyle: 'curve',
			interactive: 'power',
		},
		{
			step: 7,
			tab: 'connections',
			target: 'connections',
			shape: 'rect',
			pad: 6,
			radius: 22,
			lineStyle: 'straight',
			interactive: 'none',
			maxHeightRatio: 0.44,
		},
	];

	export function resolveTourSteps(hasProfiles: boolean): readonly TourStepMeta[] {
		return hasProfiles ? INTERACTIVE_TOUR_STEPS : PREVIEW_TOUR_STEPS;
	}

	const MODE_HIT_OPTIONS: readonly { mode: ProxyMode; label: string }[] = [
		{ mode: 'rule', label: '切换为规则模式' },
		{ mode: 'global', label: '切换为全局模式' },
		{ mode: 'direct', label: '切换为直连模式' },
	];
</script>

<script lang="ts">
	import { onMount } from 'svelte';

	let {
		hasProfiles = false,
		isConnected = false,
		vpnSupported = false,
		systemProxyEnabled = false,
		probeRunning = false,
		inlineStatusHint = null,
		stepIndex = 0,
		onStepIndexChange,
		onStepTabChange,
		onActiveTargetChange,
		onSelectMode,
		onTriggerProbe,
		onToggleSystemProxy,
		onTogglePower,
		onComplete,
		onStartImport,
	}: {
		hasProfiles?: boolean;
		isConnected?: boolean;
		vpnSupported?: boolean;
		systemProxyEnabled?: boolean;
		probeRunning?: boolean;
		inlineStatusHint?: string | null;
		stepIndex?: number;
		onStepIndexChange?: (nextIndex: number) => void;
		onStepTabChange?: (tab: OnboardingTabId) => void;
		onActiveTargetChange?: (target: TourTargetId | null) => void;
		onSelectMode?: (mode: ProxyMode) => void;
		onTriggerProbe?: () => void;
		onToggleSystemProxy?: () => void;
		onTogglePower?: () => void;
		onComplete: () => void;
		onStartImport: (tab: OnboardingImportTab) => void;
	} = $props();

	let overlayEl = $state<HTMLDivElement | null>(null);
	let cardHeight = $state(188);
	let stageWidth = $state(412);
	let stageHeight = $state(915);
	let measuredTarget = $state<{ x: number; y: number; w: number; h: number } | null>(null);

	const activeSteps = $derived(resolveTourSteps(hasProfiles));
	const totalSteps = $derived(activeSteps.length);
	const clampedStepIndex = $derived(Math.max(0, Math.min(stepIndex, totalSteps - 1)));
	const currentStep = $derived(activeSteps[clampedStepIndex]);
	const isPreviewMode = $derived(!hasProfiles);
	const isFirstStep = $derived(clampedStepIndex === 0);
	const isLastStep = $derived(clampedStepIndex === totalSteps - 1);

	const stepTitle = $derived.by(() => {
		switch (currentStep.target) {
			case 'profile':
				return '添加或切换配置';
			case 'mode':
				return '按场景切换分流模式';
			case 'node-probe':
				return '测试网络节点';
			case 'node-select':
				return '选择可用节点';
			case 'system-proxy':
				return isPreviewMode ? '系统代理与 TUN 模式' : '开启系统代理';
			case 'power':
				return isConnected ? '轻点开关控制连接' : '打开开关开始连接';
			case 'connections':
				return '查看活动连接';
		}
	});

	const stepBody = $derived.by(() => {
		switch (currentStep.target) {
			case 'profile':
				return hasProfiles
					? '轻点订阅卡片可定位当前节点。在节点页点加号，可导入订阅或本地配置。'
					: '轻点上方「导入配置」添加订阅或本地文件，导入后将自动带你完成测速与连接；也可先点下一步预览。';
			case 'mode':
				return isPreviewMode
					? '规则自动分流、全局代理全部流量、直连不经代理。现在可轻点上方分段条预览切换效果。'
					: '规则自动分流、全局代理全部流量、直连不经代理，直接点选上方分段条即可切换。';
			case 'node-probe':
				return probeRunning
					? '正在直连测试所有节点延迟，顶部已实时展示测速进度；也可点下一步继续。'
					: '轻点右上角闪电按钮即可直连测试所有节点延迟（无需先开开关），顶部会实时显示测速进度。';
			case 'node-select':
				return '直接点选高亮区域内延迟较低的节点即可切换，点分组右侧箭头可进入分组详情。';
			case 'system-proxy':
				if (isPreviewMode) {
					return '导入配置后，可在这里开启系统代理或 TUN 模式接管设备流量。';
				}
				return systemProxyEnabled
					? '系统代理已开启；轻点此处可按需关闭，或结合右侧 TUN 模式接管设备流量。'
					: '轻点此处可直接开启系统代理（或按需开启右侧 TUN 模式），让应用流量经过代理通道。';
			case 'power':
				if (isPreviewMode) {
					return '导入配置并选好节点后，轻点这里一键启动连接。';
				}
				if (isConnected) {
					return '代理已连接并开始计时；再次轻点大圆开关即可随时断开连接。';
				}
				return vpnSupported
					? '轻点大圆开关即可一键启动代理连接，连接成功后开关将点亮并开始计时。'
					: '轻点大圆开关即可开启或断开本地代理服务。';
			case 'connections':
				return '在这里可实时查看活动连接、流量走向、应用分布与分流命中规则。';
		}
	});

	function setStepIndex(next: number) {
		const bounded = Math.max(0, Math.min(next, totalSteps - 1));
		onStepIndexChange?.(bounded);
	}

	function getFallbackTargetRect(
		target: TourTargetId,
		w: number,
		h: number,
	): { x: number; y: number; w: number; h: number } {
		if (target === 'power') {
			return w < 360
				? { x: w - 124, y: 37, w: 84, h: 84 }
				: { x: w - 145, y: 38, w: 100, h: 100 };
		}
		if (target === 'mode') {
			const top = hasProfiles ? 260 : 328;
			return { x: 16, y: top, w: Math.max(200, w - 32), h: 41 };
		}
		if (target === 'system-proxy') {
			const top = hasProfiles ? 314 : 382;
			return { x: 16, y: top, w: Math.max(120, Math.floor((w - 42) / 2)), h: 74 };
		}
		if (target === 'node-probe') {
			return { x: Math.max(16, w - 138), y: 18, w: 32, h: 32 };
		}
		if (target === 'node-select') {
			return { x: 16, y: 170, w: Math.max(200, w - 32), h: Math.min(260, Math.round(h * 0.36)) };
		}
		if (target === 'connections') {
			return { x: 12, y: 66, w: Math.max(200, w - 24), h: Math.min(240, Math.round(h * 0.32)) };
		}
		return { x: 16, y: w < 360 ? 158 : 176, w: Math.max(200, w - 32), h: hasProfiles ? 72 : 140 };
	}

	function queryTargetElement(target: TourTargetId): HTMLElement | null {
		if (typeof document === 'undefined') return null;
		if (target === 'power') {
			return (
				document.querySelector<HTMLElement>(
					'[data-tour-target="power"] button[data-slot="surface-button"]',
				) ?? document.querySelector<HTMLElement>('[data-tour-target="power"]')
			);
		}
		return document.querySelector<HTMLElement>(`[data-tour-target="${target}"]`);
	}

	function measureActiveTarget() {
		if (!overlayEl) return;
		const overlayRect = overlayEl.getBoundingClientRect();
		if (overlayRect.width > 0 && overlayRect.height > 0) {
			stageWidth = overlayRect.width;
			stageHeight = overlayRect.height;
		}

		const el = queryTargetElement(currentStep.target);
		if (!el) {
			measuredTarget = null;
			return;
		}

		const rect = el.getBoundingClientRect();
		if (rect.width <= 0 || rect.height <= 0) {
			measuredTarget = null;
			return;
		}

		const next = {
			x: rect.left - overlayRect.left,
			y: rect.top - overlayRect.top,
			w: rect.width,
			h: rect.height,
		};
		if (!measuredTarget || next.x !== measuredTarget.x || next.y !== measuredTarget.y ||
			next.w !== measuredTarget.w || next.h !== measuredTarget.h) measuredTarget = next;
	}

	let rafId = 0;
	function scheduleMeasure() {
		if (rafId) return;
		rafId = window.requestAnimationFrame(() => {
			rafId = 0;
			measureActiveTarget();
		});
	}

	onMount(() => {
		scheduleMeasure();
		const ro = new ResizeObserver(scheduleMeasure);
		if (overlayEl) ro.observe(overlayEl);
		window.addEventListener('resize', scheduleMeasure);
		// Scroll does not bubble; capture observes nested page scrollers as well.
		window.addEventListener('scroll', scheduleMeasure, { capture: true, passive: true });

		return () => {
			if (rafId) window.cancelAnimationFrame(rafId);
			ro.disconnect();
			window.removeEventListener('resize', scheduleMeasure);
			window.removeEventListener('scroll', scheduleMeasure, true);
			onActiveTargetChange?.(null);
		};
	});

	$effect(() => {
		void isConnected;
		void systemProxyEnabled;
		void inlineStatusHint;
		scheduleMeasure();
	});

	// Keep parent tab, activeTarget signal, and double-rAF DOM rect measurement synced on every step change.
	$effect(() => {
		const step = currentStep;
		void hasProfiles;
		onActiveTargetChange?.(step.target);
		onStepTabChange?.(step.tab);
		if (typeof window === 'undefined') return;

		const ro = new ResizeObserver(scheduleMeasure);
		const layout = document.querySelector('[data-tour-layout]');
		let target: HTMLElement | null = null;
		let raf2 = 0;

		const attachAndMeasure = () => {
			const el = queryTargetElement(step.target);
			if (el && target !== el) {
				if (
					step.target === 'profile' ||
					step.target === 'power' ||
					step.target === 'connections' ||
					step.target === 'node-probe'
				) {
					const scrollContainer = el.closest('.overflow-y-auto');
					if (scrollContainer && scrollContainer.scrollTop > 0) {
						scrollContainer.scrollTop = 0;
					}
				} else if (step.target === 'system-proxy') {
					const bounds = el.getBoundingClientRect();
					const viewport = overlayEl?.getBoundingClientRect();
					if (viewport && (bounds.top - viewport.top < 12 || viewport.bottom - bounds.bottom < 22)) {
						el.scrollIntoView({ block: 'center', behavior: 'instant' });
					}
				} else {
					el.scrollIntoView({ block: 'nearest', behavior: 'instant' });
				}
			}
			target = el;
			ro.disconnect();
			if (layout) ro.observe(layout);
			// Observe preceding content that can move the target without resizing it.
			for (let node = el?.parentElement; node && node !== layout; node = node.parentElement) {
				ro.observe(node);
				for (const child of node.children) ro.observe(child);
				if (!layout?.contains(node)) break;
			}
			if (el) ro.observe(el);
			scheduleMeasure();
		};
		const mutations = new MutationObserver((records) => {
			if (records.some((record) => record.type === 'childList')) attachAndMeasure();
			else scheduleMeasure();
		});
		if (layout) mutations.observe(layout, { childList: true, subtree: true, attributes: true });

		const raf1 = window.requestAnimationFrame(() => {
			raf2 = window.requestAnimationFrame(() => {
				attachAndMeasure();
			});
		});
		return () => {
			window.cancelAnimationFrame(raf1);
			if (raf2) window.cancelAnimationFrame(raf2);
			mutations.disconnect();
			ro.disconnect();
		};
	});

	const resolvedRect = $derived(
		measuredTarget ?? getFallbackTargetRect(currentStep.target, stageWidth, stageHeight),
	);

	const spotlight = $derived.by(() => {
		const pad = currentStep.pad;
		if (currentStep.shape === 'circle') {
			const cx = resolvedRect.x + resolvedRect.w / 2;
			const cy = resolvedRect.y + resolvedRect.h / 2;
			const r = Math.max(resolvedRect.w, resolvedRect.h) / 2 + pad;
			return {
				shape: 'circle' as const,
				cx,
				cy,
				r,
				x: cx - r,
				y: cy - r,
				w: r * 2,
				h: r * 2,
				rx: r,
				top: cy - r,
				bottom: cy + r,
			};
		}

		const x = Math.max(6, resolvedRect.x - pad);
		const y = Math.max(6, resolvedRect.y - pad);
		const w = Math.min(stageWidth - x - 6, resolvedRect.w + pad * 2);
		const rawH = resolvedRect.h + pad * 2;
		const maxH = currentStep.maxHeightRatio
			? Math.max(160, Math.round(stageHeight * currentStep.maxHeightRatio))
			: Math.max(160, stageHeight - y - 16);
		const h = Math.min(rawH, maxH, Math.max(48, stageHeight - y - 16));
		return {
			shape: 'rect' as const,
			cx: x + w / 2,
			cy: y + h / 2,
			r: 0,
			x,
			y,
			w,
			h,
			rx: currentStep.radius,
			top: y,
			bottom: y + h,
		};
	});

	const cardGap = $derived(currentStep.lineStyle === 'curve' ? 44 : 38);
	const cardWidth = $derived(Math.min(340, Math.max(240, stageWidth - 32)));
	const cardLeft = $derived((stageWidth - cardWidth) / 2);
	const cardRight = $derived(cardLeft + cardWidth);

	const placement = $derived.by((): 'below' | 'above' => {
		const safeCardH = Math.max(156, cardHeight);
		const spaceBelow = stageHeight - spotlight.bottom - 16;
		const spaceAbove = spotlight.top - 16;
		if (spaceBelow >= safeCardH + cardGap || spaceBelow >= spaceAbove) {
			return 'below';
		}
		return 'above';
	});

	const cardTop = $derived.by(() => {
		const safeCardH = Math.max(156, cardHeight);
		if (placement === 'below') {
			return Math.round(
				Math.min(spotlight.bottom + cardGap, Math.max(16, stageHeight - safeCardH - 16)),
			);
		}
		return Math.round(Math.max(16, spotlight.top - cardGap - safeCardH));
	});

	const cardBottom = $derived(cardTop + Math.max(156, cardHeight));

	function buildArrowHead(tipX: number, tipY: number, dirX: number, dirY: number): string {
		const len = Math.hypot(dirX, dirY) || 1;
		const ux = dirX / len;
		const uy = dirY / len;
		const wingLen = 7;
		const wingSpread = 5;
		const baseX = tipX - ux * wingLen;
		const baseY = tipY - uy * wingLen;
		const perpX = -uy * wingSpread;
		const perpY = ux * wingSpread;
		const lx = (baseX + perpX).toFixed(1);
		const ly = (baseY + perpY).toFixed(1);
		const rx = (baseX - perpX).toFixed(1);
		const ry = (baseY - perpY).toFixed(1);
		return `M ${lx} ${ly} L ${tipX.toFixed(1)} ${tipY.toFixed(1)} L ${rx} ${ry}`;
	}

	const pointer = $derived.by(() => {
		if (currentStep.lineStyle === 'straight') {
			const preferredX =
				currentStep.target === 'profile'
					? Math.round(stageWidth * 0.345)
					: currentStep.target === 'mode'
						? Math.round(stageWidth * 0.68)
						: Math.round(spotlight.cx);
			const x = Math.round(
				Math.min(Math.max(preferredX, cardLeft + 32), cardRight - 32),
			);
			if (placement === 'below') {
				const yStart = cardTop - 2;
				const yEnd = spotlight.bottom + 8;
				if (yStart - yEnd < 12) return null;
				return {
					linePath: `M ${x} ${yStart.toFixed(1)} L ${x} ${yEnd.toFixed(1)}`,
					headPath: buildArrowHead(x, yEnd, 0, -1),
				};
			}
			const yStart = cardBottom + 2;
			const yEnd = spotlight.top - 8;
			if (yEnd - yStart < 12) return null;
			return {
				linePath: `M ${x} ${yStart.toFixed(1)} L ${x} ${yEnd.toFixed(1)}`,
				headPath: buildArrowHead(x, yEnd, 0, 1),
			};
		}

		// PowerOrb circular spotlight: airy sweeping curve from card shoulder into rim
		const targetR = spotlight.r + 8;
		const angle = 0.44;
		const endX = Math.min(stageWidth - 18, spotlight.cx + targetR * Math.cos(angle));
		const startX = Math.min(cardRight - 38, Math.max(endX + 34, spotlight.cx + targetR + 44));

		if (placement === 'below') {
			const startY = cardTop - 2;
			const endY = spotlight.cy + targetR * Math.sin(angle);
			const ctrlX = Math.min(stageWidth - 14, startX + 16);
			const ctrlY = endY + (startY - endY) * 0.24;
			return {
				linePath: `M ${startX.toFixed(1)} ${startY.toFixed(1)} Q ${ctrlX.toFixed(1)} ${ctrlY.toFixed(1)} ${endX.toFixed(1)} ${endY.toFixed(1)}`,
				headPath: buildArrowHead(endX, endY, endX - ctrlX, endY - ctrlY),
			};
		}

		const startY = cardBottom + 2;
		const endY = spotlight.cy - targetR * Math.sin(angle);
		const ctrlX = Math.min(stageWidth - 14, startX + 16);
		const ctrlY = endY - (endY - startY) * 0.24;
		return {
			linePath: `M ${startX.toFixed(1)} ${startY.toFixed(1)} Q ${ctrlX.toFixed(1)} ${ctrlY.toFixed(1)} ${endX.toFixed(1)} ${endY.toFixed(1)}`,
			headPath: buildArrowHead(endX, endY, endX - ctrlX, endY - ctrlY),
		};
	});

	const maskId = 'zero-mobile-tour-spotlight-mask';
	const arrowShadowId = 'zero-mobile-tour-arrow-shadow';

	function goNext() {
		if (!isLastStep) {
			setStepIndex(clampedStepIndex + 1);
		} else {
			onComplete();
		}
	}

	function goPrev() {
		if (!isFirstStep) {
			setStepIndex(clampedStepIndex - 1);
		}
	}

	function handleSpotlightAction() {
		if (currentStep.interactive === 'import') {
			onStartImport('remote');
		} else if (currentStep.interactive === 'probe') {
			onTriggerProbe?.();
		} else if (currentStep.interactive === 'system-proxy') {
			onToggleSystemProxy?.();
		} else if (currentStep.interactive === 'power') {
			onTogglePower?.();
		}
	}
</script>

<div
	bind:this={overlayEl}
	role="dialog"
	aria-modal="true"
	aria-label="ZNet Sink 新手引导"
	data-onboarding-mode={isPreviewMode ? 'preview' : 'interactive'}
	data-onboarding-step={currentStep.step}
	data-onboarding-total={totalSteps}
	data-onboarding-target={currentStep.target}
	class="relative h-full w-full overflow-hidden select-none {currentStep.interactive === 'passthrough'
		? 'pointer-events-none'
		: 'pointer-events-auto'}"
>
	<!-- Full-screen SVG Dim Scrim with Crisp Spotlight Cutout & Adaptive Dashed Pointer -->
	<svg
		class="pointer-events-none absolute inset-0 h-full w-full"
		viewBox={`0 0 ${stageWidth} ${stageHeight}`}
		preserveAspectRatio="none"
		aria-hidden="true"
	>
		<defs>
			<mask id={maskId}>
				<rect x="0" y="0" width={stageWidth} height={stageHeight} fill="white" />
				{#if spotlight.shape === 'circle'}
					<circle cx={spotlight.cx} cy={spotlight.cy} r={spotlight.r} fill="black" />
				{:else}
					<rect
						data-tour-spotlight=""
						x={spotlight.x}
						y={spotlight.y}
						width={spotlight.w}
						height={spotlight.h}
						rx={spotlight.rx}
						ry={spotlight.rx}
						fill="black"
					/>
				{/if}
			</mask>
			<filter id={arrowShadowId} x="-25%" y="-25%" width="150%" height="150%">
				<feDropShadow dx="0" dy="1.5" stdDeviation="2" flood-color="rgba(0,0,0,0.35)" />
			</filter>
		</defs>

		<!-- Deepened Dark Spotlight Scrim -->
		<rect
			x="0"
			y="0"
			width={stageWidth}
			height={stageHeight}
			class="fill-[rgba(15,23,42,0.80)] m-dark:fill-[rgba(0,0,0,0.78)]"
			mask={`url(#${maskId})`}
		/>

		<!-- Crisp White Spotlight Ring -->
		{#if spotlight.shape === 'circle'}
			<circle
				cx={spotlight.cx}
				cy={spotlight.cy}
				r={spotlight.r + 1}
				fill="none"
				stroke="rgba(255, 255, 255, 0.90)"
				stroke-width="2"
			/>
		{:else}
			<rect
				x={spotlight.x - 1}
				y={spotlight.y - 1}
				width={spotlight.w + 2}
				height={spotlight.h + 2}
				rx={spotlight.rx + 1}
				ry={spotlight.rx + 1}
				fill="none"
				stroke="rgba(255, 255, 255, 0.90)"
				stroke-width="2"
			/>
		{/if}

		<!-- Adaptive Straight / Sweeping Curved Dashed Pointer -->
		{#if pointer}
			<g filter={`url(#${arrowShadowId})`}>
				<path
					d={pointer.linePath}
					fill="none"
					stroke="#FFFFFF"
					stroke-width="2"
					stroke-dasharray="5 4"
					stroke-linecap="round"
					stroke-linejoin="round"
				/>
				<path
					d={pointer.headPath}
					fill="none"
					stroke="#FFFFFF"
					stroke-width="2"
					stroke-linecap="round"
					stroke-linejoin="round"
				/>
			</g>
		{/if}
	</svg>

	<!-- Step-scoped interactive hit targets (preview steps 3/4 and step 7/7 mount NONE) -->
	{#if currentStep.interactive === 'passthrough'}
		<!-- 4-quadrant pointer blockers lock everything outside the spotlight while letting real clicks hit nodes inside -->
		<div
			data-tour-blocker="top"
			aria-hidden="true"
			class="pointer-events-auto absolute top-0 right-0 left-0 z-10 bg-transparent"
			style={`height: ${Math.max(0, Math.round(spotlight.y))}px;`}
		></div>
		<div
			data-tour-blocker="bottom"
			aria-hidden="true"
			class="pointer-events-auto absolute right-0 bottom-0 left-0 z-10 bg-transparent"
			style={`top: ${Math.round(spotlight.bottom)}px;`}
		></div>
		<div
			data-tour-blocker="left"
			aria-hidden="true"
			class="pointer-events-auto absolute left-0 z-10 bg-transparent"
			style={`top: ${Math.round(spotlight.y)}px; width: ${Math.max(0, Math.round(spotlight.x))}px; height: ${Math.round(spotlight.h)}px;`}
		></div>
		<div
			data-tour-blocker="right"
			aria-hidden="true"
			class="pointer-events-auto absolute right-0 z-10 bg-transparent"
			style={`top: ${Math.round(spotlight.y)}px; left: ${Math.round(spotlight.x + spotlight.w)}px; height: ${Math.round(spotlight.h)}px;`}
		></div>
	{:else if currentStep.interactive === 'mode'}
		<!-- Three equal transparent buttons over the Proxy Mode Segmented Control -->
		<div
			data-tour-mode-hitgroup=""
			class="absolute z-10 grid grid-cols-3 overflow-hidden rounded-[12px]"
			style={`left: ${Math.round(resolvedRect.x)}px; top: ${Math.round(resolvedRect.y)}px; width: ${Math.round(resolvedRect.w)}px; height: ${Math.round(resolvedRect.h)}px;`}
		>
			{#each MODE_HIT_OPTIONS as opt (opt.mode)}
				<button
					data-slot="surface-button"
					data-tour-mode-option={opt.mode}
					type="button"
					onclick={() => onSelectMode?.(opt.mode)}
					aria-label={opt.label}
					class="h-full w-full cursor-pointer bg-transparent focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-white"
				></button>
			{/each}
		</div>
	{:else if currentStep.interactive === 'import'}
		<button
			data-slot="surface-button"
			data-tour-hotspot="import"
			type="button"
			onclick={handleSpotlightAction}
			aria-label="点击配置卡片，前往导入或切换配置"
			class="absolute z-10 cursor-pointer rounded-[24px] bg-transparent focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
			style={`left: ${Math.round(spotlight.x)}px; top: ${Math.round(spotlight.y)}px; width: ${Math.round(spotlight.w)}px; height: ${Math.round(spotlight.h)}px;`}
		></button>
	{:else if currentStep.interactive === 'probe'}
		<button
			data-slot="surface-button"
			data-tour-hotspot="probe"
			type="button"
			disabled={probeRunning}
			aria-busy={probeRunning}
			onclick={handleSpotlightAction}
			aria-label={probeRunning ? '正在测速中' : '立即测试全部节点延迟'}
			class="absolute z-10 cursor-pointer rounded-full bg-transparent disabled:cursor-not-allowed focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
			style={`left: ${Math.round(spotlight.x)}px; top: ${Math.round(spotlight.y)}px; width: ${Math.round(spotlight.w)}px; height: ${Math.round(spotlight.h)}px;`}
		></button>
	{:else if currentStep.interactive === 'system-proxy'}
		<button
			data-slot="surface-button"
			data-tour-hotspot="system-proxy"
			type="button"
			onclick={handleSpotlightAction}
			aria-label="切换系统代理开关"
			class="absolute z-10 cursor-pointer rounded-[20px] bg-transparent focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
			style={`left: ${spotlight.x}px; top: ${spotlight.y}px; width: ${spotlight.w}px; height: ${spotlight.h}px;`}
		></button>
	{:else if currentStep.interactive === 'power'}
		<button
			data-slot="surface-button"
			data-tour-hotspot="power"
			type="button"
			onclick={handleSpotlightAction}
			aria-label={isConnected ? '断开代理连接' : '开启代理连接'}
			class="absolute z-10 cursor-pointer rounded-full bg-transparent focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
			style={`left: ${Math.round(spotlight.x)}px; top: ${Math.round(spotlight.y)}px; width: ${Math.round(spotlight.w)}px; height: ${Math.round(spotlight.h)}px;`}
		></button>
	{/if}

	<!-- Opaque Floating Coachmark Card -->
	<div
		bind:clientHeight={cardHeight}
		class="pointer-events-auto absolute left-1/2 z-20 w-[min(340px,calc(100%-32px))] -translate-x-1/2 rounded-[20px] bg-m-elev px-5 py-4 text-left shadow-[0_12px_32px_rgba(0,0,0,0.18)] m-dark:ring-1 m-dark:ring-m-edge m-dark:shadow-[0_14px_36px_rgba(0,0,0,0.65)]"
		style={`top: ${cardTop}px;`}
	>
		<!-- Header Row: Compact Step Dots + Counter (+ subtle 预览 badge in preview mode) + Skip -->
		<div class="flex items-center justify-between gap-2">
			<div
				class="inline-flex min-w-0 items-center gap-1.5"
				role="status"
				aria-live="polite"
				aria-label={`新手引导第 ${currentStep.step} 步，共 ${totalSteps} 步`}
			>
				<span
					class="flex items-center {totalSteps > 4 ? 'gap-1' : 'gap-1.5'}"
					aria-hidden="true"
				>
					{#each activeSteps as item (item.step)}
						<span
							class="h-[5px] rounded-full transition-all duration-200 motion-reduce:transition-none {currentStep.step ===
							item.step
								? totalSteps > 4
									? 'w-3.5 bg-m-accent-solid'
									: 'w-4 bg-m-accent-solid'
								: totalSteps > 4
									? 'w-[4.5px] bg-[#D1D1D6] m-dark:bg-m-dim m-orange:bg-m-dim m-pink:bg-[#EAD8E0] m-lavender:bg-m-dim m-mint:bg-m-dim m-peach:bg-m-dim'
									: 'w-[5px] bg-[#D1D1D6] m-dark:bg-m-dim m-orange:bg-m-dim m-pink:bg-[#EAD8E0] m-lavender:bg-m-dim m-mint:bg-m-dim m-peach:bg-m-dim'}"
						></span>
					{/each}
				</span>
				<span class="font-num tnum whitespace-nowrap text-[12px] leading-none font-medium text-m-muted">
					{currentStep.step} / {totalSteps}
				</span>
				{#if isPreviewMode}
					<span
						data-onboarding-preview-badge=""
						class="inline-flex h-[18px] flex-none items-center rounded-full bg-m-fill px-1.5 text-[11px] leading-none font-medium text-m-muted"
					>
						预览
					</span>
				{/if}
			</div>

			{#if !isLastStep}
				<button
					data-slot="surface-button"
					type="button"
					onclick={onComplete}
					class="-my-2 -mr-2 inline-flex min-h-[44px] min-w-[44px] flex-none items-center justify-center rounded-full px-2.5 text-[14px] leading-none font-medium text-m-muted transition-opacity active:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					跳过
				</button>
			{/if}
		</div>

		<h2 class="mt-2 text-[17px] leading-[1.35] font-semibold tracking-[-0.015em] text-m-text">
			{stepTitle}
		</h2>
		<p class="mt-1.5 text-[14px] leading-[1.5] font-normal text-m-sub">
			{stepBody}
		</p>

		<!-- Action Row (Single Primary CTA + >= 44px Tap Targets) -->
		<div class="mt-4 flex items-center justify-between gap-2">
			{#if isFirstStep}
				{#if !hasProfiles}
					<button
						data-slot="surface-button"
						type="button"
						onclick={goNext}
						class="ml-auto inline-flex min-h-[44px] min-w-[88px] items-center justify-center rounded-full bg-m-fill px-5 text-[14px] leading-none font-medium text-m-text transition-transform active:scale-[0.97] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						下一步
					</button>
				{:else}
					<button
						data-slot="surface-button"
						type="button"
						onclick={goNext}
						class="ml-auto inline-flex min-h-[44px] min-w-[88px] items-center justify-center rounded-full bg-m-accent-solid px-5 text-[14px] leading-none font-semibold text-white transition-transform active:scale-[0.97] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						下一步
					</button>
				{/if}
			{:else if !isLastStep}
				<button
					data-slot="surface-button"
					type="button"
					onclick={goPrev}
					class="-ml-2 inline-flex min-h-[44px] min-w-[64px] items-center justify-center rounded-full px-3 text-[14px] leading-none font-medium text-m-sub transition-opacity active:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					上一步
				</button>
				<button
					data-slot="surface-button"
					type="button"
					onclick={goNext}
					class="inline-flex min-h-[44px] min-w-[88px] items-center justify-center rounded-full bg-m-accent-solid px-5 text-[14px] leading-none font-semibold text-white transition-transform active:scale-[0.97] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					下一步
				</button>
			{:else}
				<div class="-ml-2 flex items-center gap-1">
					<button
						data-slot="surface-button"
						type="button"
						onclick={goPrev}
						class="inline-flex min-h-[44px] min-w-[64px] items-center justify-center rounded-full px-3 text-[14px] leading-none font-medium text-m-sub transition-opacity active:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
					>
						上一步
					</button>
					{#if isPreviewMode}
						<button
							data-slot="surface-button"
							type="button"
							onclick={onComplete}
							class="inline-flex min-h-[44px] items-center justify-center rounded-full px-2.5 text-[14px] leading-none font-medium text-m-muted transition-opacity active:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
						>
							稍后再说
						</button>
					{/if}
				</div>
				<button
					data-slot="surface-button"
					type="button"
					onclick={() => (isPreviewMode ? onStartImport('remote') : onComplete())}
					class="inline-flex min-h-[44px] min-w-[88px] items-center justify-center rounded-full bg-m-accent-solid px-5 text-[14px] leading-none font-semibold text-white transition-transform active:scale-[0.97] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					{isPreviewMode ? '去导入配置' : '完成'}
				</button>
			{/if}
		</div>
	</div>
</div>
