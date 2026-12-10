<script lang="ts" module>
	import type { ProxyMode } from '$lib/types/gui-api';

	const INNER_GLASS_BEVEL =
		'inset 0 2px 3px rgba(255, 255, 255, 0.65), inset 0 -4px 10px rgba(255, 255, 255, 0.28)';
	const DARK_INNER_GLASS_BEVEL =
		'inset 0 2px 3px rgba(255, 255, 255, 0.42), inset 0 -4px 10px rgba(255, 255, 255, 0.16)';

	interface OrbModePalette {
		grad: string;
		connectingGrad: string;
		highlight: string;
		backlight: string;
		bevelBorder: string;
		shadow: string;
		connectingShadow: string;
		fg: string;
		iconShadow: string;
		rings: [string, string, string];
		connectingRings: [string, string, string];
		mist: string;
		connectingMist: string;
		pulseWaveStroke: string;
		pulseWaveGlow: string;
		pulseCollar: string;
		pulseCollarGlow: string;
		dot: string;
		dotHalo: string;
		spinTrack: string;
		spinArcStart: string;
		spinArcMid: string;
		spinArcEnd: string;
		bloomRing: string;
	}

	const CONNECTED_PALETTES: Record<ProxyMode, OrbModePalette> = {
		rule: {
			grad: 'radial-gradient(circle at 38% 26%, rgba(255, 255, 255, 0.22) 0%, rgba(255, 255, 255, 0) 48%), linear-gradient(180deg, #72E88F 0%, #36CA5C 52%, #26B34B 100%)',
			connectingGrad:
				'radial-gradient(circle at 38% 26%, rgba(255, 255, 255, 0.34) 0%, rgba(255, 255, 255, 0) 50%), linear-gradient(180deg, #98F1AE 0%, #56D877 54%, #36CA5C 100%)',
			highlight:
				'radial-gradient(ellipse 68% 42% at 50% 16%, rgba(255, 255, 255, 0.48) 0%, rgba(255, 255, 255, 0.12) 55%, rgba(255, 255, 255, 0) 100%)',
			backlight:
				'radial-gradient(circle at 50% 82%, rgba(190, 255, 205, 0.34) 0%, rgba(190, 255, 205, 0) 62%)',
			bevelBorder: 'rgba(255, 255, 255, 0.34)',
			shadow: `0 0 0 3px rgba(255, 255, 255, 0.78), 0 12px 28px rgba(42, 184, 79, 0.24), 0 4px 10px rgba(42, 184, 79, 0.14), ${INNER_GLASS_BEVEL}`,
			connectingShadow: `0 0 0 3px rgba(255, 255, 255, 0.86), 0 10px 26px rgba(52, 199, 89, 0.28), 0 4px 10px rgba(52, 199, 89, 0.16), ${INNER_GLASS_BEVEL}`,
			fg: '#FFFFFF',
			iconShadow: 'drop-shadow(0 1px 2.5px rgba(15, 108, 42, 0.26))',
			rings: ['rgba(52, 199, 89, 0.24)', 'rgba(52, 199, 89, 0.15)', 'rgba(52, 199, 89, 0.085)'],
			connectingRings: ['rgba(52, 199, 89, 0.07)', 'rgba(52, 199, 89, 0.035)', 'rgba(52, 199, 89, 0.015)'],
			mist: 'radial-gradient(circle, rgba(52, 199, 89, 0.20) 0%, rgba(52, 199, 89, 0.075) 50%, rgba(52, 199, 89, 0) 74%)',
			connectingMist: 'radial-gradient(circle, rgba(52, 199, 89, 0.13) 0%, rgba(52, 199, 89, 0.045) 50%, rgba(52, 199, 89, 0) 74%)',
			pulseWaveStroke: 'rgba(42, 189, 80, 0.54)',
			pulseWaveGlow: '0 0 10px rgba(52, 199, 89, 0.18), inset 0 0 8px rgba(52, 199, 89, 0.10)',
			pulseCollar: 'rgba(52, 199, 89, 0.42)',
			pulseCollarGlow: '0 0 12px rgba(52, 199, 89, 0.24)',
			dot: '#34C759',
			dotHalo: '0 0 0 4px rgba(52, 199, 89, 0.18)',
			spinTrack: 'rgba(52, 199, 89, 0.16)',
			spinArcStart: '#B5FBC6',
			spinArcMid: '#36CA5C',
			spinArcEnd: 'rgba(52, 199, 89, 0)',
			bloomRing: 'rgba(52, 199, 89, 0.52)',
		},
		global: {
			grad: 'radial-gradient(circle at 38% 26%, rgba(255, 255, 255, 0.24) 0%, rgba(255, 255, 255, 0) 48%), linear-gradient(180deg, #FFC4D6 0%, #FA8EB2 52%, #EF6F9A 100%)',
			connectingGrad:
				'radial-gradient(circle at 38% 26%, rgba(255, 255, 255, 0.36) 0%, rgba(255, 255, 255, 0) 50%), linear-gradient(180deg, #FFD9E5 0%, #FBA7C3 54%, #F483A8 100%)',
			highlight:
				'radial-gradient(ellipse 68% 42% at 50% 16%, rgba(255, 255, 255, 0.50) 0%, rgba(255, 255, 255, 0.13) 55%, rgba(255, 255, 255, 0) 100%)',
			backlight:
				'radial-gradient(circle at 50% 82%, rgba(255, 232, 238, 0.42) 0%, rgba(255, 232, 238, 0) 62%)',
			bevelBorder: 'rgba(255, 255, 255, 0.42)',
			shadow: `0 0 0 3px rgba(255, 255, 255, 0.82), 0 12px 28px rgba(239, 111, 154, 0.24), 0 4px 10px rgba(239, 111, 154, 0.14), ${INNER_GLASS_BEVEL}`,
			connectingShadow: `0 0 0 3px rgba(255, 255, 255, 0.88), 0 10px 26px rgba(244, 122, 160, 0.28), 0 4px 10px rgba(244, 122, 160, 0.16), ${INNER_GLASS_BEVEL}`,
			fg: '#FFFFFF',
			iconShadow: 'drop-shadow(0 1px 2.5px rgba(175, 48, 92, 0.28))',
			rings: ['rgba(244, 122, 160, 0.25)', 'rgba(244, 122, 160, 0.16)', 'rgba(244, 122, 160, 0.09)'],
			connectingRings: ['rgba(244, 122, 160, 0.07)', 'rgba(244, 122, 160, 0.035)', 'rgba(244, 122, 160, 0.015)'],
			mist: 'radial-gradient(circle, rgba(244, 122, 160, 0.21) 0%, rgba(244, 122, 160, 0.08) 50%, rgba(244, 122, 160, 0) 74%)',
			connectingMist: 'radial-gradient(circle, rgba(244, 122, 160, 0.14) 0%, rgba(244, 122, 160, 0.045) 50%, rgba(244, 122, 160, 0) 74%)',
			pulseWaveStroke: 'rgba(239, 107, 150, 0.54)',
			pulseWaveGlow: '0 0 10px rgba(244, 122, 160, 0.18), inset 0 0 8px rgba(244, 122, 160, 0.10)',
			pulseCollar: 'rgba(244, 122, 160, 0.44)',
			pulseCollarGlow: '0 0 12px rgba(244, 122, 160, 0.25)',
			dot: '#F47AA0',
			dotHalo: '0 0 0 4px rgba(244, 122, 160, 0.20)',
			spinTrack: 'rgba(244, 122, 160, 0.18)',
			spinArcStart: '#FFE6EE',
			spinArcMid: '#FA8EB2',
			spinArcEnd: 'rgba(244, 122, 160, 0)',
			bloomRing: 'rgba(244, 122, 160, 0.54)',
		},
		direct: {
			grad: 'radial-gradient(circle at 38% 26%, rgba(255, 255, 255, 0.22) 0%, rgba(255, 255, 255, 0) 48%), linear-gradient(180deg, #70BDFF 0%, #2290FF 52%, #0D7EF5 100%)',
			connectingGrad:
				'radial-gradient(circle at 38% 26%, rgba(255, 255, 255, 0.34) 0%, rgba(255, 255, 255, 0) 50%), linear-gradient(180deg, #98D1FF 0%, #4EA8FF 54%, #2290FF 100%)',
			highlight:
				'radial-gradient(ellipse 68% 42% at 50% 16%, rgba(255, 255, 255, 0.48) 0%, rgba(255, 255, 255, 0.12) 55%, rgba(255, 255, 255, 0) 100%)',
			backlight:
				'radial-gradient(circle at 50% 82%, rgba(195, 232, 255, 0.36) 0%, rgba(195, 232, 255, 0) 62%)',
			bevelBorder: 'rgba(255, 255, 255, 0.34)',
			shadow: `0 0 0 3px rgba(255, 255, 255, 0.78), 0 12px 28px rgba(10, 122, 255, 0.24), 0 4px 10px rgba(10, 122, 255, 0.14), ${INNER_GLASS_BEVEL}`,
			connectingShadow: `0 0 0 3px rgba(255, 255, 255, 0.86), 0 10px 26px rgba(10, 122, 255, 0.28), 0 4px 10px rgba(10, 122, 255, 0.16), ${INNER_GLASS_BEVEL}`,
			fg: '#FFFFFF',
			iconShadow: 'drop-shadow(0 1px 2.5px rgba(0, 74, 178, 0.26))',
			rings: ['rgba(0, 122, 255, 0.23)', 'rgba(0, 122, 255, 0.145)', 'rgba(0, 122, 255, 0.085)'],
			connectingRings: ['rgba(0, 122, 255, 0.07)', 'rgba(0, 122, 255, 0.035)', 'rgba(0, 122, 255, 0.015)'],
			mist: 'radial-gradient(circle, rgba(16, 132, 255, 0.19) 0%, rgba(16, 132, 255, 0.075) 50%, rgba(16, 132, 255, 0) 74%)',
			connectingMist: 'radial-gradient(circle, rgba(16, 132, 255, 0.13) 0%, rgba(16, 132, 255, 0.045) 50%, rgba(16, 132, 255, 0) 74%)',
			pulseWaveStroke: 'rgba(0, 122, 255, 0.50)',
			pulseWaveGlow: '0 0 10px rgba(0, 122, 255, 0.17), inset 0 0 8px rgba(0, 122, 255, 0.10)',
			pulseCollar: 'rgba(10, 132, 255, 0.42)',
			pulseCollarGlow: '0 0 12px rgba(10, 132, 255, 0.24)',
			dot: '#0A84FF',
			dotHalo: '0 0 0 4px rgba(10, 132, 255, 0.18)',
			spinTrack: 'rgba(0, 122, 255, 0.16)',
			spinArcStart: '#C0E4FF',
			spinArcMid: '#2290FF',
			spinArcEnd: 'rgba(0, 122, 255, 0)',
			bloomRing: 'rgba(0, 122, 255, 0.50)',
		},
	};

	const OFF_PALETTE: OrbModePalette = {
		grad: 'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #F6F7FB 55%, #E9ECF3 100%)',
		connectingGrad:
			'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #F6F7FB 55%, #E9ECF3 100%)',
		highlight:
			'radial-gradient(ellipse 68% 42% at 50% 16%, rgba(255, 255, 255, 0.82) 0%, rgba(255, 255, 255, 0.22) 55%, rgba(255, 255, 255, 0) 100%)',
		backlight:
			'radial-gradient(circle at 50% 84%, rgba(255, 255, 255, 0.65) 0%, rgba(255, 255, 255, 0) 60%)',
		bevelBorder: 'rgba(255, 255, 255, 0.90)',
		shadow:
			'0 0 0 1px rgba(60, 60, 67, 0.075), 0 0 0 3px rgba(255, 255, 255, 0.72), 0 10px 24px rgba(60, 60, 67, 0.10), 0 3px 8px rgba(60, 60, 67, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(142, 142, 147, 0.10)',
		connectingShadow:
			'0 0 0 1px rgba(60, 60, 67, 0.075), 0 0 0 3px rgba(255, 255, 255, 0.72), 0 10px 24px rgba(60, 60, 67, 0.10), 0 3px 8px rgba(60, 60, 67, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(142, 142, 147, 0.10)',
		fg: '#8E8E93',
		iconShadow: 'drop-shadow(0 1px 1px rgba(255, 255, 255, 0.85))',
		rings: ['rgba(142, 142, 147, 0.06)', 'rgba(142, 142, 147, 0.03)', 'rgba(142, 142, 147, 0.01)'],
		connectingRings: ['rgba(142, 142, 147, 0.06)', 'rgba(142, 142, 147, 0.03)', 'rgba(142, 142, 147, 0.01)'],
		mist: 'transparent',
		connectingMist: 'transparent',
		pulseWaveStroke: 'transparent',
		pulseWaveGlow: 'none',
		pulseCollar: 'transparent',
		pulseCollarGlow: 'none',
		dot: '#C7C7CC',
		dotHalo: '0 0 0 4px rgba(142, 142, 147, 0.14)',
		spinTrack: 'rgba(142, 142, 147, 0.16)',
		spinArcStart: '#FFFFFF',
		spinArcMid: '#8E8E93',
		spinArcEnd: 'rgba(142, 142, 147, 0)',
		bloomRing: 'rgba(142, 142, 147, 0.25)',
	};

	const DARK_CONNECTED: Record<ProxyMode, OrbModePalette> = {
		rule: {
			...CONNECTED_PALETTES.rule,
			highlight:
				'radial-gradient(ellipse 68% 42% at 50% 16%, rgba(255, 255, 255, 0.34) 0%, rgba(255, 255, 255, 0.08) 55%, rgba(255, 255, 255, 0) 100%)',
			backlight:
				'radial-gradient(circle at 50% 82%, rgba(190, 255, 205, 0.22) 0%, rgba(190, 255, 205, 0) 62%)',
			bevelBorder: 'rgba(255, 255, 255, 0.22)',
			shadow: `0 0 0 3px rgba(255, 255, 255, 0.08), 0 12px 30px rgba(42, 184, 79, 0.32), 0 4px 12px rgba(0, 0, 0, 0.45), ${DARK_INNER_GLASS_BEVEL}`,
			connectingShadow: `0 0 0 3px rgba(255, 255, 255, 0.12), 0 10px 28px rgba(52, 199, 89, 0.36), 0 4px 12px rgba(0, 0, 0, 0.45), ${DARK_INNER_GLASS_BEVEL}`,
			rings: ['rgba(50, 211, 94, 0.28)', 'rgba(50, 211, 94, 0.18)', 'rgba(50, 211, 94, 0.10)'],
			connectingRings: ['rgba(50, 211, 94, 0.13)', 'rgba(50, 211, 94, 0.065)', 'rgba(50, 211, 94, 0.03)'],
			mist: 'radial-gradient(circle, rgba(50, 211, 94, 0.27) 0%, rgba(50, 211, 94, 0.10) 50%, rgba(50, 211, 94, 0) 74%)',
			connectingMist: 'radial-gradient(circle, rgba(50, 211, 94, 0.20) 0%, rgba(50, 211, 94, 0.065) 50%, rgba(50, 211, 94, 0) 74%)',
			pulseWaveStroke: 'rgba(74, 232, 118, 0.62)',
			pulseWaveGlow: '0 0 12px rgba(50, 211, 94, 0.26), inset 0 0 8px rgba(50, 211, 94, 0.14)',
			pulseCollar: 'rgba(74, 232, 118, 0.50)',
			pulseCollarGlow: '0 0 14px rgba(50, 211, 94, 0.32)',
			dot: '#32D35E',
			dotHalo: '0 0 0 4px rgba(50, 211, 94, 0.24)',
			spinTrack: 'rgba(50, 211, 94, 0.22)',
			bloomRing: 'rgba(74, 232, 118, 0.58)',
		},
		global: {
			...CONNECTED_PALETTES.global,
			highlight:
				'radial-gradient(ellipse 68% 42% at 50% 16%, rgba(255, 255, 255, 0.36) 0%, rgba(255, 255, 255, 0.09) 55%, rgba(255, 255, 255, 0) 100%)',
			backlight:
				'radial-gradient(circle at 50% 82%, rgba(255, 232, 238, 0.24) 0%, rgba(255, 232, 238, 0) 62%)',
			bevelBorder: 'rgba(255, 255, 255, 0.24)',
			shadow: `0 0 0 3px rgba(255, 255, 255, 0.08), 0 12px 30px rgba(239, 111, 154, 0.32), 0 4px 12px rgba(0, 0, 0, 0.45), ${DARK_INNER_GLASS_BEVEL}`,
			connectingShadow: `0 0 0 3px rgba(255, 255, 255, 0.12), 0 10px 28px rgba(244, 122, 160, 0.36), 0 4px 12px rgba(0, 0, 0, 0.45), ${DARK_INNER_GLASS_BEVEL}`,
			rings: ['rgba(244, 122, 160, 0.28)', 'rgba(244, 122, 160, 0.18)', 'rgba(244, 122, 160, 0.10)'],
			connectingRings: ['rgba(244, 122, 160, 0.13)', 'rgba(244, 122, 160, 0.065)', 'rgba(244, 122, 160, 0.03)'],
			mist: 'radial-gradient(circle, rgba(244, 122, 160, 0.27) 0%, rgba(244, 122, 160, 0.10) 50%, rgba(244, 122, 160, 0) 74%)',
			connectingMist: 'radial-gradient(circle, rgba(244, 122, 160, 0.20) 0%, rgba(244, 122, 160, 0.065) 50%, rgba(244, 122, 160, 0) 74%)',
			pulseWaveStroke: 'rgba(255, 148, 182, 0.62)',
			pulseWaveGlow: '0 0 12px rgba(244, 122, 160, 0.26), inset 0 0 8px rgba(244, 122, 160, 0.14)',
			pulseCollar: 'rgba(255, 148, 182, 0.50)',
			pulseCollarGlow: '0 0 14px rgba(244, 122, 160, 0.32)',
			dotHalo: '0 0 0 4px rgba(244, 122, 160, 0.24)',
			spinTrack: 'rgba(244, 122, 160, 0.24)',
			bloomRing: 'rgba(255, 148, 182, 0.58)',
		},
		direct: {
			...CONNECTED_PALETTES.direct,
			highlight:
				'radial-gradient(ellipse 68% 42% at 50% 16%, rgba(255, 255, 255, 0.34) 0%, rgba(255, 255, 255, 0.08) 55%, rgba(255, 255, 255, 0) 100%)',
			backlight:
				'radial-gradient(circle at 50% 82%, rgba(195, 232, 255, 0.22) 0%, rgba(195, 232, 255, 0) 62%)',
			bevelBorder: 'rgba(255, 255, 255, 0.22)',
			shadow: `0 0 0 3px rgba(255, 255, 255, 0.08), 0 12px 30px rgba(61, 155, 255, 0.34), 0 4px 12px rgba(0, 0, 0, 0.45), ${DARK_INNER_GLASS_BEVEL}`,
			connectingShadow: `0 0 0 3px rgba(255, 255, 255, 0.12), 0 10px 28px rgba(61, 155, 255, 0.38), 0 4px 12px rgba(0, 0, 0, 0.45), ${DARK_INNER_GLASS_BEVEL}`,
			rings: ['rgba(61, 155, 255, 0.29)', 'rgba(61, 155, 255, 0.19)', 'rgba(61, 155, 255, 0.10)'],
			connectingRings: ['rgba(61, 155, 255, 0.14)', 'rgba(61, 155, 255, 0.07)', 'rgba(61, 155, 255, 0.03)'],
			mist: 'radial-gradient(circle, rgba(61, 155, 255, 0.29) 0%, rgba(61, 155, 255, 0.11) 50%, rgba(61, 155, 255, 0) 74%)',
			connectingMist: 'radial-gradient(circle, rgba(61, 155, 255, 0.22) 0%, rgba(61, 155, 255, 0.07) 50%, rgba(61, 155, 255, 0) 74%)',
			pulseWaveStroke: 'rgba(92, 174, 255, 0.62)',
			pulseWaveGlow: '0 0 12px rgba(61, 155, 255, 0.28), inset 0 0 8px rgba(61, 155, 255, 0.14)',
			pulseCollar: 'rgba(92, 174, 255, 0.52)',
			pulseCollarGlow: '0 0 14px rgba(61, 155, 255, 0.34)',
			dot: '#3D9BFF',
			dotHalo: '0 0 0 4px rgba(61, 155, 255, 0.24)',
			spinTrack: 'rgba(61, 155, 255, 0.22)',
			bloomRing: 'rgba(92, 174, 255, 0.58)',
		},
	};

	const DARK_OFF: OrbModePalette = {
		grad: 'radial-gradient(circle at 38% 24%, rgba(255, 255, 255, 0.12) 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #2C2C31 0%, #1E1E22 55%, #151518 100%)',
		connectingGrad:
			'radial-gradient(circle at 38% 24%, rgba(255, 255, 255, 0.12) 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #2C2C31 0%, #1E1E22 55%, #151518 100%)',
		highlight:
			'radial-gradient(ellipse 68% 42% at 50% 16%, rgba(255, 255, 255, 0.16) 0%, rgba(255, 255, 255, 0.04) 55%, rgba(255, 255, 255, 0) 100%)',
		backlight:
			'radial-gradient(circle at 50% 84%, rgba(255, 255, 255, 0.07) 0%, rgba(255, 255, 255, 0) 60%)',
		bevelBorder: 'rgba(255, 255, 255, 0.10)',
		shadow:
			'0 0 0 1px rgba(255, 255, 255, 0.09), 0 0 0 3px rgba(255, 255, 255, 0.03), 0 14px 30px rgba(0, 0, 0, 0.62), 0 4px 10px rgba(0, 0, 0, 0.42), inset 0 1.5px 2px rgba(255, 255, 255, 0.12), inset 0 -4px 10px rgba(0, 0, 0, 0.45)',
		connectingShadow:
			'0 0 0 1px rgba(255, 255, 255, 0.09), 0 0 0 3px rgba(255, 255, 255, 0.03), 0 14px 30px rgba(0, 0, 0, 0.62), 0 4px 10px rgba(0, 0, 0, 0.42), inset 0 1.5px 2px rgba(255, 255, 255, 0.12), inset 0 -4px 10px rgba(0, 0, 0, 0.45)',
		fg: '#8C8C94',
		iconShadow: 'drop-shadow(0 1px 2px rgba(0, 0, 0, 0.55))',
		rings: ['rgba(255, 255, 255, 0.08)', 'rgba(255, 255, 255, 0.045)', 'rgba(255, 255, 255, 0.02)'],
		connectingRings: ['rgba(255, 255, 255, 0.08)', 'rgba(255, 255, 255, 0.045)', 'rgba(255, 255, 255, 0.02)'],
		mist: 'transparent',
		connectingMist: 'transparent',
		pulseWaveStroke: 'transparent',
		pulseWaveGlow: 'none',
		pulseCollar: 'transparent',
		pulseCollarGlow: 'none',
		dot: '#5A5A61',
		dotHalo: '0 0 0 4px rgba(140, 140, 148, 0.16)',
		spinTrack: 'rgba(255, 255, 255, 0.12)',
		spinArcStart: '#F4F4F6',
		spinArcMid: '#8C8C94',
		spinArcEnd: 'rgba(140, 140, 148, 0)',
		bloomRing: 'rgba(255, 255, 255, 0.22)',
	};

	const ORANGE_OFF: OrbModePalette = {
		grad: 'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #FAF6F0 55%, #EEE6DB 100%)',
		connectingGrad:
			'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #FAF6F0 55%, #EEE6DB 100%)',
		highlight:
			'radial-gradient(ellipse 68% 42% at 50% 16%, rgba(255, 255, 255, 0.86) 0%, rgba(255, 255, 255, 0.24) 55%, rgba(255, 255, 255, 0) 100%)',
		backlight:
			'radial-gradient(circle at 50% 84%, rgba(255, 250, 244, 0.68) 0%, rgba(255, 250, 244, 0) 60%)',
		bevelBorder: 'rgba(255, 255, 255, 0.92)',
		shadow:
			'0 0 0 1px rgba(64, 40, 16, 0.08), 0 0 0 3px rgba(255, 255, 255, 0.72), 0 10px 24px rgba(64, 40, 16, 0.10), 0 3px 8px rgba(64, 40, 16, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(130, 108, 86, 0.10)',
		connectingShadow:
			'0 0 0 1px rgba(64, 40, 16, 0.08), 0 0 0 3px rgba(255, 255, 255, 0.72), 0 10px 24px rgba(64, 40, 16, 0.10), 0 3px 8px rgba(64, 40, 16, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(130, 108, 86, 0.10)',
		fg: '#6E655C',
		iconShadow: 'drop-shadow(0 1px 1px rgba(255, 255, 255, 0.88))',
		rings: ['rgba(110, 101, 92, 0.075)', 'rgba(110, 101, 92, 0.04)', 'rgba(110, 101, 92, 0.015)'],
		connectingRings: ['rgba(110, 101, 92, 0.075)', 'rgba(110, 101, 92, 0.04)', 'rgba(110, 101, 92, 0.015)'],
		mist: 'transparent',
		connectingMist: 'transparent',
		pulseWaveStroke: 'transparent',
		pulseWaveGlow: 'none',
		pulseCollar: 'transparent',
		pulseCollarGlow: 'none',
		dot: '#C9BFB4',
		dotHalo: '0 0 0 4px rgba(110, 101, 92, 0.14)',
		spinTrack: 'rgba(110, 101, 92, 0.16)',
		spinArcStart: '#FFFFFF',
		spinArcMid: '#6E655C',
		spinArcEnd: 'rgba(110, 101, 92, 0)',
		bloomRing: 'rgba(191, 63, 10, 0.25)',
	};

	const PINK_OFF: OrbModePalette = {
		...OFF_PALETTE,
		grad: 'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #FBF3F5 55%, #F3E3E9 100%)',
		connectingGrad:
			'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #FBF3F5 55%, #F3E3E9 100%)',
		backlight:
			'radial-gradient(circle at 50% 84%, rgba(255, 246, 249, 0.65) 0%, rgba(255, 246, 249, 0) 60%)',
		shadow:
			'0 0 0 1px rgba(90, 24, 48, 0.075), 0 0 0 3px rgba(255, 255, 255, 0.72), 0 10px 24px rgba(90, 24, 48, 0.10), 0 3px 8px rgba(90, 24, 48, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(160, 110, 128, 0.12)',
		connectingShadow:
			'0 0 0 1px rgba(90, 24, 48, 0.075), 0 0 0 3px rgba(255, 255, 255, 0.72), 0 10px 24px rgba(90, 24, 48, 0.10), 0 3px 8px rgba(90, 24, 48, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(160, 110, 128, 0.12)',
		fg: '#8A6672',
		rings: ['rgba(138, 102, 114, 0.07)', 'rgba(138, 102, 114, 0.035)', 'rgba(138, 102, 114, 0.012)'],
		connectingRings: ['rgba(138, 102, 114, 0.07)', 'rgba(138, 102, 114, 0.035)', 'rgba(138, 102, 114, 0.012)'],
		dot: '#D8C1CA',
		dotHalo: '0 0 0 4px rgba(138, 102, 114, 0.14)',
		spinTrack: 'rgba(138, 102, 114, 0.16)',
		spinArcMid: '#8A6672',
		spinArcEnd: 'rgba(138, 102, 114, 0)',
		bloomRing: 'rgba(138, 102, 114, 0.25)',
	};

	const LAVENDER_OFF: OrbModePalette = {
		...OFF_PALETTE,
		grad: 'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #F7F5FC 55%, #E8E3F5 100%)',
		connectingGrad:
			'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #F7F5FC 55%, #E8E3F5 100%)',
		backlight:
			'radial-gradient(circle at 50% 84%, rgba(246, 243, 255, 0.65) 0%, rgba(246, 243, 255, 0) 60%)',
		shadow:
			'0 0 0 1px rgba(46, 32, 110, 0.075), 0 0 0 3px rgba(255, 255, 255, 0.72), 0 10px 24px rgba(46, 32, 110, 0.10), 0 3px 8px rgba(46, 32, 110, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(122, 113, 150, 0.12)',
		connectingShadow:
			'0 0 0 1px rgba(46, 32, 110, 0.075), 0 0 0 3px rgba(255, 255, 255, 0.72), 0 10px 24px rgba(46, 32, 110, 0.10), 0 3px 8px rgba(46, 32, 110, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(122, 113, 150, 0.12)',
		fg: '#7A7196',
		rings: ['rgba(122, 113, 150, 0.07)', 'rgba(122, 113, 150, 0.035)', 'rgba(122, 113, 150, 0.012)'],
		connectingRings: ['rgba(122, 113, 150, 0.07)', 'rgba(122, 113, 150, 0.035)', 'rgba(122, 113, 150, 0.012)'],
		dot: '#CBC5DE',
		dotHalo: '0 0 0 4px rgba(122, 113, 150, 0.14)',
		spinTrack: 'rgba(122, 113, 150, 0.16)',
		spinArcMid: '#7A7196',
		spinArcEnd: 'rgba(122, 113, 150, 0)',
		bloomRing: 'rgba(82, 66, 184, 0.25)',
	};

	const MINT_OFF: OrbModePalette = {
		...OFF_PALETTE,
		grad: 'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #F4FBF8 55%, #DFEFE8 100%)',
		connectingGrad:
			'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #F4FBF8 55%, #DFEFE8 100%)',
		backlight:
			'radial-gradient(circle at 50% 84%, rgba(235, 252, 245, 0.68) 0%, rgba(235, 252, 245, 0) 60%)',
		shadow:
			'0 0 0 1px rgba(21, 94, 73, 0.085), 0 0 0 3px rgba(255, 255, 255, 0.74), 0 10px 24px rgba(21, 94, 73, 0.10), 0 3px 8px rgba(21, 94, 73, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(82, 130, 115, 0.12)',
		connectingShadow:
			'0 0 0 1px rgba(21, 94, 73, 0.085), 0 0 0 3px rgba(255, 255, 255, 0.74), 0 10px 24px rgba(21, 94, 73, 0.10), 0 3px 8px rgba(21, 94, 73, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(82, 130, 115, 0.12)',
		fg: '#4B695F',
		rings: ['rgba(21, 130, 99, 0.08)', 'rgba(21, 130, 99, 0.04)', 'rgba(21, 130, 99, 0.015)'],
		connectingRings: ['rgba(21, 130, 99, 0.08)', 'rgba(21, 130, 99, 0.04)', 'rgba(21, 130, 99, 0.015)'],
		dot: '#9AB5AC',
		dotHalo: '0 0 0 4px rgba(75, 105, 95, 0.14)',
		spinTrack: 'rgba(75, 105, 95, 0.16)',
		spinArcMid: '#4B695F',
		spinArcEnd: 'rgba(75, 105, 95, 0)',
		bloomRing: 'rgba(21, 130, 99, 0.28)',
	};

	const PEACH_OFF: OrbModePalette = {
		...OFF_PALETTE,
		grad: 'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #FBF5FC 55%, #EDE5F7 100%)',
		connectingGrad:
			'radial-gradient(circle at 38% 24%, #FFFFFF 0%, rgba(255, 255, 255, 0) 52%), linear-gradient(180deg, #FFFFFF 0%, #FBF5FC 55%, #EDE5F7 100%)',
		backlight:
			'radial-gradient(circle at 50% 84%, rgba(252, 239, 245, 0.68) 0%, rgba(252, 239, 245, 0) 60%)',
		shadow:
			'0 0 0 1px rgba(92, 68, 138, 0.08), 0 0 0 3px rgba(255, 255, 255, 0.76), 0 10px 24px rgba(92, 68, 138, 0.10), 0 3px 8px rgba(92, 68, 138, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(132, 114, 166, 0.12)',
		connectingShadow:
			'0 0 0 1px rgba(92, 68, 138, 0.08), 0 0 0 3px rgba(255, 255, 255, 0.76), 0 10px 24px rgba(92, 68, 138, 0.10), 0 3px 8px rgba(92, 68, 138, 0.05), inset 0 2px 3px rgba(255, 255, 255, 0.96), inset 0 -4px 10px rgba(132, 114, 166, 0.12)',
		fg: '#6A5E87',
		rings: ['rgba(106, 94, 135, 0.075)', 'rgba(106, 94, 135, 0.038)', 'rgba(106, 94, 135, 0.014)'],
		connectingRings: ['rgba(106, 94, 135, 0.075)', 'rgba(106, 94, 135, 0.038)', 'rgba(106, 94, 135, 0.014)'],
		dot: '#C5BBD9',
		dotHalo: '0 0 0 4px rgba(106, 94, 135, 0.14)',
		spinTrack: 'rgba(106, 94, 135, 0.16)',
		spinArcMid: '#6A5E87',
		spinArcEnd: 'rgba(106, 94, 135, 0)',
		bloomRing: 'rgba(14, 167, 247, 0.28)',
	};

	const MIN_SPIN_MS = 560;
	const BLOOM_SWELL_MS = 340;
	const BLOOM_LAUNCH_MS = 540;
