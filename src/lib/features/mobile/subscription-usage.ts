import type { SubscriptionOptions } from '$lib/types/domain';
import { formatConfigFailure } from '../../services/config-errors';
type UsageInput = Pick<SubscriptionOptions, 'usedBytes' | 'uploadBytes' | 'downloadBytes' | 'totalBytes'>;
const counter=(value:unknown):number|null=>typeof value==='number'&&Number.isSafeInteger(value)&&value>=0?value:null;
/** Missing directions do not establish an aggregate, and unsafe DTO numbers
 * must never be rounded into an executable or apparently measured value. */
export function subscriptionUsage(input:UsageInput){
  const upload=counter(input.uploadBytes),download=counter(input.downloadBytes),total=counter(input.totalBytes);
  let used=counter(input.usedBytes);
  let invalid=[input.usedBytes,input.uploadBytes,input.downloadBytes,input.totalBytes].some(value=>value!=null&&counter(value)===null);
  if(used===null&&input.usedBytes==null&&upload!==null&&download!==null){
    const sum=upload+download;if(Number.isSafeInteger(sum))used=sum;else invalid=true;
  }
  return {used,upload,download,total,invalid,aggregate:input.usedBytes!=null,
    percent:used!==null&&total!==null&&total>0?Math.min(100,used/total*100):null,
    overQuota:used!==null&&total!==null&&used>total};
}

/** Legacy lastError is free text. Display only fixed phase summaries, never
 * provider URLs, response fragments or credential-bearing exception text. */
export function subscriptionFailureSummary(
  error: string | null | undefined,
  phase?: string | null,
  rolledBack?: boolean | null,
): { unknown: boolean; message: string; chipLabel: string; technicalDetails: string | null } | null {
  const formatted = formatConfigFailure({ message: error, phase, rolledBack });
  if (!formatted) return null;
  return {
    unknown: formatted.isUnknown,
    message: formatted.summary,
    chipLabel: formatted.chipLabel,
    technicalDetails: formatted.technicalDetails,
  };
}
