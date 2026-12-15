/** Android WebView maps extension accept tokens through MimeTypeMap. Unknown YAML
 * extensions are dropped, while providers report them as application/octet-stream.
 * Keep the explicit YAML MIME types and octet-stream so DocumentsUI enables them;
 * the import boundary still rejects non-text and non-configuration content. */
export const MOBILE_LOCAL_CONFIG_ACCEPT =
	'.yaml,.yml,.json,.txt,text/yaml,application/yaml,application/x-yaml,text/x-yaml,application/json,text/plain,application/octet-stream';

export const MOBILE_LOCAL_CONFIG_MAX_BYTES = 16 * 1024 * 1024;
const LOCAL_CONFIG_EXTENSION = /\.(yaml|yml|json|txt)$/i;

export type MobileLocalConfigFileCheck = { ok: true } | { ok: false; message: string };

export function validateMobileLocalConfigFile(
	file: Pick<File, 'name' | 'size'>,
): MobileLocalConfigFileCheck {
	if (!LOCAL_CONFIG_EXTENSION.test(file.name)) {
		return { ok: false, message: '仅支持 YAML、JSON 或 TXT 配置文件' };
	}
	if (file.size > MOBILE_LOCAL_CONFIG_MAX_BYTES) {
		return { ok: false, message: '配置文件不能超过 16 MB' };
	}
	return { ok: true };
}

export function isBinaryLocalConfigText(content: string): boolean {
	return content.includes('\u0000') || content.includes('\uFFFD');
}
