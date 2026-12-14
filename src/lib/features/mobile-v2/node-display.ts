import type { NodeDisplaySection } from './navigation.svelte';
import { mobileApp } from './state.svelte';

export const nodeDisplay = {
	sort: {
		label: '排序',
		get current() { return mobileApp.nodeSort; },
		options: [
			{ id: 'latency', label: '延迟', title: '按延迟（低到高）', select: () => mobileApp.setNodeSort('latency') },
			{ id: 'name', label: '名称', title: '按名称', select: () => mobileApp.setNodeSort('name') },
			{ id: 'protocol', label: '协议', title: '按协议', select: () => mobileApp.setNodeSort('protocol') },
		],
	},
	layout: {
		label: '布局',
		get current() { return mobileApp.nodeLayout; },
		options: [
			{ id: 'list', label: '单列', select: () => mobileApp.setNodeLayout('list') },
			{ id: 'grid', label: '双列', select: () => mobileApp.setNodeLayout('grid') },
		],
	},
	size: {
		label: '尺寸',
		get current() { return mobileApp.nodeSize; },
		options: [
			{ id: 'compact', label: '紧凑', select: () => mobileApp.setNodeSize('compact') },
			{ id: 'standard', label: '标准', select: () => mobileApp.setNodeSize('standard') },
			{ id: 'large', label: '宽松', select: () => mobileApp.setNodeSize('large') },
		],
	},
	icon: {
		label: '图标样式',
		get current() { return mobileApp.nodeIconStyle; },
		options: [
			{ id: 'letter', label: '字母', select: () => mobileApp.setNodeIconStyle('letter') },
			{ id: 'flag', label: '国旗', select: () => mobileApp.setNodeIconStyle('flag') },
		],
	},
} satisfies Record<NodeDisplaySection, {
	label: string;
	current: string;
	options: { id: string; label: string; title?: string; select: () => void }[];
}>;
