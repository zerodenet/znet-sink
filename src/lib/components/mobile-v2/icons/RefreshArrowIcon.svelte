<script lang="ts">
	// Lucide RotateCw with a wider opening (~48° instead of ~24°). The arrowhead and the
	// curved arc segment leading into it are lucide's, rotated 15° counter-clockwise about
	// the centre (12,12), so the arrowhead pulls back along the arc and stays tangent to it.
	// The arc tail is moved 9° clockwise. Arrowhead shape and size are unchanged.
	let {
		size = 24,
		strokeWidth = 2,
		class: className = '',
		...rest
	}: {
		size?: number | string;
		strokeWidth?: number | string;
		class?: string;
		[key: string]: unknown;
	} = $props();
</script>

<svg
	xmlns="http://www.w3.org/2000/svg"
	width={size}
	height={size}
	viewBox="0 0 24 24"
	fill="none"
	stroke="currentColor"
	stroke-width={strokeWidth}
	stroke-linecap="round"
	stroke-linejoin="round"
	aria-hidden="true"
	{...rest}
	class={className}
>
	<path d="M20.89 13.41a9 9 0 1 1-11.22 -10.11c2.43 -0.65 5.02 -0.31 7.22 0.9L19.66 5.81" />
	<path d="M18.36 0.98L19.66 5.81L14.83 7.1" />
</svg>
