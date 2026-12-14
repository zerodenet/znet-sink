// The IPC contract transports JSON values, not numeric lexemes. Never offer
// an already rounded integer as original text or send it back to the host.
export const unsafeIntegerMessage = '配置包含超出安全整数范围的数值，无法无损编辑正文。';

export function hasUnsafeInteger(value: unknown): boolean {
  if (typeof value === 'number') return !Number.isFinite(value) || (Number.isInteger(value) && !Number.isSafeInteger(value));
  return value !== null && typeof value === 'object' && Object.values(value).some(hasUnsafeInteger);
}

// Compare JSON values independently of whitespace and object key order.
export function editorBodyKey(value: unknown): string {
  return JSON.stringify(value, (_, item) => {
    if (!item || typeof item !== 'object' || Array.isArray(item)) return item;
    return Object.fromEntries(Object.keys(item).sort().map(key => [key, item[key]]));
  });
}

export function parseEditorJson(text: string) {
  const parsed = JSON.parse(text);
  if (hasUnsafeInteger(parsed)) throw new Error(unsafeIntegerMessage);
  return parsed;
}
