<script lang="ts">
	import {
		Activity,
		BookOpen,
		Bot,
		Box,
		Brain,
		Cloud,
		Code,
		Compass,
		Cpu,
		CreditCard,
		Film,
		Gamepad2,
		Gauge,
		Globe,
		GraduationCap,
		House,
		Layers,
		MessageCircle,
		Music,
		Newspaper,
		Radar,
		Radio,
		Rocket,
		Route,
		Search,
		Send,
		Server,
		ShieldAlert,
		ShieldBan,
		ShoppingBag,
		Sparkles,
		Terminal,
		Tv,
		Users,
		Wallet,
		Waypoints,
		Wifi,
		Zap,
	} from '@lucide/svelte';
	import type { Component } from 'svelte';
	import AppServiceIcon from '../connections/AppServiceIcon.svelte';
	import RegionBadge from '../shared/RegionBadge.svelte';
	import {
		resolvePolicyGroupIcon,
		type PolicyGroupIconKind,
		type PolicyGroupScene,
		type PolicyGroupSceneGlyph,
	} from '$lib/features/mobile-v2/rules-projection';

	const SCENE_GLYPH_MAP: Record<PolicyGroupSceneGlyph, Component<{ size?: number; strokeWidth?: number }>> = {
		sparkles: Sparkles,
		bot: Bot,
		brain: Brain,
		cpu: Cpu,
		tv: Tv,
		film: Film,
		music: Music,
		radio: Radio,
		gamepad: Gamepad2,
		'message-circle': MessageCircle,
		users: Users,
		send: Send,
		code: Code,
		terminal: Terminal,
		server: Server,
		cloud: Cloud,
		'shopping-bag': ShoppingBag,
		'credit-card': CreditCard,
		wallet: Wallet,
		'book-open': BookOpen,
		newspaper: Newspaper,
		search: Search,
		'graduation-cap': GraduationCap,
		compass: Compass,
		house: House,
		wifi: Wifi,
		'shield-ban': ShieldBan,
		'shield-alert': ShieldAlert,
		zap: Zap,
		gauge: Gauge,
		activity: Activity,
		globe: Globe,
		rocket: Rocket,
		route: Route,
		waypoints: Waypoints,
		layers: Layers,
		box: Box,
		radar: Radar,
	};

	const SCENE_SURFACE_MAP: Record<Exclude<PolicyGroupScene, 'generic'>, string> = {
		ai: 'bg-[#E6F4F9] text-[#0E7490] m-dark:bg-[#102B36] m-dark:text-[#5AD6EE]',
		streaming: 'bg-[#F3EAFF] text-[#7B3FE4] m-dark:bg-[#27183B] m-dark:text-[#B98CFF]',
		gaming: 'bg-[#EEF0FF] text-[#3E4FD6] m-dark:bg-[#191E3D] m-dark:text-[#8A9BFF]',
		social: 'bg-[#E9F6FE] text-[#0284C7] m-dark:bg-[#112A3A] m-dark:text-[#38BDF8]',
		dev: 'bg-[#EAF5F2] text-[#0F766E] m-dark:bg-[#112D2B] m-dark:text-[#2DD4BF]',
		shopping: 'bg-[#FFF4E0] text-[#B45309] m-dark:bg-[#33240F] m-dark:text-[#FBBF24]',
		news: 'bg-[#ECF7EF] text-[#15803D] m-dark:bg-[#132E1C] m-dark:text-[#4ADE80]',
		direct: 'bg-[color-mix(in_srgb,var(--m-green)_14%,var(--m-card))] text-m-green-text',
		reject: 'bg-m-red-soft text-m-red-text',
		auto: 'bg-m-blue-soft text-m-blue',
		proxy: 'bg-m-blue-soft text-m-blue',
	};

	const GENERIC_SURFACE_PALETTE: readonly string[] = [
		'bg-m-blue-soft text-m-blue',
		'bg-[#E6F4F9] text-[#0E7490] m-dark:bg-[#102B36] m-dark:text-[#5AD6EE]',
		'bg-[#F3EAFF] text-[#7B3FE4] m-dark:bg-[#27183B] m-dark:text-[#B98CFF]',
		'bg-[#EAF5F2] text-[#0F766E] m-dark:bg-[#112D2B] m-dark:text-[#2DD4BF]',
		'bg-[#FFF4E0] text-[#B45309] m-dark:bg-[#33240F] m-dark:text-[#FBBF24]',
		'bg-[#FCEBF4] text-[#BE185D] m-dark:bg-[#351829] m-dark:text-[#F472B6]',
	];

	let {
		name,
		icon,
		size = 34,
	}: {
		name: string;
		icon?: PolicyGroupIconKind;
		size?: number;
	} = $props();

	const resolved = $derived(icon ?? resolvePolicyGroupIcon(name));
	const innerSize = $derived(Math.round(size * 0.56));
	const sceneSurface = $derived.by(() => {
		if (resolved.kind !== 'scene') return '';
		if (resolved.scene === 'generic') {
			return GENERIC_SURFACE_PALETTE[resolved.toneIndex % GENERIC_SURFACE_PALETTE.length];
		}
		return SCENE_SURFACE_MAP[resolved.scene];
	});
	const SceneGlyph = $derived(
		resolved.kind === 'scene' ? SCENE_GLYPH_MAP[resolved.glyph] ?? Layers : Layers,
	);
</script>

{#if resolved.kind === 'app'}
	<AppServiceIcon id={resolved.appId} {size} tile />
{:else if resolved.kind === 'region'}
	<RegionBadge {name} size={size >= 38 ? 'md' : 'sm'} />
{:else}
	<span
		class="grid flex-none place-items-center rounded-[10px] {sceneSurface}"
		style="width: {size}px; height: {size}px;"
		aria-hidden="true"
	>
		<SceneGlyph size={innerSize} strokeWidth={2} />
	</span>
{/if}
