<script lang="ts">
	import { Globe, Server } from '@lucide/svelte';
	import type { AppIconId } from '$lib/features/mobile-v2/connections-stage';
	import {
		computeBrandToneStyle,
		getBrandIconEntry,
		resolveConnectionFallbackVisual,
	} from '$lib/features/mobile-v2/brand-icons';
	import chromeIcon from './icons/chrome.svg';
	import discordIcon from './icons/discord.svg';
	import instagramIcon from './icons/instagram.svg';
	import netflixIcon from './icons/netflix.svg';
	import spotifyIcon from './icons/spotify.svg';
	import telegramIcon from './icons/telegram.svg';
	import whatsappIcon from './icons/whatsapp.svg';
	import youtubeIcon from './icons/youtube.svg';

	type ImageAppIconId =
		| 'youtube'
		| 'instagram'
		| 'chrome'
		| 'telegram'
		| 'discord'
		| 'netflix'
		| 'spotify'
		| 'whatsapp';

	const IMAGE_ICONS: Record<ImageAppIconId, string> = {
		youtube: youtubeIcon,
		instagram: instagramIcon,
		chrome: chromeIcon,
		telegram: telegramIcon,
		discord: discordIcon,
		netflix: netflixIcon,
		spotify: spotifyIcon,
		whatsapp: whatsappIcon,
	};

	const MULTICOLOR_TILE_CLASS: Record<ImageAppIconId | 'google' | 'microsoft', string> = {
		youtube: 'bg-[#FFF0F0] m-dark:bg-[#35181A]',
		telegram: 'bg-[#E9F6FE] m-dark:bg-[#112A3A]',
		discord: 'bg-[#EEF0FF] m-dark:bg-[#1D2040]',
		netflix: 'bg-[#FFECEC] m-dark:bg-[#361517]',
		spotify: 'bg-[#E8F8EE] m-dark:bg-[#143020]',
		instagram: 'bg-[#FCEBF4] m-dark:bg-[#351829]',
		whatsapp: 'bg-[#E8F8EE] m-dark:bg-[#143020]',
		chrome: 'bg-m-fill',
		google: 'bg-m-fill',
		microsoft: 'bg-m-fill',
	};

	const FALLBACK_TONE_CLASSES: readonly string[] = [
		'bg-[color-mix(in_srgb,var(--m-blue)_12%,var(--m-card))] text-m-blue-text',
		'bg-[#E6F4F9] text-[#0E7490] m-dark:bg-[#102B36] m-dark:text-[#5AD6EE]',
		'bg-[#EAF5F2] text-[#0F766E] m-dark:bg-[#112D2B] m-dark:text-[#2DD4BF]',
		'bg-[#F3EAFF] text-[#7B3FE4] m-dark:bg-[#27183B] m-dark:text-[#B98CFF]',
		'bg-[#FFF4E0] text-[#B45309] m-dark:bg-[#33240F] m-dark:text-[#FBBF24]',
		'bg-[#FCEBF4] text-[#BE185D] m-dark:bg-[#351829] m-dark:text-[#F472B6]',
	];

	let {
		id = null,
		nativeIconUrl = null,
		fallbackLabel = '',
		fallbackKey = '',
		isIp = false,
		size = 24,
		tile = false,
	}: {
		id?: AppIconId | null;
		nativeIconUrl?: string | null;
		fallbackLabel?: string;
		fallbackKey?: string;
		isIp?: boolean;
		size?: number;
		tile?: boolean;
	} = $props();

	const safeNativeIconUrl = $derived(
		typeof nativeIconUrl === 'string' && nativeIconUrl.startsWith('data:image/')
			? nativeIconUrl
			: null,
	);
	const normalizedId = $derived(typeof id === 'string' ? id.trim().toLowerCase() : '');
	const imageSrc = $derived(
		normalizedId && normalizedId in IMAGE_ICONS
			? IMAGE_ICONS[normalizedId as ImageAppIconId]
			: null,
	);
	const isMulticolorInline = $derived(
		normalizedId === 'google' || normalizedId === 'microsoft',
	);
	const brandEntry = $derived(
		!safeNativeIconUrl && !imageSrc && !isMulticolorInline && normalizedId
			? getBrandIconEntry(normalizedId)
			: null,
	);
	const brandTone = $derived(brandEntry ? computeBrandToneStyle(brandEntry.hex) : null);
	const fallbackVisual = $derived(
		!safeNativeIconUrl && !imageSrc && !isMulticolorInline && !brandEntry
			? resolveConnectionFallbackVisual(fallbackLabel, fallbackKey, isIp)
			: null,
	);

	const tileRadius = $derived(
		size <= 18 ? 'rounded-[4px]' : size <= 30 ? 'rounded-[8px]' : 'rounded-[10px]',
	);
	const glyphSize = $derived(tile ? Math.round(size * 0.58) : size);
	const fallbackIconSize = $derived(Math.max(10, Math.round(size * 0.54)));
	const fallbackFontSize = $derived(Math.max(9, Math.round(size * 0.46)));
	const multicolorTileClass = $derived(
		normalizedId in MULTICOLOR_TILE_CLASS
			? MULTICOLOR_TILE_CLASS[normalizedId as keyof typeof MULTICOLOR_TILE_CLASS]
			: 'bg-m-fill text-m-text',
	);
