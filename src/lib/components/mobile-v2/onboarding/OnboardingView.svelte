<script lang="ts" module>
	export type OnboardingImportTab = 'remote' | 'local';
	type TourTargetId = 'profile' | 'mode' | 'power';

	interface TourStepMeta {
		step: 1 | 2 | 3;
		target: TourTargetId;
		shape: 'rect' | 'circle';
		pad: number;
		radius: number;
		lineStyle: 'straight' | 'curve';
	}

	const TOUR_STEPS: readonly TourStepMeta[] = [
		{
			step: 1,
			target: 'profile',
			shape: 'rect',
			pad: 6,
			radius: 24,
			lineStyle: 'straight',
		},
		{
			step: 2,
			target: 'mode',
			shape: 'rect',
			pad: 6,
			radius: 15,
			lineStyle: 'straight',
		},
		{
			step: 3,
			target: 'power',
			shape: 'circle',
			pad: 12,
			radius: 62,
			lineStyle: 'curve',
		},
	];
</script>

<script lang="ts">
	import { onMount } from 'svelte';

	let {
		hasProfiles = false,
		isConnected = false,
		vpnSupported = false,
		onComplete,
		onStartImport,
	}: {
		hasProfiles?: boolean;
		isConnected?: boolean;
		vpnSupported?: boolean;
		onComplete: () => void;
		onStartImport: (tab: OnboardingImportTab) => void;
	} = $props();

	let stepIndex = $state<0 | 1 | 2>(0);
	let overlayEl = $state<HTMLDivElement | null>(null);
	let cardHeight = $state(182);
	let stageWidth = $state(412);
	let stageHeight = $state(915);
	let measuredTarget = $state<{ x: number; y: number; w: number; h: number } | null>(null);

	const currentStep = $derived(TOUR_STEPS[stepIndex]);

	const stepTitle = $derived.by(() => {
		if (currentStep.step === 1) return '添加或切换配置';
		if (currentStep.step === 2) return '按场景切换分流模式';
		return isConnected ? '轻点开关控制连接' : '轻点开关开始连接';
	});

	const stepBody = $derived.by(() => {
		if (currentStep.step === 1) {
			return hasProfiles
				? '支持订阅链接、YAML 与 Zero JSON，添加后即可选择节点。'
				: '点击上方「+ 导入配置」添加订阅或本地文件，也可先点下一步继续浏览。';
		}
		if (currentStep.step === 2) {
			return '规则自动分流、全局代理全部流量、直连不经代理，开关同步变色。';
		}
		return vpnSupported
			? '开启后呈流光转圈并自动接管流量，首次启用需允许系统代理权限。'
			: '点击即可开启或断开代理服务，当前环境支持本地端口代理。';
	});

	function getFallbackTargetRect(
		target: TourTargetId,
		w: number,
		_h: number,
	): { x: number; y: number; w: number; h: number } {
		if (target === 'power') {
			return { x: w / 2 - 50, y: 44, w: 100, h: 100 };
		}
		if (target === 'mode') {
			const top = hasProfiles ? 338 : 396;
			return { x: 16, y: top, w: Math.max(200, w - 32), h: 41 };
		}
		return { x: 16, y: 214, w: Math.max(200, w - 32), h: hasProfiles ? 114 : 172 };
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
			stageWidth = Math.round(overlayRect.width);
			stageHeight = Math.round(overlayRect.height);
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

		measuredTarget = {
			x: rect.left - overlayRect.left,
			y: rect.top - overlayRect.top,
			w: rect.width,
			h: rect.height,
		};
	}

	onMount(() => {
		let rafId = 0;
		const scheduleMeasure = () => {
			if (rafId) window.cancelAnimationFrame(rafId);
			rafId = window.requestAnimationFrame(() => {
				rafId = 0;
				measureActiveTarget();
			});
		};

		const targetEl = queryTargetElement(currentStep.target);
		const scrollContainer = targetEl?.closest('.overflow-y-auto');
		if (scrollContainer && scrollContainer.scrollTop > 0) {
			scrollContainer.scrollTop = 0;
		}

		scheduleMeasure();
		const ro = new ResizeObserver(scheduleMeasure);
		if (overlayEl) ro.observe(overlayEl);
		window.addEventListener('resize', scheduleMeasure);

		return () => {
			if (rafId) window.cancelAnimationFrame(rafId);
			ro.disconnect();
			window.removeEventListener('resize', scheduleMeasure);
		};
	});

	$effect(() => {
		const target = currentStep.target;
		void hasProfiles;
		if (typeof window === 'undefined') return;
		const el = queryTargetElement(target);
		if (el) {
			el.scrollIntoView({ block: 'nearest', behavior: 'instant' });
		}
		const raf1 = window.requestAnimationFrame(() => {
			measureActiveTarget();
		});
		const ro = el ? new ResizeObserver(() => measureActiveTarget()) : null;
		if (el && ro) ro.observe(el);
		return () => {
			window.cancelAnimationFrame(raf1);
			ro?.disconnect();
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
		const h = resolvedRect.h + pad * 2;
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

	const cardGap = $derived(currentStep.lineStyle === 'curve' ? 44 : 40);
	const cardWidth = $derived(Math.min(340, Math.max(240, stageWidth - 32)));
	const cardLeft = $derived((stageWidth - cardWidth) / 2);
	const cardRight = $derived(cardLeft + cardWidth);

	const placement = $derived.by((): 'below' | 'above' => {
		const safeCardH = Math.max(150, cardHeight);
		const spaceBelow = stageHeight - spotlight.bottom - 16;
		const spaceAbove = spotlight.top - 16;
		if (spaceBelow >= safeCardH + cardGap || spaceBelow >= spaceAbove) {
			return 'below';
		}
		return 'above';
	});

	const cardTop = $derived.by(() => {
		const safeCardH = Math.max(150, cardHeight);
		if (placement === 'below') {
			return Math.round(
				Math.min(spotlight.bottom + cardGap, Math.max(16, stageHeight - safeCardH - 16)),
			);
		}
		return Math.round(Math.max(16, spotlight.top - cardGap - safeCardH));
	});

	const cardBottom = $derived(cardTop + Math.max(150, cardHeight));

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

	// Adaptive dashed pointer:
	// - Steps 1 & 2 (wide centered cards): clean straight vertical dashed line + minimal V-arrowhead
	// - Step 3 (circular orb with generous side corridor): single airy wide-radius quadratic Bezier sweep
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

		// Step 3: airy sweeping curve gliding from the card's upper-right shoulder into the circular spotlight rim
		const targetR = spotlight.r + 8;
		const angle = 0.44; // ~25 deg below horizontal on the right flank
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
		if (stepIndex === 0) {
			stepIndex = 1;
		} else if (stepIndex === 1) {
			stepIndex = 2;
		} else {
			onComplete();
		}
	}

	function goPrev() {
		if (stepIndex === 2) {
			stepIndex = 1;
		} else if (stepIndex === 1) {
			stepIndex = 0;
		}
	}

	function handleSpotlightTap() {
		if (currentStep.step === 1) {
			onStartImport('remote');
		}
	}
</script>

<div
	bind:this={overlayEl}
	role="dialog"
	aria-modal="true"
	aria-label="ZNet Sink 新手引导"
	class="relative h-full w-full overflow-hidden select-none"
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

	<!-- Interactive Spotlight Hit Target on Step 1 -->
	{#if currentStep.step === 1}
		<button
			data-slot="surface-button"
			type="button"
			onclick={handleSpotlightTap}
			aria-label="点击配置卡片，前往导入或切换配置"
			class="absolute z-10 cursor-pointer rounded-[24px] bg-transparent focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-white"
			style={`left: ${Math.round(spotlight.x)}px; top: ${Math.round(spotlight.y)}px; width: ${Math.round(spotlight.w)}px; height: ${Math.round(spotlight.h)}px;`}
		></button>
	{/if}

	<!-- Opaque Floating Coachmark Card -->
	<div
		bind:clientHeight={cardHeight}
		class="absolute left-1/2 z-20 w-[min(340px,calc(100%-32px))] -translate-x-1/2 rounded-[20px] bg-m-elev px-5 py-4 text-left shadow-[0_12px_32px_rgba(0,0,0,0.18)] m-dark:ring-1 m-dark:ring-m-edge m-dark:shadow-[0_14px_36px_rgba(0,0,0,0.65)]"
		style={`top: ${cardTop}px;`}
	>
		<!-- Header Row: Step Counter + Subtle Skip (Steps 1-2 only) -->
		<div class="flex items-center justify-between gap-2">
			<div
				class="inline-flex items-center gap-2"
				role="status"
				aria-live="polite"
				aria-label={`新手引导第 ${currentStep.step} 步，共 3 步`}
			>
				<span class="flex items-center gap-1.5" aria-hidden="true">
					{#each TOUR_STEPS as item (item.step)}
						<span
							class="h-[5px] rounded-full transition-all duration-200 motion-reduce:transition-none {currentStep.step ===
							item.step
								? 'w-4 bg-m-accent-solid'
								: 'w-[5px] bg-[#D1D1D6] m-dark:bg-m-dim m-orange:bg-m-dim m-pink:bg-[#EAD8E0] m-lavender:bg-m-dim m-mint:bg-m-dim m-peach:bg-m-dim'}"
						></span>
					{/each}
				</span>
				<span class="font-num tnum text-[12px] leading-none font-medium text-m-muted">
					{currentStep.step} / 3
				</span>
			</div>

			{#if currentStep.step !== 3}
				<button
					data-slot="surface-button"
					type="button"
					onclick={onComplete}
					class="-my-2 -mr-2 inline-flex min-h-[44px] min-w-[44px] items-center justify-center rounded-full px-2.5 text-[14px] leading-none font-medium text-m-muted transition-opacity active:opacity-60 focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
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

		<!-- Action Row (Single Primary #007AFF CTA + >= 44px Tap Targets) -->
		<div class="mt-4 flex items-center justify-between gap-2">
			{#if currentStep.step === 1}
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
			{:else if currentStep.step === 2}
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
					{#if !hasProfiles}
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
					onclick={() => (hasProfiles ? onComplete() : onStartImport('remote'))}
					class="inline-flex min-h-[44px] min-w-[88px] items-center justify-center rounded-full bg-m-accent-solid px-5 text-[14px] leading-none font-semibold text-white transition-transform active:scale-[0.97] focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue"
				>
					{hasProfiles ? '完成' : '去添加配置'}
				</button>
			{/if}
		</div>
	</div>
</div>
