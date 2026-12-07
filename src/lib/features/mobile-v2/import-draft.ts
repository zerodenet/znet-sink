const MAX_PENDING_IMPORT_DRAFTS = 16;

let draftSeq = 0;
const pendingImportDrafts = new Map<string, string>();

/**
 * Store a raw import draft (e.g. unrecognized QR payload that may contain credentials)
 * in process memory only, returning an opaque ID safe to pass through navigation params
 * and browser history.state.
 */
export function setPendingImportDraft(source: string): string {
	const id = `draft-${++draftSeq}-${Math.random().toString(36).slice(2, 8)}`;
	if (pendingImportDrafts.size >= MAX_PENDING_IMPORT_DRAFTS) {
		const oldestKey = pendingImportDrafts.keys().next().value;
		if (oldestKey !== undefined) {
			pendingImportDrafts.delete(oldestKey);
		}
	}
	pendingImportDrafts.set(id, source);
	return id;
}

/**
 * Consume and remove a pending import draft by opaque ID.
 */
export function takePendingImportDraft(draftId: string | null | undefined): string | null {
	if (!draftId) return null;
	const value = pendingImportDrafts.get(draftId);
	if (value === undefined) return null;
	pendingImportDrafts.delete(draftId);
	return value;
}

export function clearPendingImportDrafts(): void {
	pendingImportDrafts.clear();
}
