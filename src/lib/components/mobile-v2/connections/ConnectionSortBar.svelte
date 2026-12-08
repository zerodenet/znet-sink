<script lang="ts">
	import type {
		ConnectionSortMode,
		ConnectionTrafficDirection,
	} from '$lib/features/mobile-v2/connections-stage';

	let {
		sortMode,
		trafficDirection,
		onChange,
	}: {
		sortMode: ConnectionSortMode;
		trafficDirection: ConnectionTrafficDirection;
		onChange: (mode: ConnectionSortMode, trafficDirection: ConnectionTrafficDirection) => void;
	} = $props();

	const SORT_OPTIONS: ReadonlyArray<{ id: ConnectionSortMode; label: string }> = [
		{ id: 'latest', label: '最新请求' },
		{ id: 'count', label: '连接数' },
		{ id: 'traffic', label: '流量' },
	];

	const DOUBLE_TAP_WINDOW_MS = 380;
	let lastTrafficTapMs = 0;
	let lastTrafficToggleMs = 0;

	function nowMs(): number {
		return typeof performance !== 'undefined' ? performance.now() : Date.now();
	}

	function handleOptionClick(mode: ConnectionSortMode, event: MouseEvent) {
		const now = nowMs();
		if (mode !== 'traffic') {
			lastTrafficTapMs = 0;
			onChange(mode, 'desc');
			return;
		}
		if (sortMode !== 'traffic') {
			lastTrafficTapMs = 0;
			onChange('traffic', 'desc');
			return;
		}
		const isDoubleActivation =
			event.detail >= 2 ||
			(lastTrafficTapMs > 0 && now - lastTrafficTapMs <= DOUBLE_TAP_WINDOW_MS);
		if (isDoubleActivation && now - lastTrafficToggleMs > 120) {
			lastTrafficTapMs = 0;
			lastTrafficToggleMs = now;
			onChange('traffic', trafficDirection === 'desc' ? 'asc' : 'desc');
			return;
		}
		lastTrafficTapMs = now;
	}

	function handleTrafficDblClick() {
		const now = nowMs();
		if (now - lastTrafficToggleMs <= 120) {
			return;
		}
		lastTrafficTapMs = 0;
		lastTrafficToggleMs = now;
		if (sortMode !== 'traffic') {
			onChange('traffic', 'asc');
			return;
		}
		onChange('traffic', trafficDirection === 'desc' ? 'asc' : 'desc');
	}
</script>

<div
	data-connection-sort-bar=""
	class="mx-5 mb-2 flex items-center gap-3"
	role="group"
	aria-label="排序"
>
	<span class="text-[12px] leading-[16px] font-medium text-m-muted">排序</span>
	{#each SORT_OPTIONS as opt (opt.id)}
		{@const active = sortMode === opt.id}
		<button
			data-slot="surface-button"
			data-mobile-compact=""
			data-sort-mode={opt.id}
			data-sort-active={active ? 'true' : 'false'}
			data-sort-dir={opt.id === 'traffic' && active ? trafficDirection : undefined}
			type="button"
			aria-pressed={active}
			onclick={(e) => handleOptionClick(opt.id, e)}
			ondblclick={opt.id === 'traffic' ? handleTrafficDblClick : undefined}
			class="relative whitespace-nowrap pb-[3px] text-[12.5px] leading-[18px] transition-colors after:absolute after:inset-x-[1px] after:bottom-0 after:h-[1.5px] after:rounded-full focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-m-blue {active
				? 'font-semibold text-m-text after:bg-m-text'
				: 'font-medium text-m-muted after:bg-transparent'}"
		>
			{opt.label}{#if opt.id === 'traffic' && active}<span
					class="ml-[1px] text-[11px] font-semibold text-m-sub"
					aria-hidden="true"
				>{trafficDirection === 'asc' ? '↑' : '↓'}</span>{/if}
		</button>
	{/each}
</div>
