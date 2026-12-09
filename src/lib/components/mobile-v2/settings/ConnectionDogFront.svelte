<script lang="ts">
	import crabFrontImg from '$lib/assets/connection-crab/crab-front.png';
	import type { ConnectionDogStyle } from '$lib/features/mobile-v2/state.svelte';

	let {
		style,
		class: className = '',
	}: {
		style: ConnectionDogStyle;
		class?: string;
	} = $props();

	const uid = $props.id();
	const id = (name: string) => `m-dog-front-${uid}-${name}`;
</script>

<svg
	viewBox="0 -26 200 226"
	preserveAspectRatio="xMidYMax meet"
	fill="none"
	aria-hidden="true"
	class="block h-full w-full {className}"
>
	<defs>
		<filter id={id('shadow')} x="-18%" y="-12%" width="136%" height="132%">
			<feDropShadow dx="0" dy="3.5" stdDeviation="4" flood-color="#2C241E" flood-opacity="0.11" />
		</filter>

		{#if style === 'yellow'}
			<clipPath id={id('head-clip')}>
				<path
					d="M 100 39 C 122 39 135 50 138 69 C 141 87 141 103 137 116 C 132 132 118 145 100 145 C 82 145 68 132 63 116 C 59 103 59 87 62 69 C 65 50 78 39 100 39 Z"
				/>
			</clipPath>
			<clipPath id={id('chest-clip')}>
				<path
					d="M 74 134 C 63 152 57 174 55.5 202 L 144.5 202 C 143 174 137 152 126 134 Z"
				/>
			</clipPath>
			<linearGradient id={id('chest-fill')} x1="100" y1="136" x2="100" y2="200" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#FFFFFF" />
				<stop offset="56%" stop-color="#FBF8F3" />
				<stop offset="100%" stop-color="#F2EBE1" />
			</linearGradient>
			<linearGradient id={id('fur-fill')} x1="100" y1="39" x2="100" y2="124" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#EDA94E" />
				<stop offset="48%" stop-color="#DC9339" />
				<stop offset="100%" stop-color="#C47825" />
			</linearGradient>
			<radialGradient id={id('ear-l')} cx="62%" cy="32%" r="74%">
				<stop offset="0%" stop-color="#E4A24B" />
				<stop offset="52%" stop-color="#BD7426" />
				<stop offset="100%" stop-color="#965117" />
			</radialGradient>
			<radialGradient id={id('ear-r')} cx="38%" cy="32%" r="74%">
				<stop offset="0%" stop-color="#E4A24B" />
				<stop offset="52%" stop-color="#BD7426" />
				<stop offset="100%" stop-color="#965117" />
			</radialGradient>
			<linearGradient id={id('head-stroke')} x1="100" y1="39" x2="100" y2="145" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#9C6F45" />
				<stop offset="62%" stop-color="#9E744D" />
				<stop offset="76%" stop-color="#AE9D8D" />
				<stop offset="100%" stop-color="#AE9D8D" />
			</linearGradient>
			<radialGradient id={id('eye-iris')} cx="54%" cy="66%" r="58%">
				<stop offset="0%" stop-color="#533019" />
				<stop offset="52%" stop-color="#22120B" />
				<stop offset="100%" stop-color="#110906" />
			</radialGradient>
			<radialGradient id={id('nose-fill')} cx="38%" cy="28%" r="72%">
				<stop offset="0%" stop-color="#4B4039" />
				<stop offset="46%" stop-color="#221B17" />
				<stop offset="100%" stop-color="#110E0B" />
			</radialGradient>
		{:else if style === 'black'}
			<clipPath id={id('head-clip')}>
				<path
					d="M 100 39 C 122 39 135 50 138 69 C 141 87 141 103 137 116 C 132 132 118 145 100 145 C 82 145 68 132 63 116 C 59 103 59 87 62 69 C 65 50 78 39 100 39 Z"
				/>
			</clipPath>
			<clipPath id={id('chest-clip')}>
				<path
					d="M 74 134 C 63 152 57 174 55.5 202 L 144.5 202 C 143 174 137 152 126 134 Z"
				/>
			</clipPath>
			<linearGradient id={id('chest-fill')} x1="100" y1="136" x2="100" y2="200" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#FFFFFF" />
				<stop offset="58%" stop-color="#F7F9FC" />
				<stop offset="100%" stop-color="#ECEFF6" />
			</linearGradient>
			<linearGradient id={id('fur-fill')} x1="100" y1="39" x2="100" y2="118" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#353A47" />
				<stop offset="48%" stop-color="#22252F" />
				<stop offset="100%" stop-color="#15171F" />
			</linearGradient>
			<linearGradient id={id('brow-fill')} x1="0%" y1="0%" x2="0%" y2="100%">
				<stop offset="0%" stop-color="#F2B25F" />
				<stop offset="100%" stop-color="#D48836" />
			</linearGradient>
			<radialGradient id={id('ear-l')} cx="62%" cy="32%" r="76%">
				<stop offset="0%" stop-color="#3A404F" />
				<stop offset="52%" stop-color="#1E212A" />
				<stop offset="100%" stop-color="#111319" />
			</radialGradient>
			<radialGradient id={id('ear-r')} cx="38%" cy="32%" r="76%">
				<stop offset="0%" stop-color="#3A404F" />
				<stop offset="52%" stop-color="#1E212A" />
				<stop offset="100%" stop-color="#111319" />
			</radialGradient>
			<linearGradient id={id('head-stroke')} x1="100" y1="39" x2="100" y2="145" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#3E4453" />
				<stop offset="60%" stop-color="#454B5A" />
				<stop offset="76%" stop-color="#8D93A2" />
				<stop offset="100%" stop-color="#8D93A2" />
			</linearGradient>
			<radialGradient id={id('eye-iris')} cx="54%" cy="66%" r="58%">
				<stop offset="0%" stop-color="#383432" />
				<stop offset="55%" stop-color="#14151B" />
				<stop offset="100%" stop-color="#090A0E" />
			</radialGradient>
			<radialGradient id={id('nose-fill')} cx="38%" cy="28%" r="72%">
				<stop offset="0%" stop-color="#464B58" />
				<stop offset="46%" stop-color="#1D2028" />
				<stop offset="100%" stop-color="#0D0F14" />
			</radialGradient>
		{:else if style === 'brown'}
			<clipPath id={id('head-clip')}>
				<path
					d="M 100 37 C 130 37 148 56 150 86 C 151.5 113 139 146 100 146.5 C 61 146 48.5 113 50 86 C 52 56 70 37 100 37 Z"
				/>
			</clipPath>
			<clipPath id={id('chest-clip')}>
				<path
					d="M 73 135 C 61.5 153 55.5 175 54 202 L 146 202 C 144.5 175 138.5 153 127 135 Z"
				/>
			</clipPath>
			<linearGradient id={id('chest-fill')} x1="100" y1="138" x2="100" y2="200" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#FFFFFF" />
				<stop offset="58%" stop-color="#FAF6F1" />
				<stop offset="100%" stop-color="#F1E9DF" />
			</linearGradient>
			<linearGradient id={id('head-white')} x1="100" y1="37" x2="100" y2="146.5" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#FFFFFF" />
				<stop offset="82%" stop-color="#FFFFFF" />
				<stop offset="100%" stop-color="#F6F1EA" />
			</linearGradient>
			<linearGradient id={id('patch-fill')} x1="112" y1="58" x2="148" y2="116" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#C18866" />
				<stop offset="54%" stop-color="#A16646" />
				<stop offset="100%" stop-color="#844E32" />
			</linearGradient>
			<radialGradient id={id('ear-l')} cx="74%" cy="34%" r="78%">
				<stop offset="0%" stop-color="#BE8664" />
				<stop offset="54%" stop-color="#945B3E" />
				<stop offset="100%" stop-color="#6B3C26" />
			</radialGradient>
			<radialGradient id={id('ear-r')} cx="26%" cy="34%" r="78%">
				<stop offset="0%" stop-color="#BE8664" />
				<stop offset="54%" stop-color="#945B3E" />
				<stop offset="100%" stop-color="#6B3C26" />
			</radialGradient>
			<linearGradient id={id('collar-fill')} x1="67" y1="154" x2="133" y2="154" gradientUnits="userSpaceOnUse">
				<stop offset="0%" stop-color="#7E1119" />
				<stop offset="28%" stop-color="#A81E27" />
				<stop offset="50%" stop-color="#C8363F" />
				<stop offset="72%" stop-color="#A61C25" />
				<stop offset="100%" stop-color="#781018" />
			</linearGradient>
			<radialGradient id={id('eye-iris')} cx="54%" cy="66%" r="58%">
				<stop offset="0%" stop-color="#603620" />
				<stop offset="54%" stop-color="#2D150D" />
				<stop offset="100%" stop-color="#180A06" />
			</radialGradient>
			<radialGradient id={id('nose-fill')} cx="38%" cy="28%" r="72%">
				<stop offset="0%" stop-color="#643D2D" />
				<stop offset="48%" stop-color="#3A1C14" />
				<stop offset="100%" stop-color="#210D08" />
			</radialGradient>
		{/if}
	</defs>

	<g filter={`url(#${id('shadow')})`}>
		{#if style === 'yellow'}
			<!-- Chest / Shoulders -->
			<g clip-path={`url(#${id('chest-clip')})`}>
				<path
					d="M 74 134 C 63 152 57 174 55.5 202 L 144.5 202 C 143 174 137 152 126 134 Z"
					fill={`url(#${id('chest-fill')})`}
				/>
				<!-- Soft side shading -->
				<path d="M 55.5 170 Q 64 185 65 202 L 54 202 Z" fill="#EAE1D6" opacity="0.65" />
				<path d="M 144.5 170 Q 136 185 135 202 L 146 202 Z" fill="#EAE1D6" opacity="0.65" />
				<!-- Under-chin neck shadow -->
				<ellipse cx="100" cy="144" rx="33" ry="13.5" fill="#E8E1D6" opacity="0.92" />
				<!-- Chest crease and inner leg lines -->
				<path d="M 87.5 166 Q 100 171 112.5 166" stroke="#DFD6C9" stroke-width="1.9" stroke-linecap="round" />
				<path d="M 74 176 Q 75.2 189 74.5 202" stroke="#E2D9CC" stroke-width="2" stroke-linecap="round" />
				<path d="M 126 176 Q 124.8 189 125.5 202" stroke="#E2D9CC" stroke-width="2" stroke-linecap="round" />
			</g>
			<path
				d="M 74 136 C 63 153 57 174 55.5 201 M 126 136 C 137 153 143 174 144.5 201"
				stroke="#B09E8E"
				stroke-width="2.4"
				stroke-linecap="round"
			/>

			<!-- Head -->
			<g clip-path={`url(#${id('head-clip')})`}>
				<rect x="55" y="36" width="90" height="114" fill={`url(#${id('fur-fill')})`} />
				<!-- Narrow white forehead blaze flaring seamlessly into white muzzle -->
				<path
					d="M 100 39
						C 106.5 39 111.5 44.5 110.5 52.5
						C 109.5 60 105.6 69 104.8 81
						C 104.4 89 105.4 95.5 111.5 99.5
						C 120 104 128.5 107.5 134 119.5
						L 142 130 L 142 150 L 58 150 L 58 130 L 66 119.5
						C 71.5 107.5 80 104 88.5 99.5
						C 94.6 95.5 95.6 89 95.2 81
						C 94.4 69 90.5 60 89.5 52.5
						C 88.5 44.5 93.5 39 100 39 Z"
					fill="#FFFFFF"
				/>
				<!-- Delicate muzzle brow shading -->
				<path d="M 79 106.5 Q 89 102.5 96 104.5" stroke="#ECE2D7" stroke-width="1.4" stroke-linecap="round" />
				<path d="M 121 106.5 Q 111 102.5 104 104.5" stroke="#ECE2D7" stroke-width="1.4" stroke-linecap="round" />
			</g>
			<!-- Head outline -->
			<path
				d="M 100 39 C 122 39 135 50 138 69 C 141 87 141 103 137 116 C 132 132 118 145 100 145 C 82 145 68 132 63 116 C 59 103 59 87 62 69 C 65 50 78 39 100 39 Z"
				stroke={`url(#${id('head-stroke')})`}
				stroke-width="2.4"
			/>

			<!-- Left & Right compact V-drop ears -->
			<path
				d="M 73.5 44.5
					C 60 40.5 41 44.5 36 56
					C 31.5 66.5 38 86 48 100
					C 52 105.5 57.5 106.5 60.5 101
					C 64 94.5 65 79 67.5 65
					C 69.5 54.5 72 48 73.5 44.5 Z"
				fill={`url(#${id('ear-l')})`}
				stroke="#844916"
				stroke-width="2.4"
				stroke-linejoin="round"
			/>
			<path d="M 67.5 49.5 Q 61.2 63 59.5 77.5" stroke="#9C5B1E" stroke-width="1.7" stroke-linecap="round" opacity="0.82" />

			<path
				d="M 126.5 44.5
					C 140 40.5 159 44.5 164 56
					C 168.5 66.5 162 86 152 100
					C 148 105.5 142.5 106.5 139.5 101
					C 136 94.5 135 79 132.5 65
					C 130.5 54.5 128 48 126.5 44.5 Z"
				fill={`url(#${id('ear-r')})`}
				stroke="#844916"
				stroke-width="2.4"
				stroke-linejoin="round"
			/>
			<path d="M 132.5 49.5 Q 138.8 63 140.5 77.5" stroke="#9C5B1E" stroke-width="1.7" stroke-linecap="round" opacity="0.82" />

			<!-- Glossy dark brown eyes -->
			{#each [78, 122] as ex}
				<circle cx={ex} cy="91.5" r="8.2" fill={`url(#${id('eye-iris')})`} stroke="#2B160C" stroke-width="0.7" />
				<path
					d={`M ${ex - 4.8} 95.8 Q ${ex} 99.4 ${ex + 4.8} 95.8`}
					stroke="#6A3E20"
					stroke-width="1.35"
					stroke-linecap="round"
					opacity="0.75"
				/>
				<circle cx={ex - 2.8} cy="88.7" r="2.75" fill="#FFFFFF" />
				<circle cx={ex + 3} cy="94.5" r="1.15" fill="#FFFFFF" opacity="0.85" />
			{/each}

			<!-- Nose, smile, chin crease -->
			<path
				d="M 100 108.5 C 106.6 108.5 109.6 110.4 109.2 113.8 C 108.6 117.8 103.8 122.4 100 122.4 C 96.2 122.4 91.4 117.8 90.8 113.8 C 90.4 110.4 93.4 108.5 100 108.5 Z"
				fill={`url(#${id('nose-fill')})`}
			/>
			<ellipse cx="97.2" cy="111.5" rx="3.4" ry="1.6" transform="rotate(-11 97.2 111.5)" fill="#A49D98" opacity="0.68" />
			<path
				d="M 100 122 L 100 129.4 M 86.5 127.6 C 89.6 132.8 97 133.2 100 129.2 C 103 133.2 110.4 132.8 113.5 127.6"
				stroke="#5A4033"
				stroke-width="2.5"
				stroke-linecap="round"
				stroke-linejoin="round"
			/>
			<path d="M 95.5 137.8 Q 100 139.8 104.5 137.8" stroke="#CBBAA8" stroke-width="1.7" stroke-linecap="round" />

		{:else if style === 'black'}
			<!-- Chest / Shoulders -->
			<g clip-path={`url(#${id('chest-clip')})`}>
				<path
					d="M 74 134 C 63 152 57 174 55.5 202 L 144.5 202 C 143 174 137 152 126 134 Z"
					fill={`url(#${id('chest-fill')})`}
				/>
				<path d="M 55.5 170 Q 64 185 65 202 L 54 202 Z" fill="#E3E7F0" opacity="0.65" />
				<path d="M 144.5 170 Q 136 185 135 202 L 146 202 Z" fill="#E3E7F0" opacity="0.65" />
				<ellipse cx="100" cy="144" rx="33" ry="13.5" fill="#E2E5EE" opacity="0.94" />
				<path d="M 87.5 166 Q 100 171 112.5 166" stroke="#D9DDE8" stroke-width="1.9" stroke-linecap="round" />
				<path d="M 74 176 Q 75.2 189 74.5 202" stroke="#DCE0EB" stroke-width="2" stroke-linecap="round" />
				<path d="M 126 176 Q 124.8 189 125.5 202" stroke="#DCE0EB" stroke-width="2" stroke-linecap="round" />
			</g>
			<path
				d="M 74 136 C 63 153 57 174 55.5 201 M 126 136 C 137 153 143 174 144.5 201"
				stroke="#8F95A4"
				stroke-width="2.4"
				stroke-linecap="round"
			/>

			<!-- Head -->
			<g clip-path={`url(#${id('head-clip')})`}>
				<rect x="55" y="36" width="90" height="114" fill={`url(#${id('fur-fill')})`} />
				<!-- Warm tan tri-color cheek wedges -->
				<path d="M 58 102 Q 69 107 76 113 Q 70 119 65 124 L 57 116 Z" fill="#D1873A" />
				<path d="M 142 102 Q 131 107 124 113 Q 130 119 135 124 L 143 116 Z" fill="#D1873A" />
				<!-- Pointed white nose bridge flaring cleanly into white muzzle -->
				<path
					d="M 100 81.5
						L 106.5 98.5
						C 108.5 102.5 113 105.5 121 109.5
						C 127 112.5 131.5 117 134.5 123
						L 142 132 L 142 150 L 58 150 L 58 132 L 65.5 123
						C 68.5 117 73 112.5 79 109.5
						C 87 105.5 91.5 102.5 93.5 98.5
						Z"
					fill="#FFFFFF"
				/>
				<!-- Signature golden-tan eyebrow dots -->
				<ellipse cx="83" cy="76.2" rx="6.2" ry="3.7" transform="rotate(-14 83 76.2)" fill={`url(#${id('brow-fill')})`} />
				<ellipse cx="117" cy="76.2" rx="6.2" ry="3.7" transform="rotate(14 117 76.2)" fill={`url(#${id('brow-fill')})`} />
			</g>
			<!-- Head outline -->
			<path
				d="M 100 39 C 122 39 135 50 138 69 C 141 87 141 103 137 116 C 132 132 118 145 100 145 C 82 145 68 132 63 116 C 59 103 59 87 62 69 C 65 50 78 39 100 39 Z"
				stroke={`url(#${id('head-stroke')})`}
				stroke-width="2.4"
			/>

			<!-- Left & Right charcoal V-drop ears -->
			<path
				d="M 73.5 44.5
					C 60 40.5 41 44.5 36 56
					C 31.5 66.5 38 86 48 100
					C 52 105.5 57.5 106.5 60.5 101
					C 64 94.5 65 79 67.5 65
					C 69.5 54.5 72 48 73.5 44.5 Z"
				fill={`url(#${id('ear-l')})`}
				stroke="#444A59"
				stroke-width="2.4"
				stroke-linejoin="round"
			/>
			<path d="M 67.5 49.5 Q 61.2 63 59.5 77.5" stroke="#454B5A" stroke-width="1.7" stroke-linecap="round" opacity="0.88" />

			<path
				d="M 126.5 44.5
					C 140 40.5 159 44.5 164 56
					C 168.5 66.5 162 86 152 100
					C 148 105.5 142.5 106.5 139.5 101
					C 136 94.5 135 79 132.5 65
					C 130.5 54.5 128 48 126.5 44.5 Z"
				fill={`url(#${id('ear-r')})`}
				stroke="#444A59"
				stroke-width="2.4"
				stroke-linejoin="round"
			/>
			<path d="M 132.5 49.5 Q 138.8 63 140.5 77.5" stroke="#454B5A" stroke-width="1.7" stroke-linecap="round" opacity="0.88" />

			<!-- Bright luminous black eyes with soft lower rim so they stay crisp on charcoal -->
			{#each [78, 122] as ex}
				<circle cx={ex} cy="91.5" r="8.2" fill={`url(#${id('eye-iris')})`} />
				<path
					d={`M ${ex - 6.6} 95.4 Q ${ex} 100.8 ${ex + 6.6} 95.4`}
					stroke="#6A707E"
					stroke-width="1.6"
					stroke-linecap="round"
					opacity="0.82"
				/>
				<circle cx={ex - 2.8} cy="88.7" r="2.8" fill="#FFFFFF" />
				<circle cx={ex + 3} cy="94.5" r="1.2" fill="#FFFFFF" opacity="0.88" />
			{/each}

			<!-- Nose, smile, chin crease -->
			<path
				d="M 100 108.5 C 106.6 108.5 109.6 110.4 109.2 113.8 C 108.6 117.8 103.8 122.4 100 122.4 C 96.2 122.4 91.4 117.8 90.8 113.8 C 90.4 110.4 93.4 108.5 100 108.5 Z"
				fill={`url(#${id('nose-fill')})`}
			/>
			<ellipse cx="97.2" cy="111.5" rx="3.4" ry="1.6" transform="rotate(-11 97.2 111.5)" fill="#9CA1AC" opacity="0.72" />
			<path
				d="M 100 122 L 100 129.4 M 86.5 127.6 C 89.6 132.8 97 133.2 100 129.2 C 103 133.2 110.4 132.8 113.5 127.6"
				stroke="#444956"
				stroke-width="2.5"
				stroke-linecap="round"
				stroke-linejoin="round"
			/>
			<path d="M 95.5 137.8 Q 100 139.8 104.5 137.8" stroke="#C0C6D2" stroke-width="1.7" stroke-linecap="round" />

		{:else if style === 'brown'}
			<!-- Cocoa: Chest / Shoulders -->
			<g clip-path={`url(#${id('chest-clip')})`}>
				<path
					d="M 73 135 C 61.5 153 55.5 175 54 202 L 146 202 C 144.5 175 138.5 153 127 135 Z"
					fill={`url(#${id('chest-fill')})`}
				/>
				<path d="M 54 172 Q 62.5 186 63.5 202 L 52 202 Z" fill="#EAE0D5" opacity="0.6" />
				<path d="M 146 172 Q 137.5 186 136.5 202 L 148 202 Z" fill="#EAE0D5" opacity="0.6" />
				<!-- Subtle shadow beneath collar -->
				<path d="M 65 159 Q 100 170 135 159 L 137 167 Q 100 177 63 167 Z" fill="#EDE1DE" opacity="0.9" />
				<path d="M 73.5 177 Q 74.5 190 73.8 202" stroke="#E4DBD0" stroke-width="2" stroke-linecap="round" />
				<path d="M 126.5 177 Q 125.5 190 126.2 202" stroke="#E4DBD0" stroke-width="2" stroke-linecap="round" />
			</g>
			<path
				d="M 73 137 C 61.5 154 55.5 175 54 201 M 127 137 C 138.5 154 144.5 175 146 201"
				stroke="#C0B0A1"
				stroke-width="2.4"
				stroke-linecap="round"
			/>

			<!-- Slim dark-red collar (clearly showing pure white chest fur below) -->
			<path
				d="M 67.5 150.5 Q 100 158 132.5 150.5 C 134.2 153 134.8 156.5 133.5 159.8 Q 100 167.8 66.5 159.8 C 65.2 156.5 65.8 153 67.5 150.5 Z"
				fill={`url(#${id('collar-fill')})`}
				stroke="#6A0D15"
				stroke-width="1.65"
				stroke-linejoin="round"
			/>
			<path
				d="M 71 153.2 Q 100 160.2 129 153.2"
				stroke="#DE6D75"
				stroke-width="1.2"
				stroke-linecap="round"
				opacity="0.48"
			/>

			<!-- Cocoa's wide, long, round-bottomed plush cocoa drop-ears (tucked behind round head) -->
			<path
				d="M 64 51
					C 44 47 26 65 23 91
					C 20.5 113 28 131 41.5 131.5
					C 50 131.8 55 126 57.5 118
					L 61 60 Z"
				fill={`url(#${id('ear-l')})`}
				stroke="#5E311B"
				stroke-width="2.4"
				stroke-linejoin="round"
			/>
			<path
				d="M 136 51
					C 156 47 174 65 177 91
					C 179.5 113 172 131 158.5 131.5
					C 150 131.8 145 126 142.5 118
					L 139 60 Z"
				fill={`url(#${id('ear-r')})`}
				stroke="#5E311B"
				stroke-width="2.4"
				stroke-linejoin="round"
			/>

			<!-- Cocoa's rounder, fuller white head with warm right-eye cocoa patch -->
			<g clip-path={`url(#${id('head-clip')})`}>
				<rect x="46" y="34" width="108" height="116" fill={`url(#${id('head-white')})`} />
				<!-- Soft subtle warm shade along left cheek edge -->
				<path d="M 50 74 C 54 95 57 118 72 137 L 48 137 L 48 74 Z" fill="#F2ECE5" opacity="0.55" />
				<!-- Right-eye warm cocoa patch (leaving wide bright white forehead and left cheek) -->
				<path
					d="M 146 57
						C 132 52 117 57 111.5 72
						C 106.5 85.5 107 101 114.5 109.5
						C 122 117 136 117.5 151 114
						L 154 57 Z"
					fill={`url(#${id('patch-fill')})`}
				/>
			</g>
			<!-- Head outline (warm taupe over white, subtle cocoa on right patch side) -->
			<path
				d="M 100 37 C 130 37 148 56 150 86 C 151.5 113 139 146 100 146.5 C 61 146 48.5 113 50 86 C 52 56 70 37 100 37 Z"
				stroke="#BFAEA0"
				stroke-width="2.4"
			/>
			<path
				d="M 142.5 58 C 147.8 66.5 150 76.5 150 86.5 C 150.2 96.5 148.6 105.5 146.2 113.5"
				stroke="#8A5538"
				stroke-width="2.4"
				stroke-linecap="round"
			/>

			<!-- Gentle deep chocolate eyes with soft sclera & upper eyelid -->
			{#each [77, 123] as ex}
				<ellipse cx={ex} cy="92.5" rx="8.6" ry="7.6" fill="#FDFBF9" stroke="#B6A396" stroke-width="0.9" />
				<circle cx={ex + (ex < 100 ? 0.5 : -0.5)} cy="92.5" r="6.6" fill={`url(#${id('eye-iris')})`} />
				<path
					d={`M ${ex - 9.2} 89.6 Q ${ex} 83.2 ${ex + 9.2} 89.6`}
					stroke="#6A422D"
					stroke-width="2.1"
					stroke-linecap="round"
				/>
				<circle cx={ex - 2.3} cy="90.1" r="2.55" fill="#FFFFFF" />
				<circle cx={ex + 2.8} cy="94.9" r="1.05" fill="#FFFFFF" opacity="0.88" />
			{/each}

			<!-- Chocolate brown nose, gentle smile, chin crease -->
			<path
				d="M 100 109 C 106.8 109 109.8 111 109.4 114.6 C 108.8 118.8 104 123.4 100 123.4 C 96 123.4 91.2 118.8 90.6 114.6 C 90.2 111 93.2 109 100 109 Z"
				fill={`url(#${id('nose-fill')})`}
			/>
			<ellipse cx="97.2" cy="112" rx="3.4" ry="1.6" transform="rotate(-11 97.2 112)" fill="#966F5E" opacity="0.65" />
			<path
				d="M 100 123 L 100 130.5 M 87.5 128.8 C 90.5 133.8 97.2 134 100 130.2 C 102.8 134 109.5 133.8 112.5 128.8"
				stroke="#694A3D"
				stroke-width="2.5"
				stroke-linecap="round"
				stroke-linejoin="round"
			/>
			<path d="M 95.8 139.2 Q 100 141 104.2 139.2" stroke="#D2C4B7" stroke-width="1.7" stroke-linecap="round" />
		{:else if style === 'crab'}
			<!-- Teacup hermit crab front three-quarter portrait (with teacup) -->
			<image
				data-crab-front-portrait=""
				href={crabFrontImg}
				x="16"
				y="24"
				width="168"
				height="168"
				preserveAspectRatio="xMidYMid meet"
			/>
		{/if}
	</g>
</svg>
