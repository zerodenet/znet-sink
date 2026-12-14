import { invoke } from '@tauri-apps/api/core';

export type ClipboardReadStatus = 'ok' | 'empty' | 'denied' | 'unsupported';

export interface ClipboardReadResult {
  status: ClipboardReadStatus;
  text: string;
  reason?: string | null;
}

function hasTauriRuntime(): boolean {
  return (
    typeof window !== 'undefined' &&
    Boolean((window as Window & { __TAURI_INTERNALS__?: unknown }).__TAURI_INTERNALS__)
  );
}

function normalizeReadResult(raw: unknown): ClipboardReadResult {
  if (!raw || typeof raw !== 'object') {
    return { status: 'denied', text: '', reason: 'invalid-clipboard-response' };
  }
  const candidate = raw as {
    status?: unknown;
    text?: unknown;
    reason?: unknown;
  };
  const status = candidate.status;
  const text = typeof candidate.text === 'string' ? candidate.text : '';
  const reason = typeof candidate.reason === 'string' ? candidate.reason : null;

  if (status === 'ok') {
    if (!text.trim()) {
      return { status: 'empty', text: '' };
    }
    return { status: 'ok', text };
  }
  if (status === 'empty') {
    return { status: 'empty', text: '' };
  }
  if (status === 'unsupported') {
    return { status: 'unsupported', text: '', reason };
  }
  if (status === 'denied') {
    return { status: 'denied', text: '', reason };
  }
  return { status: 'denied', text: '', reason: 'invalid-clipboard-response' };
}

/**
 * Read plain text from the system clipboard.
 *
 * Inside Tauri (Android / Desktop), always routes through the host `platform_clipboard_read`
 * command (backed by Android `ClipboardManager` on Android) and never falls back to browser
 * `navigator.clipboard.readText()` which fails with `NotAllowedError` in Android WebView.
 * Pure browser preview environments fall back to `navigator.clipboard.readText()`.
 */
export async function readTextFromClipboard(): Promise<ClipboardReadResult> {
  if (hasTauriRuntime()) {
    try {
      const response = await invoke<ClipboardReadResult>('platform_clipboard_read');
      return normalizeReadResult(response);
    } catch {
      return { status: 'denied', text: '', reason: 'clipboard-read-failed' };
    }
  }

  if (typeof navigator === 'undefined' || !navigator.clipboard?.readText) {
    return { status: 'unsupported', text: '' };
  }

  try {
    const text = await navigator.clipboard.readText();
    if (!text || !text.trim()) {
      return { status: 'empty', text: '' };
    }
    return { status: 'ok', text };
  } catch (error) {
    const name = error instanceof Error ? error.name : '';
    const reason =
      name === 'NotAllowedError' || name === 'SecurityError'
        ? 'browser-permission-denied'
        : 'clipboard-read-failed';
    return { status: 'denied', text: '', reason };
  }
}

/**
 * Copy text in both Tauri WebView (via host/Android native `ClipboardManager`)
 * and browser development environments.
 */
export async function copyTextToClipboard(text: string): Promise<void> {
  if (hasTauriRuntime()) {
    await invoke('platform_clipboard_write', { text });
    return;
  }

  let clipboardError: unknown;

  try {
    if (typeof navigator !== 'undefined' && navigator.clipboard?.writeText) {
      await navigator.clipboard.writeText(text);
      return;
    }
  } catch (error) {
    clipboardError = error;
  }

  if (typeof document === 'undefined') {
    throw clipboardError instanceof Error
      ? clipboardError
      : new Error('当前环境不支持剪贴板');
  }

  const textarea = document.createElement('textarea');
  textarea.value = text;
  textarea.setAttribute('readonly', '');
  textarea.style.position = 'fixed';
  textarea.style.opacity = '0';
  textarea.style.pointerEvents = 'none';
  document.body.appendChild(textarea);
  textarea.select();

  try {
    if (!document.execCommand('copy')) {
      throw clipboardError instanceof Error
        ? clipboardError
        : new Error('系统拒绝了剪贴板写入');
    }
  } finally {
    textarea.remove();
  }
}
