import { expect, test } from '@playwright/test';

test('filtered list, single node and explicit URLTest refresh submit one scoped job each', async ({ page }) => {
  const calls: unknown[] = [];
  await page.exposeFunction('recordProbeRequest', (input: unknown) => calls.push(input));
  await page.addInitScript(() => {
    type JobArgs = { request: { kind: string; targetTags: string[] }; expectedScope: unknown };
    Object.assign(window, { __TAURI_INTERNALS__: { invoke: async (command: string, args: JobArgs) => {
      if (command !== 'gui_probe_job_start') throw new Error(command);
      await (window as unknown as { recordProbeRequest(input: JobArgs): Promise<void> }).recordProbeRequest(args);
      return {
        ...args.request, scope: args.expectedScope, id: 1, state: 'running',
        completed: 0, succeeded: 0, failed: 0, results: [],
        startedAtUnixMs: 1, updatedAtUnixMs: 1, deadlineAtUnixMs: 60_000,
      };
    } } });
  });

  const open = () => page.goto('/?panel=nodes&shared-probes');
  await open();
  await page.locator('.group-name').filter({ hasText: /^auto$/ }).click();
  await page.getByPlaceholder('搜索节点').fill('B');
  await expect(page.locator('.grid-card-name')).toHaveText(['B']);
  await page.getByRole('button', { name: '测试全部节点延迟' }).click();
  await expect.poll(() => calls.length).toBe(1);

  await open();
  await page.getByRole('button', { name: '测试 B 延迟', exact: true }).click();
  await expect.poll(() => calls.length).toBe(2);

  await open();
  await page.getByRole('button', { name: '测试 auto 延迟', exact: true }).click();
  const scoped = (kind: string, tag: string) => ({
    request: expect.objectContaining({ kind, targetTags: [tag] }),
    expectedScope: { profileId: 'fixture', configRevision: '1', coreInstanceId: 1 },
  });
  await expect.poll(() => calls).toEqual([
    scoped('outbound', 'B'), scoped('outbound', 'B'), scoped('manual_policy', 'auto'),
  ]);
  await expect(page.getByLabel('保存结果')).toBeEmpty();
});
