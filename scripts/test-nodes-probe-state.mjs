import assert from 'node:assert/strict';
import {
  applyProbeJobSnapshot,
  mergeActiveProbeJobs,
  shouldApplyNodeScreenSnapshot,
} from '$lib/components/tabs/nodes-probe-state';

const job = (id, state, updatedAtUnixMs, extra = {}) => ({
  id,
  scope: { profileId: 'profile-a', configRevision: 1, coreInstanceId: 1 },
  kind: 'outbound',
  state,
  targetTags: ['node-a'],
  results: [],
  completed: 0,
  succeeded: 0,
  failed: 0,
  startedAtUnixMs: 100,
  updatedAtUnixMs,
  deadlineAtUnixMs: 30_100,
  ...extra,
});

{
  let state = { directJobs: new Map(), terminalJobIds: new Set() };
  state = applyProbeJobSnapshot(state, job(1, 'running', 101));
  assert.equal(mergeActiveProbeJobs([], state.directJobs, state.terminalJobIds).length, 1);

  state = applyProbeJobSnapshot(state, job(1, 'failed', 200, { completed: 1, failed: 1 }));
  assert.equal(mergeActiveProbeJobs([job(1, 'running', 150)], state.directJobs, state.terminalJobIds).length, 0);

  // A very fast terminal event can arrive before the start invoke resolves.
  // The delayed running response must not resurrect the spinner.
  state = applyProbeJobSnapshot(state, job(1, 'running', 101));
  assert.equal(state.directJobs.has(1), false);
  assert.equal(state.terminalJobIds.has(1), true);
}

{
  let state = { directJobs: new Map(), terminalJobIds: new Set() };
  state = applyProbeJobSnapshot(state, job(2, 'running', 200));
  const ignored = applyProbeJobSnapshot(state, job(2, 'running', 150));
  assert.equal(ignored.directJobs.get(2).updatedAtUnixMs, 200);
}

assert.equal(shouldApplyNodeScreenSnapshot({
  currentRevision: 8,
  candidateRevision: 9,
  requestSequence: 4,
  lastAppliedRequest: 3,
}), true);
assert.equal(shouldApplyNodeScreenSnapshot({
  currentRevision: 9,
  candidateRevision: 8,
  requestSequence: 5,
  lastAppliedRequest: 3,
}), false);
assert.equal(shouldApplyNodeScreenSnapshot({
  currentRevision: 8,
  candidateRevision: 9,
  requestSequence: 2,
  lastAppliedRequest: 3,
}), false);

{
  const currentShared = { coreInstanceId: 'kernel-a', configGeneration: '1', networkGeneration: '4', version: '9007199254740993' };
  const accept = candidate => shouldApplyNodeScreenSnapshot({
    currentShared, candidateShared: { ...currentShared, ...candidate },
    currentRevision: 5, candidateRevision: 6, requestSequence: 3, lastAppliedRequest: 2,
  });
  assert.equal(accept({version:'9007199254740992'}), false);
  assert.equal(accept({networkGeneration:'3', version:'9007199254740994'}), false);
  assert.equal(accept({networkGeneration:'5', version:'0'}), true);
  assert.equal(accept({configGeneration:'0', networkGeneration:'9'}), false);
  assert.equal(accept({coreInstanceId:'kernel-b', version:'0'}), true);
}

// Host timestamps can tie when the command reply, progress and a snapshot
// cross in flight. A late start must not discard the operation or its progress.
{
  const state = { directJobs: new Map(), terminalJobIds: new Set() };
  const progress = (completed, operationId = 'run-7') => job(7, 'running', 200, {
    sharedProgress: { operationId, completed, total: 3 },
  });
  const latest = progress(2);
  const running = applyProbeJobSnapshot(state, latest);
  for (const stale of [job(7, 'running', 200), progress(1), progress(3, 'previous')]) {
    assert.equal(applyProbeJobSnapshot(running, stale).directJobs.get(7), latest);
    assert.equal(mergeActiveProbeJobs([latest], new Map([[7, stale]]), new Set())[0], latest);
  }
  assert.equal(applyProbeJobSnapshot(running, job(7, 'cancelled', 200)).directJobs.size, 0);
}

console.log('nodes probe state tests passed');
