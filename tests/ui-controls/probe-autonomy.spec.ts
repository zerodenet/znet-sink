import { test, expect } from '@playwright/test';
for (const [width, height, theme] of [[900,650,'dark'],[900,650,'light'],[1200,800,'dark'],[1200,800,'light']] as const) {
test(`node batch keeps layout when starting and stopping at ${width} in ${theme}`, async ({ page }, testInfo) => {
  test.setTimeout(90000);
  await page.setViewportSize({width,height});
  await page.addInitScript(() => {
    let job: Record<string, unknown>;
    Object.assign(window, { __TAURI_INTERNALS__: { invoke: async (command: string, args: any) => {
      if (command === 'gui_probe_job_start') {
        job = {id:1,scope:{profileId:'fixture',configRevision:1,coreInstanceId:1},kind:args.request.kind,state:'running',targetTags:args.request.targetTags,results:[],completed:0,succeeded:0,failed:0,startedAtUnixMs:1,updatedAtUnixMs:1,deadlineAtUnixMs:60000};
        return job;
      }
      if (command === 'gui_probe_job_cancel') {
        const response = new Promise<void>(resolve => window.addEventListener('fixture-probe-cancel-response', () => resolve(), { once: true }));
        window.dispatchEvent(new CustomEvent('fixture-save',{detail:{jobId:args.jobId}}));
        await response;
        return {...job,state:'cancelled',updatedAtUnixMs:2};
      }
      throw new Error(`Unexpected command: ${command}`);
    }}});
  });
  await page.goto(`/?panel=nodes&layout=compact&theme=${theme}`, {waitUntil:'domcontentloaded', timeout:60000});
  const start = page.getByRole('button',{name:'测试全部节点延迟',exact:true});
  await expect(start).toBeEnabled();
  const geometry = () => page.evaluate(() => ['.node-toolbar','.search-wrap','.toolbar-actions','.probe-action'].map(selector => {
    const { x, y, width, height } = document.querySelector(selector)!.getBoundingClientRect();
    return { x, y, width, height };
  }));
  // Compare the settled toolbar, not a frame of the page entrance animation.
  await page.evaluate(async () => {
    await document.fonts.ready;
    const root = document.querySelector('.nodes-root')!;
    await Promise.all(root.getAnimations().map(animation => animation.finished));
  });
  const idle = await geometry();
  await page.screenshot({animations:'disabled',path:testInfo.outputPath('probe-idle.png')});
  await start.click();
  const stop = page.getByRole('button',{name:'停止全部节点测速',exact:true});
  await expect(stop).toBeVisible();
  await expect(page.getByRole('status',{name:'节点测速进度 0/6'})).toBeVisible();
  await expect.poll(geometry).toEqual(idle);
  await page.screenshot({animations:'disabled',path:testInfo.outputPath('probe-running.png')});
  await expect(stop).toHaveAttribute('title', '停止批量测速');
  await stop.click();
  await expect(page.locator('.node-toolbar').getByRole('button',{name:'正在停止节点测速'})).toBeDisabled();
  await expect(page.getByLabel('保存结果')).toContainText('"jobId":1');
  await page.evaluate(() => window.dispatchEvent(new Event('fixture-probe-cancel-response')));
  await expect(stop).toHaveCount(0);
  await expect(start).toBeEnabled();
  await expect.poll(geometry).toEqual(idle);
});
}

test('stopping batch probes leaves the unrelated single probe running', async ({ page }) => {
  const cancelled: number[] = [];
  await page.exposeFunction('recordProbeCancellation', (id: number) => cancelled.push(id));
  await page.addInitScript(() => {
    Object.assign(window, { __TAURI_INTERNALS__: { invoke: async (command: string, args: {jobId: number}) => {
      if (command !== 'gui_probe_job_cancel') throw new Error(`Unexpected command: ${command}`);
      await (window as unknown as { recordProbeCancellation(id: number): Promise<void> }).recordProbeCancellation(args.jobId);
      return {
        id: args.jobId, scope: {profileId:'fixture',configRevision:1,coreInstanceId:1},
        kind:'outbound', state:'cancelled', targetTags:[], results:[],
        completed:0, succeeded:0, failed:0, startedAtUnixMs:1, updatedAtUnixMs:2, deadlineAtUnixMs:60000,
      };
    } } });
  });
  await page.goto('/?panel=nodes&probe=mixed');
  const single = page.getByRole('button', {name:'测试 node-a 延迟'});
  await expect(single.locator('.animate-spin')).toBeVisible();
  await expect(page.getByRole('status', {name:'节点测速进度 987/1234'})).toBeVisible();
  const stop = page.getByRole('button', {name:'停止全部节点测速'});
  await stop.click();
  await expect(stop).toHaveCount(0);
  await expect(single.locator('.animate-spin')).toBeVisible();
  expect(cancelled).toEqual([99]);
});