</script>

<script lang="ts">
	import { onDestroy } from 'svelte';
	import { Power } from '@lucide/svelte';
	import type { ConnectionVisualState } from '$lib/features/mobile-v2/state.svelte';
	import { mobileTheme } from '$lib/features/mobile-v2/theme.svelte';
	import { formatUptime } from '$lib/features/mobile-v2/helpers';

	let {
		state: connState,
		mode = null,
		disabled = false,
		uptimeSeconds = 0,
		statusHint = null,
		onToggle,
	}: {
		state: ConnectionVisualState;
		mode?: ProxyMode | null;
		disabled?: boolean;
		uptimeSeconds?: number;
		statusHint?: string | null;
		onToggle: () => void;
	} = $props();

	let minSpinActive = $state(false);
	let bloomSwell = $state(false);
	let bloomLaunch = $state(false);
	let pressFlash = $state(false);

	let prevConnState: ConnectionVisualState | null = null;
	let spinStartedAt = 0;
	let spinTimer: number | null = null;
	let swellTimer: number | null = null;
	let launchTimer: number | null = null;
	let flashTimer: number | null = null;

	function clearTransitionTimers() {
		if (spinTimer != null) {
			window.clearTimeout(spinTimer);
			spinTimer = null;
		}
		if (swellTimer != null) {
			window.clearTimeout(swellTimer);
			swellTimer = null;
		}
		if (launchTimer != null) {
			window.clearTimeout(launchTimer);
			launchTimer = null;
		}
	}

	function triggerGlassBloom() {
		bloomSwell = true;
		bloomLaunch = true;
		if (swellTimer != null) window.clearTimeout(swellTimer);
		if (launchTimer != null) window.clearTimeout(launchTimer);
		swellTimer = window.setTimeout(() => {
			bloomSwell = false;
			swellTimer = null;
		}, BLOOM_SWELL_MS);
		launchTimer = window.setTimeout(() => {
			bloomLaunch = false;
			launchTimer = null;
		}, BLOOM_LAUNCH_MS);
	}

	$effect(() => {
		const next = connState;
		if (prevConnState === null) {
			prevConnState = next;
			return;
		}
		if (next === prevConnState) return;

		const prev = prevConnState;
		prevConnState = next;

		if (next === 'connecting') {
			clearTransitionTimers();
			bloomSwell = false;
			bloomLaunch = false;
			spinStartedAt = Date.now();
			minSpinActive = true;
			return;
		}

		if (next === 'connected') {
			if (prev === 'disconnected') {
				// Fast local/dev connect: ensure users always experience the liquid-glass spin -> pulse launch.
				clearTransitionTimers();
				spinStartedAt = Date.now();
				minSpinActive = true;
				spinTimer = window.setTimeout(() => {
					minSpinActive = false;
					spinTimer = null;
					triggerGlassBloom();
				}, MIN_SPIN_MS);
			} else if (prev === 'connecting') {
				const elapsed = spinStartedAt > 0 ? Date.now() - spinStartedAt : MIN_SPIN_MS;
				const remaining = Math.max(0, MIN_SPIN_MS - elapsed);
				if (remaining > 0) {
					minSpinActive = true;
					if (spinTimer != null) window.clearTimeout(spinTimer);
					spinTimer = window.setTimeout(() => {
						minSpinActive = false;
						spinTimer = null;
						triggerGlassBloom();
					}, remaining);
				} else {
					minSpinActive = false;
					triggerGlassBloom();
				}
			}
			return;
		}

		// Transitioned to disconnected
		clearTransitionTimers();
		minSpinActive = false;
		bloomSwell = false;
		bloomLaunch = false;
		spinStartedAt = 0;
	});

	onDestroy(() => {
		clearTransitionTimers();
		if (flashTimer != null) window.clearTimeout(flashTimer);
	});

	const visualPhase = $derived<ConnectionVisualState>(
		connState === 'connecting' || (minSpinActive && connState !== 'disconnected')
			? 'connecting'
			: connState === 'connected'
				? 'connected'
				: 'disconnected',
	);

	const resolvedTheme = $derived(mobileTheme.resolved);
	const modePalette = $derived(
		resolvedTheme === 'dark'
			? (mode ? (DARK_CONNECTED[mode] ?? DARK_CONNECTED.rule) : DARK_CONNECTED.rule)
			: (mode ? (CONNECTED_PALETTES[mode] ?? CONNECTED_PALETTES.rule) : CONNECTED_PALETTES.rule),
	);
	const offPalette = $derived(
		resolvedTheme === 'dark'
			? DARK_OFF
			: resolvedTheme === 'orange'
				? ORANGE_OFF
				: resolvedTheme === 'pink'
					? PINK_OFF
					: resolvedTheme === 'lavender'
						? LAVENDER_OFF
						: resolvedTheme === 'mint'
							? MINT_OFF
							: resolvedTheme === 'peach'
								? PEACH_OFF
								: OFF_PALETTE,
	);
	const palette = $derived(visualPhase === 'disconnected' ? offPalette : modePalette);
	const isActive = $derived(visualPhase !== 'disconnected');
	const isSpinning = $derived(visualPhase === 'connecting');
	const isConnected = $derived(visualPhase === 'connected');
	const spinnerGradId = $derived(`power-orb-spin-grad-${mode ?? 'unconfirmed'}`);

	// The well always keeps the empty (off) glass base; the mode color is painted by the liquid layer.
	const orbBaseBackground = $derived(offPalette.grad);
	const liquidGradient = $derived(isSpinning ? modePalette.connectingGrad : modePalette.grad);
	// 0 = empty well, 0.45 = connecting tide, 1 = full. Drives --m-orb-level (CSS transition does the timing).
	const orbLevel = $derived(isConnected ? 1 : isSpinning ? 0.45 : 0);
	// Water surface only turns the glyph white once the well is (nearly) full.
	const glyphColor = $derived(isConnected ? modePalette.fg : offPalette.fg);
	const orbShadow = $derived(isSpinning ? palette.connectingShadow : palette.shadow);
	const orbRings = $derived(isSpinning ? palette.connectingRings : palette.rings);
	const orbMist = $derived(isSpinning ? palette.connectingMist : palette.mist);

	const ariaLabel = $derived(
		visualPhase === 'connected'
			? '断开代理连接'
			: visualPhase === 'connecting'
				? '正在连接'
				: '开启代理连接',
	);

	function handleClick() {
		if (disabled) return;
		pressFlash = true;
		if (flashTimer != null) window.clearTimeout(flashTimer);
		flashTimer = window.setTimeout(() => {
			pressFlash = false;
			flashTimer = null;
		}, 180);
		onToggle();
	}
