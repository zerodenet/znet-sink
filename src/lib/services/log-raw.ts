import { invoke } from '@tauri-apps/api/core';
import type { LogExportRequest, RawLogReceipt } from '$lib/types/log-export';

export const copyRawLogs = (request: LogExportRequest): Promise<RawLogReceipt> =>
  invoke('log_copy_raw', { request });

export const saveRawLogs = (request: LogExportRequest): Promise<RawLogReceipt> =>
  invoke('log_save_raw', { request });
