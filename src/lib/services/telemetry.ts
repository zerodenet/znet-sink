import { appendLog } from '$lib/services/core';
import { describeUiError } from '$lib/services/ui-error';

export type TelemetryLevel = 'debug' | 'info' | 'warn' | 'error';
export type TelemetryArea = 'startup' | 'kernel' | 'ipc' | 'proxy' | 'config' | 'subscription' | 'update' | 'ui';

export interface TelemetryEvent {
  level: TelemetryLevel;
  area: TelemetryArea;
  operation: string;
  message: string;
  code?: string;
  durationMs?: number;
  correlationId?: string;
  context?: Record<string, unknown>;
}

function safeContext(context?: Record<string, unknown>): Record<string, unknown> | undefined {
  if (!context) return undefined;
  return Object.fromEntries(Object.entries(context).map(([key, value]) => {
    const normalized = key.toLowerCase();
    if (['password', 'secret', 'token', 'authorization', 'content'].some((part) => normalized.includes(part))) {
      return [key, '[redacted]'];
    }
    const limit = key === 'stack' ? 4000 : 500;
    if (typeof value === 'string' && value.length > limit) return [key, `${value.slice(0, limit)}…`];
    return [key, value];
  }));
}

export function createCorrelationId(prefix = 'op'): string {
  const random = globalThis.crypto?.randomUUID?.() ?? Math.random().toString(36).slice(2);
  return `${prefix}-${Date.now().toString(36)}-${random.slice(0, 8)}`;
}

export async function recordTelemetry(event: TelemetryEvent): Promise<void> {
  try {
    await appendLog({
      source: 'app',
      level: event.level,
      message: event.message,
      fields: {
        schema: 'znet.telemetry.v1',
        area: event.area,
        operation: event.operation,
        code: event.code,
        durationMs: event.durationMs,
        correlationId: event.correlationId,
        context: safeContext(event.context),
      },
    });
  } catch (error) {
    console.error('[telemetry] failed to persist event', event, error);
  }
}

export async function tracedOperation<T>(
  area: TelemetryArea,
  operation: string,
  action: (correlationId: string) => Promise<T>,
  context?: Record<string, unknown>,
): Promise<T> {
  const correlationId = createCorrelationId(operation.replaceAll('.', '-'));
  const startedAt = performance.now();
  void recordTelemetry({ level: 'info', area, operation, message: `${operation} started`, correlationId, context });
  try {
    const result = await action(correlationId);
    void recordTelemetry({
      level: 'info',
      area,
      operation,
      message: `${operation} completed`,
      durationMs: Math.round(performance.now() - startedAt),
      correlationId,
      context,
    });
    return result;
  } catch (error) {
    const appError = error as { code?: string; message?: string };
    void recordTelemetry({
      level: 'error',
      area,
      operation,
      code: appError?.code,
      message: appError?.message || `${operation} failed`,
      durationMs: Math.round(performance.now() - startedAt),
      correlationId,
      context,
    });
    throw error;
  }
}

export function serializeRejectionFallback(reason: unknown, fallback = 'Unhandled promise rejection'): string {
  if (typeof reason === 'string') {
    const trimmed = reason.trim();
    return trimmed && trimmed !== '[object Object]' ? trimmed : fallback;
  }
  if (reason && typeof reason === 'object') {
    const obj = reason as Record<string, unknown>;
    if (typeof obj.message === 'string' && obj.message.trim() && obj.message.trim() !== '[object Object]') {
      return obj.message.trim();
    }
    const details = obj.details;
    if (details && typeof details === 'object') {
      const nestedError = (details as Record<string, unknown>).error;
      if (nestedError && typeof nestedError === 'object') {
        const nestedMessage = (nestedError as Record<string, unknown>).message;
        if (typeof nestedMessage === 'string' && nestedMessage.trim() && nestedMessage.trim() !== '[object Object]') {
          return nestedMessage.trim();
        }
      }
    }
    try {
      const serialized = JSON.stringify(reason);
      if (serialized && serialized !== '{}' && serialized !== '[]') {
        return serialized;
      }
    } catch {
      // Ignore circular or non-serializable rejection reasons.
    }
    return fallback;
  }
  if (reason === null || reason === undefined) return fallback;
  const text = String(reason).trim();
  return text && text !== '[object Object]' ? text : fallback;
}

export function isKnownNotificationInitRace(message: string): boolean {
  return (
    message.includes('notification.is_permission_granted') &&
    message.includes('not allowed') &&
    message.includes('URL: about:blank')
  );
}

let globalHandlersInstalled = false;

export function installGlobalErrorTelemetry(getContext: () => Record<string, unknown> = () => ({})): () => void {
  if (globalHandlersInstalled) return () => {};
  globalHandlersInstalled = true;
  const onError = (event: ErrorEvent) => {
    const { message, ...details } = describeUiError(event.error, event.message || 'Unhandled frontend error');
    void recordTelemetry({
      level: 'error',
      area: 'ui',
      operation: 'window.error',
      message,
      context: {
        ...getContext(),
        ...details,
        filename: event.filename,
        line: event.lineno,
        column: event.colno,
        opaque: !event.error && !event.filename && !event.lineno,
      },
    });
  };
  const onUnhandledRejection = (event: PromiseRejectionEvent) => {
    const { message, ...details } = describeUiError(
      event.reason,
      serializeRejectionFallback(event.reason),
    );
    if (isKnownNotificationInitRace(message)) {
      event.preventDefault();
      return;
    }
    void recordTelemetry({
      level: 'error',
      area: 'ui',
      operation: 'window.unhandledrejection',
      message,
      context: { ...getContext(), ...details },
    });
  };
  window.addEventListener('error', onError);
  window.addEventListener('unhandledrejection', onUnhandledRejection);
  return () => {
    window.removeEventListener('error', onError);
    window.removeEventListener('unhandledrejection', onUnhandledRejection);
    globalHandlersInstalled = false;
  };
}
