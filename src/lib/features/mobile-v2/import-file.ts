// Bound the picker read before allocating text. The host independently bounds
// the UTF-8 content sent to proxy_config_import (including clipboard and QR).
export const MAX_MOBILE_IMPORT_FILE_BYTES = 16 * 1024 * 1024;

export class MobileImportFileTooLarge extends Error {}

export async function readMobileImportFile(file: Pick<File, 'name' | 'size' | 'text'>) {
	if (file.size > MAX_MOBILE_IMPORT_FILE_BYTES) {
		throw new MobileImportFileTooLarge('配置文件不能超过 16 MiB');
	}
	return {
		name: file.name,
		content: await file.text(),
		sizeKb: Math.max(1, Math.round(file.size / 1024)),
	};
}