</script>

<section
	class="relative flex flex-none flex-col items-center pt-2.5 pb-2.5"
	data-power-phase={visualPhase}
	data-power-pulse={isConnected ? 'active' : 'idle'}
>
	<div class="relative z-10 grid h-[164px] w-[196px] place-items-center">
		<!-- 190px 3-stop diffuse mist (baseline connecting positioning & pulse; lively breathing while connected) -->
		<div
			aria-hidden="true"
			class="m-power-mist pointer-events-none absolute top-1/2 left-1/2 z-0 size-[190px] -translate-x-1/2 -translate-y-1/2 rounded-full transition-all duration-300 ease-[cubic-bezier(.2,.8,.2,1)] {isSpinning
				? 'scale-105 animate-pulse motion-reduce:animate-none'
				: 'scale-100'}"
			class:is-connected={isConnected}
			style="background: {orbMist};"
		></div>

		<!-- 3 concentric orbital track rings: 122 / 146 / 172px (baseline connecting positioning/scale/opacity; outward relay hop while connected; static when disconnected) -->
		<div
			aria-hidden="true"
			class="m-power-ring m-power-ring-outer pointer-events-none absolute top-1/2 left-1/2 z-[1] size-[172px] -translate-x-1/2 -translate-y-1/2 rounded-full border transition-all duration-300 ease-[cubic-bezier(.2,.8,.2,1)] {isSpinning
				? 'scale-[1.03] opacity-90'
				: 'scale-100'}"
			class:is-connected={isConnected}
			style="border-color: {orbRings[2]};"
		></div>
		<div
			aria-hidden="true"
			class="m-power-ring m-power-ring-mid pointer-events-none absolute top-1/2 left-1/2 z-[1] size-[146px] -translate-x-1/2 -translate-y-1/2 rounded-full border transition-all duration-300 ease-[cubic-bezier(.2,.8,.2,1)] {isSpinning
				? 'scale-[1.025] opacity-95'
				: 'scale-100'}"
			class:is-connected={isConnected}
			style="border-color: {orbRings[1]};"
		></div>
		<div
			aria-hidden="true"
			class="m-power-ring m-power-ring-inner pointer-events-none absolute top-1/2 left-1/2 z-[1] size-[122px] -translate-x-1/2 -translate-y-1/2 rounded-full border transition-all duration-300 ease-[cubic-bezier(.2,.8,.2,1)] {isSpinning
				? 'scale-[1.02]'
				: 'scale-100'}"
			class:is-connected={isConnected}
			style="border-color: {orbRings[0]};"
		></div>

		<!-- Connected lively outward network signal waves (double-hop + relay echo; never rendered when disconnected) -->
		{#if isConnected}
			<div
				aria-hidden="true"
				data-power-wave="primary"
				class="m-power-layer m-power-wave m-power-wave-1 pointer-events-none z-[2] size-[104px] rounded-full"
				style="border: 1.75px solid {modePalette.pulseWaveStroke}; box-shadow: {modePalette.pulseWaveGlow};"
			></div>
			<div
				aria-hidden="true"
				data-power-wave="secondary"
				class="m-power-layer m-power-wave m-power-wave-2 pointer-events-none z-[2] size-[104px] rounded-full"
				style="border: 1.5px solid {modePalette.pulseWaveStroke}; box-shadow: {modePalette.pulseWaveGlow};"
			></div>
			<div
				aria-hidden="true"
				data-power-wave="echo"
				class="m-power-layer m-power-wave m-power-wave-3 pointer-events-none z-[2] size-[104px] rounded-full"
				style="border: 1.25px solid {modePalette.pulseWaveStroke}; box-shadow: {modePalette.pulseWaveGlow};"
			></div>

			<!-- Tight outer rim energy collar synced to outward hops -->
			<div
				aria-hidden="true"
				data-power-collar="active"
				class="m-power-layer m-power-collar pointer-events-none z-[3] size-[108px] rounded-full"
				style="border: 1.5px solid {modePalette.pulseCollar}; box-shadow: {modePalette.pulseCollarGlow};"
			></div>
		{/if}

		<!-- One-shot energetic launch ripple on transition into connected -->
		{#if bloomLaunch && isConnected}
			<div
				aria-hidden="true"
				class="m-power-layer m-power-launch-wave pointer-events-none z-[2] size-[104px] rounded-full border-2"
				style="border-color: {modePalette.bloomRing};"
			></div>
		{/if}

		<!-- Mode-matched liquid-glass orbital spinner ring during connecting -->
		{#if isSpinning}
			<svg
				class="pointer-events-none absolute top-1/2 left-1/2 z-[12] size-[118px] -translate-x-1/2 -translate-y-1/2 animate-spin motion-reduce:animate-none"
				style="animation-duration: 880ms;"
				viewBox="0 0 118 118"
				aria-hidden="true"
			>
				<defs>
					<linearGradient id={spinnerGradId} x1="0%" y1="0%" x2="100%" y2="100%">
						<stop offset="0%" stop-color={modePalette.spinArcStart} stop-opacity="1" />
						<stop offset="52%" stop-color={modePalette.spinArcMid} stop-opacity="0.92" />
						<stop offset="100%" stop-color={modePalette.spinArcEnd} stop-opacity="0" />
					</linearGradient>
				</defs>
				<circle
					cx="59"
					cy="59"
					r="55.5"
					fill="none"
					stroke={modePalette.spinTrack}
					stroke-width="2"
				/>
				<path
					d="M 59 3.5 A 55.5 55.5 0 0 1 111.8 41.8"
					fill="none"
					stroke="url(#{spinnerGradId})"
					stroke-width="3.2"
					stroke-linecap="round"
				/>
				<circle
					cx="111.8"
					cy="41.8"
					r="2.4"
					fill="#FFFFFF"
					opacity="0.95"
				/>
			</svg>
		{/if}

		<!-- 3D Tactile Apple Glass Power Button (ZERO blur filters, ZERO waves/stars/bubbles) -->
		<button
			data-slot="surface-button"
			type="button"
			{disabled}
			class="relative z-10 grid size-[100px] place-items-center overflow-hidden rounded-full border-0 transition-all duration-300 ease-[cubic-bezier(.2,.8,.2,1)] active:scale-[0.94] focus-visible:outline-2 focus-visible:outline-offset-4 focus-visible:outline-m-blue disabled:opacity-55 motion-reduce:transition-none {bloomSwell
				? 'scale-[1.045]'
				: 'scale-100'}"
			style="--m-orb-level: {orbLevel}; background: {orbBaseBackground}; color: {palette.fg}; box-shadow: {orbShadow};"
			aria-label={ariaLabel}
			aria-busy={isSpinning}
			onclick={handleClick}
		>
			<!-- Layer 0: Water fill. Rises from the round bottom (--m-orb-level), clipped by the glass well. -->
			<span
				aria-hidden="true"
				data-power-liquid=""
				data-power-liquid-state={visualPhase}
				class="pointer-events-none absolute inset-0 z-[1] overflow-hidden"
			>
				<span
					class="m-power-liquid-rise m-power-liquid-back"
					style="background-image: {liquidGradient};"
				></span>
				<span
					class="m-power-liquid-rise m-power-liquid-front"
					style="background-image: {liquidGradient};"
				></span>
				<span class="m-power-liquid-rim"></span>
			</span>

			<!-- Layer 1: Top curved Fresnel glass dome highlight -->
			<span
				aria-hidden="true"
				class="pointer-events-none absolute inset-0 z-[2] rounded-full transition-opacity duration-300 {pressFlash || bloomSwell
					? 'opacity-100'
					: 'opacity-95'}"
				style="background: {palette.highlight};"
			></span>

			<!-- Layer 2: Soft lower-hemisphere translucent inner backlight -->
			<span
				aria-hidden="true"
				class="pointer-events-none absolute inset-0 z-[2] rounded-full transition-opacity duration-300"
				style="background: {palette.backlight};"
			></span>

			<!-- Layer 3: Crisp subtle inner bevel highlight ring -->
			<span
				aria-hidden="true"
				class="pointer-events-none absolute inset-[1.5px] z-[3] rounded-full border transition-colors duration-300"
				style="border-color: {palette.bevelBorder};"
			></span>

			<!-- Layer 4: Core Power icon (always remains Power; never swaps to checkmark) -->
			<Power
				size={40}
				strokeWidth={2.2}
				class="m-power-glyph relative z-[4]"
				style="color: {glyphColor}; opacity: {isSpinning ? 0.75 : isActive ? 0.98 : 1}; filter: {palette.iconShadow};"
				aria-hidden="true"
			/>
		</button>
	</div>

	<div
		class="relative z-10 mt-0.5 flex items-center gap-2 text-[16px] leading-[1.3] tracking-[-0.015em] transition-colors duration-300 {isActive
			? 'font-semibold text-m-text'
			: 'font-medium text-m-muted'}"
	>
		<span aria-hidden="true" class="relative inline-flex size-2 items-center justify-center">
			{#if isConnected}
				<span
					class="m-power-dot-beacon pointer-events-none absolute inset-0 rounded-full"
					style="background: {palette.dot};"
				></span>
			{/if}
			<span
				class="relative size-2 rounded-full transition-all duration-300 {isSpinning
					? 'animate-pulse motion-reduce:animate-none'
					: ''}"
				style="background: {palette.dot}; box-shadow: {palette.dotHalo};"
			></span>
		</span>
		<span role="status" aria-live="polite">
			{#if visualPhase === 'connected'}
				已连接
			{:else if visualPhase === 'connecting'}
				正在连接…
			{:else}
				未连接
			{/if}
		</span>
		{#if visualPhase === 'connected'}
			<span class="font-num tnum text-[14px] leading-[1.35] font-medium text-m-muted">
				{formatUptime(uptimeSeconds)}
			</span>
		{/if}
	</div>

	{#if statusHint && visualPhase === 'disconnected'}
		<p
			data-power-status-hint=""
			class="relative z-10 mt-1.5 max-w-[320px] px-4 text-center text-[12px] leading-[1.45] font-normal text-m-muted"
		>
			{statusHint}
		</p>
	{/if}
</section>