</script>

{#snippet multicolorGlyph(iconId: string, px: number)}
	{#if imageSrc}
		<img
			src={imageSrc}
			alt=""
			width={px}
			height={px}
			decoding="async"
			class="block h-full w-full object-contain"
			aria-hidden="true"
		/>
	{:else if iconId === 'google'}
		<svg width={px} height={px} viewBox="0 0 24 24" fill="none" class="block" aria-hidden="true">
			<path
				d="M21.35 12.23c0-.72-.06-1.42-.18-2.09H12v3.96h5.25a4.49 4.49 0 0 1-1.95 2.95v2.45h3.15c1.85-1.7 2.9-4.2 2.9-7.27Z"
				fill="#4285F4"
			/>
			<path
				d="M12 21.75c2.63 0 4.84-.87 6.45-2.36l-3.15-2.45c-.87.58-1.99.93-3.3.93-2.54 0-4.7-1.71-5.47-4.02H3.28v2.52A9.75 9.75 0 0 0 12 21.75Z"
				fill="#34A853"
			/>
			<path
				d="M6.53 13.85a5.86 5.86 0 0 1 0-3.7V7.63H3.28a9.75 9.75 0 0 0 0 8.74l3.25-2.52Z"
				fill="#FBBC05"
			/>
			<path
				d="M12 6.13c1.43 0 2.71.49 3.72 1.46l2.79-2.79C16.83 3.23 14.63 2.25 12 2.25A9.75 9.75 0 0 0 3.28 7.63l3.25 2.52C7.3 7.84 9.46 6.13 12 6.13Z"
				fill="#EA4335"
			/>
		</svg>
	{:else if iconId === 'microsoft'}
		<svg
			width={Math.max(12, px - 1)}
			height={Math.max(12, px - 1)}
			viewBox="0 0 20 20"
			fill="none"
			class="block"
			aria-hidden="true"
		>
			<rect x="2" y="2" width="7.2" height="7.2" rx="1" fill="#F25022" />
			<rect x="10.8" y="2" width="7.2" height="7.2" rx="1" fill="#7FBA00" />
			<rect x="2" y="10.8" width="7.2" height="7.2" rx="1" fill="#00A4EF" />
			<rect x="10.8" y="10.8" width="7.2" height="7.2" rx="1" fill="#FFB900" />
		</svg>
	{/if}
{/snippet}

{#if safeNativeIconUrl}
	<!-- Tier 1: Native Android PackageManager icon -->
	<span
		data-icon-tier="native"
		class="grid flex-none place-items-center overflow-hidden bg-m-fill {tileRadius}"
		style="width: {size}px; height: {size}px;"
		aria-hidden="true"
	>
		<img
			src={safeNativeIconUrl}
			alt=""
			width={size}
			height={size}
			decoding="async"
			class="block h-full w-full object-cover"
			aria-hidden="true"
		/>
	</span>
{:else if imageSrc || isMulticolorInline}
	<!-- Tier 2a: High-fidelity multicolor brand assets -->
	{#if tile}
		<span
			data-icon-tier="brand"
			data-brand-id={normalizedId}
			class="grid flex-none place-items-center overflow-hidden {tileRadius} {multicolorTileClass}"
			style="width: {size}px; height: {size}px;"
			aria-hidden="true"
		>
			<span class="grid place-items-center" style="width: {glyphSize}px; height: {glyphSize}px;">
				{@render multicolorGlyph(normalizedId, glyphSize)}
			</span>
		</span>
	{:else}
		{@render multicolorGlyph(normalizedId, glyphSize)}
	{/if}
{:else if brandEntry && brandTone}
	<!-- Tier 2b: Dynamic 500+ offline brand dictionary with auto WCAG light/dark contrast -->
	{#if tile}
		{#if brandTone.isNeutral}
			<span
				data-icon-tier="brand"
				data-brand-id={brandEntry.id}
				class="grid flex-none place-items-center overflow-hidden bg-m-fill text-m-text {tileRadius}"
				style="width: {size}px; height: {size}px;"
				aria-hidden="true"
			>
				<svg
					width={glyphSize}
					height={glyphSize}
					viewBox="0 0 24 24"
					fill="currentColor"
					class="block"
					aria-hidden="true"
				>
					<path d={brandEntry.path} />
				</svg>
			</span>
		{:else}
			<span
				data-icon-tier="brand"
				data-brand-id={brandEntry.id}
				class="grid flex-none place-items-center overflow-hidden bg-[var(--b-bg)] text-[var(--b-fg)] m-dark:bg-[var(--b-bg-d)] m-dark:text-[var(--b-fg-d)] {tileRadius}"
				style="width: {size}px; height: {size}px; --b-fg: {brandTone.lightFg}; --b-fg-d: {brandTone.darkFg}; --b-bg: {brandTone.lightBg}; --b-bg-d: {brandTone.darkBg};"
				aria-hidden="true"
			>
				<svg
					width={glyphSize}
					height={glyphSize}
					viewBox="0 0 24 24"
					fill="currentColor"
					class="block"
					aria-hidden="true"
				>
					<path d={brandEntry.path} />
				</svg>
			</span>
		{/if}
	{:else if brandTone.isNeutral}
		<svg
			data-icon-tier="brand"
			data-brand-id={brandEntry.id}
			width={glyphSize}
			height={glyphSize}
			viewBox="0 0 24 24"
			fill="currentColor"
			class="block text-m-text"
			aria-hidden="true"
		>
			<path d={brandEntry.path} />
		</svg>
	{:else}
		<svg
			data-icon-tier="brand"
			data-brand-id={brandEntry.id}
			width={glyphSize}
			height={glyphSize}
			viewBox="0 0 24 24"
			fill="currentColor"
			class="block text-[var(--b-fg)] m-dark:text-[var(--b-fg-d)]"
			style="--b-fg: {brandTone.lightFg}; --b-fg-d: {brandTone.darkFg};"
			aria-hidden="true"
		>
			<path d={brandEntry.path} />
		</svg>
	{/if}
{:else if fallbackVisual}
	<!-- Tier 3: Deterministic quiet alignment fallback for unrecognized domains / IPs -->
	{#if fallbackVisual.kind === 'ip'}
		<span
			data-icon-tier="fallback"
			data-fallback-kind="ip"
			class="grid flex-none place-items-center overflow-hidden bg-m-fill text-m-sub {tileRadius}"
			style="width: {size}px; height: {size}px;"
			aria-hidden="true"
		>
			<Server size={fallbackIconSize} strokeWidth={1.85} />
		</span>
	{:else if fallbackVisual.kind === 'initial'}
		<span
			data-icon-tier="fallback"
			data-fallback-kind="initial"
			class="grid flex-none select-none place-items-center overflow-hidden font-semibold leading-none {tileRadius} {FALLBACK_TONE_CLASSES[fallbackVisual.toneIndex % FALLBACK_TONE_CLASSES.length]}"
			style="width: {size}px; height: {size}px; font-size: {fallbackFontSize}px;"
			aria-hidden="true"
		>
			{fallbackVisual.glyph}
		</span>
	{:else}
		<span
			data-icon-tier="fallback"
			data-fallback-kind="globe"
			class="grid flex-none place-items-center overflow-hidden bg-m-fill text-m-muted {tileRadius}"
			style="width: {size}px; height: {size}px;"
			aria-hidden="true"
		>
			<Globe size={fallbackIconSize} strokeWidth={1.85} />
		</span>
	{/if}
{/if}
