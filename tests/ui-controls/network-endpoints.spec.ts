import { test, expect } from '@playwright/test';
async function open(page: import('@playwright/test').Page, query='') {
  await page.goto('/?panel=endpoints-shell'+query);
  await page.getByRole('tab',{name:'端点',exact:true}).click();
}

async function menu(row: import('@playwright/test').Locator, action: string) {
  const tag = (await row.getAttribute('aria-label'))!.slice(3);
  await row.getByLabel(`${tag} 更多操作`).click();
  await row.getByRole('button', {name:action,exact:true}).click();
}

test('the last direction is unavailable while the endpoint power switch remains usable', async ({page}) => {
  await open(page);
  const row = page.getByRole('article', {name:'端点 wg-a', exact:true});
  await row.getByLabel('wg-a 允许入站').click();
  await expect(row.getByLabel('wg-a 允许入站')).not.toBeChecked();
  await expect(row.getByLabel('wg-a 允许出站')).toBeDisabled();
  await expect(row.getByLabel('wg-a 允许出站')).toBeChecked();
  await expect(row).not.toContainText('至少保留一个方向');
  await row.getByRole('switch', {name:'停用端点',exact:true}).click();
  await expect(row.getByText('已停止',{exact:true})).toBeVisible();
  await expect(row.getByLabel('wg-a 允许出站')).toBeChecked();
  await expect(row.getByLabel('wg-a 允许入站')).toBeEnabled();
  await page.screenshot({path:test.info().outputPath('endpoint-directions.png'),fullPage:true});
});

test('invalid saved directions can be repaired through the local editor when the runtime catalog fails', async ({page}) => {
  await open(page, '&invalid-local-directions=1');
  await expect(page.getByLabel('端点目录状态')).toContainText('同步失败');
  const local = page.getByRole('article', {name:'本地端点 wg-a', exact:true});
  await expect(local).toBeVisible();
  await local.getByLabel('wg-a 更多操作').click();
  await local.getByRole('button', {name:'编辑端点',exact:true}).click();
  const dialog = page.getByRole('dialog');
  await expect(dialog).toContainText('此端点尚未选择方向');
  await dialog.getByRole('checkbox', {name:'允许出站',exact:true}).check();
  await expect(dialog.getByRole('checkbox', {name:'允许出站',exact:true})).toBeDisabled();
  await dialog.getByRole('switch', {name:'启用此本地端点',exact:true}).click();
  await dialog.getByRole('button', {name:'保存端点',exact:true}).click();
  await expect(dialog).toHaveCount(0);
  const runtime = page.getByRole('article', {name:'端点 wg-a',exact:true});
  await expect(runtime.getByText('已停止',{exact:true})).toBeVisible();
  await expect(runtime.getByLabel('wg-a 允许出站')).toBeChecked();
  await expect(page.getByLabel('端点目录状态')).toContainText('已同步');
  await expect(page.getByLabel('保存结果')).toContainText('"enabled":false');
  await expect(page.getByLabel('保存结果')).toContainText('"directions":{"inbound":false,"outbound":true}');
  await page.screenshot({path:test.info().outputPath('endpoint-direction-recovered.png'),fullPage:true});
});

test('endpoint refresh failures and card facts keep the entire directory layout stable',async({page})=>{
  await page.clock.install();await open(page);
  const row=page.getByRole('article',{name:'端点 wg-a',exact:true});
  await expect(row).toBeVisible();
  const card=await row.elementHandle();
  const boxes=()=>page.locator('.endpoints-panel').evaluate(panel=>
    [...panel.querySelectorAll('header,.search,.endpoint-card,.endpoint-card footer')].map(el=>{
      const r=el.getBoundingClientRect();return {x:r.x,y:r.y,width:r.width,height:r.height};
    }));
  // Measure after the finite page entrance transition. A cold render can be
  // visible while its transform is still moving by a fraction of a pixel.
  await page.locator('.endpoints-panel').evaluate(async () => {
    await Promise.all(document.getAnimations().filter(animation => animation.effect?.getComputedTiming().iterations !== Infinity).map(animation => animation.finished.catch(() => {})));
  });
  const before=await boxes();
  await page.evaluate(()=>window.dispatchEvent(new CustomEvent('fixture-endpoint-read-state',{detail:{delay:200,catalogError:true}})));
  await page.clock.runFor(11000);
  await expect(page.getByLabel('端点目录状态')).toContainText('同步失败');
  await expect(page.locator('.panel-error-banner')).toBeVisible();
  expect((await boxes()).map(({width,height})=>({width,height}))).toEqual(before.map(({width,height})=>({width,height})));
  await expect(row.getByRole('switch')).toBeDisabled();
  expect(await card!.evaluate(el=>el.isConnected)).toBe(true);
  await page.evaluate(()=>{
    window.dispatchEvent(new CustomEvent('fixture-endpoint-read-state',{detail:{catalogError:false}}));
    window.dispatchEvent(new CustomEvent('fixture-endpoint-facts',{detail:{error:true,addresses:false}}));
  });
  await page.clock.runFor(11000);
  await expect(row.getByRole('alert')).toContainText('端点握手暂时失败');
  await expect(page.getByLabel('端点目录状态')).toContainText('已同步');
  expect(await boxes()).toEqual(before);
  await expect(row.getByRole('switch')).toBeEnabled();
  await page.evaluate(()=>{
    window.dispatchEvent(new Event('fixture-endpoint-hold-read'));
    window.dispatchEvent(new Event('fixture-reload-config'));
    window.dispatchEvent(new CustomEvent('client-core:updated',{detail:{revision:3,scope:{profileId:'fixture',configRevision:2,coreInstanceId:1}}}));
  });
  await expect(row.getByRole('switch')).toBeDisabled();
  expect(await card!.evaluate(el=>el.isConnected)).toBe(true);
  expect(await boxes()).toEqual(before);
  await page.evaluate(()=>window.dispatchEvent(new Event('fixture-endpoint-release-read')));
  await page.clock.runFor(1000);
  await expect(row.getByRole('switch')).toBeEnabled();
  expect(await boxes()).toEqual(before);
});

test('opened endpoint details hold their size through background failure and recovery',async({page})=>{
  await page.clock.install();await open(page);
  const row=page.getByRole('article',{name:'端点 wg-a',exact:true});
  await menu(row,'协议详情');
  const dialog=page.getByRole('dialog');
  await expect(dialog).toContainText('example.test:51820');
  const size=()=>dialog.evaluate(el=>{const r=el.getBoundingClientRect();return{x:r.x,y:r.y,width:r.width,height:r.height};});
  const before=await size();
  await page.evaluate(()=>window.dispatchEvent(new CustomEvent('fixture-endpoint-read-state',{detail:{delay:200,detailsError:true}})));
  await page.clock.runFor(6000);
  await expect(dialog.getByRole('alert')).toContainText('协议详情读取中断');
  await expect(dialog).not.toContainText('example.test:51820');
  expect(await size()).toEqual(before);
  await page.evaluate(()=>window.dispatchEvent(new CustomEvent('fixture-endpoint-read-state',{detail:{detailsError:false}})));
  await page.clock.runFor(6000);
  await expect(dialog).toContainText('example.test:51820');
  expect(await size()).toEqual(before);
});

test('generic endpoint management renders actual facts and only confirmed changes', async ({page})=>{
  await open(page,'&delayed=1');
  const wg=page.getByRole('article',{name:'端点 wg-a',exact:true});
  const mesh=page.getByRole('article',{name:'端点 mesh-b',exact:true});
  await expect(mesh).toContainText('future_mesh');
  await expect(wg.getByLabel('本机隧道 IP')).toContainText('10.66.0.2/32');
  await expect(wg.getByLabel('本机隧道 IP')).toContainText('fd66:1234:5678:90ab::2/128');
  await expect(wg.getByLabel('本机隧道 IP')).not.toContainText('example.test:51820');
  await expect(mesh.getByLabel('本机隧道 IP')).toHaveCount(0);
  await expect(wg.getByLabel('活动连接')).toContainText(/数据报\s*2/);
  await wg.getByRole('switch',{name:'停用端点',exact:true}).click();
  await expect(wg.getByRole('switch',{name:'停用端点',exact:true})).toBeDisabled();
  await expect(wg.getByText(/^运行中/)).toBeVisible();
  await expect(wg.getByText('已停止',{exact:true})).toBeVisible();
  await expect(mesh.getByText('运行中',{exact:true})).toBeVisible();
  await expect(page.getByLabel('保存结果')).toContainText('"coreInstanceId":"core-1"');
  await wg.getByRole('switch',{name:'启用端点',exact:true}).click();
  await expect(wg.getByText(/^运行中/)).toBeVisible();
  await menu(wg, '协议详情');
  await expect(page.getByLabel('端点协议详情')).toContainText('example.test:51820');
  await expect(page.getByLabel('端点协议详情')).toContainText('认证远端未提供');
  await page.getByRole('dialog').getByRole('button', {name:'关闭',exact:true}).click();
  await page.locator('.endpoints-panel').evaluate(element => { element.scrollTop = 0; });
  await page.screenshot({ path: test.info().outputPath('endpoint-management.png'), fullPage: true });
});

test('directions apply on click, disable while pending, and respect kernel limits',async({page})=>{
  await open(page,'&delayed=1');
  const wg=page.getByRole('article',{name:'端点 wg-a',exact:true});
  const outbound=wg.getByLabel('wg-a 允许出站');
  await expect(outbound).toBeEnabled();
  await expect(outbound).toHaveAttribute('title',/重启此端点并断开现有连接/);
  await outbound.click();
  await expect(outbound).toBeDisabled();
  await expect(outbound).toBeChecked();
  await expect(wg.getByLabel('正在应用')).toBeVisible();
  await expect(wg.getByRole('button',{name:'应用方向',exact:true})).toHaveCount(0);
  await expect(outbound).not.toBeChecked();
  await expect(wg).toContainText('仅入站');
  await expect(wg.getByText(/^运行中/)).toBeVisible();
  await expect(page.getByLabel('保存结果')).toContainText('"operation":"set_directions"');
  await expect(page.getByLabel('保存结果')).not.toContainText('persistence');
});

test('old cores and observation-only protocols have explicit unavailable controls',async({page})=>{
  await open(page,'&version=v002');
  await expect(page.getByLabel('端点管理', {exact:true}).last()).toContainText('当前内核未声明兼容的端点目录能力');
  await expect(page.getByRole('switch',{name:'停用端点',exact:true})).toHaveCount(0);
  await open(page,'&observe-only=1');
  await expect(page.getByRole('switch',{name:'停用端点',exact:true}).first()).toBeDisabled();
  await page.getByRole('article', {name: '端点 wg-a', exact:true}).getByLabel('wg-a 更多操作').click();
  await expect(page.getByRole('button',{name:'协议详情',exact:true}).first()).toBeEnabled();
});

test('conflicts remain visible after refresh without changing the intent',async({page})=>{
  await open(page,'&conflict=1');
  await page.getByRole('article',{name:'端点 wg-a',exact:true}).getByRole('switch',{name:'停用端点',exact:true}).click();
  await expect(page.locator('.panel-error-banner')).toContainText('端点意图已变化');
  await expect(page.getByRole('article',{name:'端点 wg-a',exact:true}).getByText('运行中',{exact:true})).toBeVisible();
});

test('local enable and direction preferences merge and survive configuration reload', async ({page})=>{
  await open(page);
  const row=page.getByRole('article',{name:'端点 wg-a',exact:true});
  await row.getByLabel('wg-a 允许入站').click();
  await expect(row.getByLabel('wg-a 允许入站')).not.toBeChecked();
  await row.getByRole('switch',{name:'停用端点',exact:true}).click();
  await expect(row.getByText('已停止',{exact:true})).toBeVisible();
  await expect(row).toContainText('本地');
  await row.getByLabel('wg-a 更多操作').click();
  await expect(row.getByRole('button',{name:/保存到配置|恢复配置意图/})).toHaveCount(0);
  await row.getByLabel('wg-a 更多操作').click();
  await page.evaluate(()=>window.dispatchEvent(new Event('fixture-reload-config')));
  await page.getByRole('button',{name:'刷新端点',exact:true}).click();
  await expect(row.getByText('已停止',{exact:true})).toBeVisible();
  await expect(row.getByLabel('wg-a 允许入站')).not.toBeChecked();
  await expect(row.getByLabel('wg-a 允许出站')).toBeChecked();
  await expect(page.getByRole('article',{name:'端点 mesh-b',exact:true}).getByText('运行中',{exact:true})).toBeVisible();
});

test('periodic protocol observation refreshes an already opened detail',async({page})=>{
  await page.clock.install();
  await open(page);
  const row=page.getByRole('article',{name:'端点 wg-a',exact:true});
  await menu(row, '协议详情');
  await expect(page.getByLabel('端点协议详情')).toContainText('example.test:51820');
  // The fixture updates a public fact between directory refreshes; the view
  // must query the detail again, without another click on Protocol details.
  await page.evaluate(()=>window.dispatchEvent(new Event('fixture-change-peer')));
  await page.clock.runFor(6000);
  await expect(page.getByLabel('端点协议详情')).toContainText('changed.test:51820');
});

test('passive endpoint polling retains cards and protocol details without a loading flash', async ({page}) => {
  await page.clock.install();
  await open(page, '&slow-observation=1');
  const row = page.getByRole('article', {name:'端点 wg-a',exact:true});
  await menu(row, '协议详情');
  await expect(page.getByLabel('端点协议详情')).toContainText('example.test:51820');
  await page.evaluate(() => {
    const card = document.querySelector('.endpoint-card')!;
    const observer = new MutationObserver(() => {
      if (!card.isConnected || !document.querySelector('[aria-label="端点协议详情"]')?.textContent?.includes('example.test:51820')
        || document.querySelector('[aria-label="刷新端点"]')?.querySelector('.animate-spin')) {
        observer.disconnect();
        document.body.dataset.endpointFlash = 'true';
      }
    });
    observer.observe(document.body,{subtree:true,childList:true,attributes:true});
  });
  await page.clock.runFor(21000);
  await expect(page.getByLabel('端点目录查询次数')).toHaveText('3');
  await expect(page.getByLabel('端点协议详情')).toContainText('example.test:51820');
  await expect(page.locator('body')).not.toHaveAttribute('data-endpoint-flash','true');
});

test('equivalent and delayed host events do not replace endpoint cards or search state', async ({page}) => {
  await open(page);
  const row = page.getByRole('article', {name:'端点 wg-a',exact:true});
  await expect(row).toBeVisible();
  await page.getByRole('textbox', {name:'搜索端点'}).fill('wg');
  await row.getByLabel('wg-a 更多操作').click();
  const retained = await row.elementHandle();
  await page.evaluate(() => {
    // Field order is not scope identity; an older event is not a new scope.
    for (const payload of [
      {revision:2,scope:{coreInstanceId:1,configRevision:1,profileId:'fixture'}},
      {revision:1,scope:{profileId:'other',configRevision:99,coreInstanceId:99}},
    ]) window.dispatchEvent(new CustomEvent('client-core:updated',{detail:payload}));
  });
  await expect(row.getByRole('button',{name:'协议详情',exact:true})).toBeVisible();
  await expect(page.getByRole('textbox',{name:'搜索端点'})).toHaveValue('wg');
  expect(await retained!.evaluate(element => element === document.querySelector('.endpoint-card'))).toBe(true);
});

test('restart does not clear saved local preferences',async({page})=>{
  await open(page);
  const row=page.getByRole('article',{name:'端点 wg-a',exact:true});
  await row.getByLabel('wg-a 允许入站').click();
  await expect(row.getByLabel('wg-a 允许入站')).not.toBeChecked();
  await menu(row, '重启端点');
  await expect(page.getByLabel('保存结果')).toContainText('"operation":"restart"');
  await expect(row.getByText('运行中',{exact:true})).toBeVisible();
  await expect(row.getByLabel('wg-a 允许入站')).not.toBeChecked();
});

test('host scope failure leaves observations visible and controls unavailable',async({page})=>{
  await open(page,'&host-failure=1');
  const row=page.getByRole('article',{name:'端点 wg-a',exact:true});
  await expect(row.getByText('运行中',{exact:true})).toBeVisible();
  await expect(row.getByRole('switch',{name:'停用端点',exact:true})).toBeDisabled();
  await expect(page.locator('.panel-error-banner')).toContainText('客户端状态未确认');
});


test('endpoint lifecycle has an independent page and polling ends on leaving it', async ({ page }) => {
  await page.clock.install();
  await page.goto('/?panel=endpoints-shell');
  await expect(page.locator('.nodes-root')).toBeVisible();
  await expect(page.getByLabel('端点目录查询次数')).toHaveText('0');
  await expect(page.getByRole('button', { name: '端点管理', exact: true })).toHaveCount(0);
  await page.getByRole('tab', { name: '端点', exact: true }).click();
  await expect(page.locator('.endpoints-workspace')).toBeVisible();
  await expect(page.locator('.nodes-root')).toHaveCount(0);
  await expect(page.getByRole('article', { name: '端点 mesh-b', exact: true })).toBeVisible();
  await page.getByRole('tab', { name: '节点', exact: true }).click();
  await expect(page.locator('.nodes-root')).toBeVisible();
  await expect(page.locator('.endpoints-workspace')).toHaveCount(0);
  const reads = await page.getByLabel('端点目录查询次数').textContent();
  await page.clock.runFor(6000);
  await expect(page.getByLabel('端点目录查询次数')).toHaveText(reads!);
  await page.getByRole('tab', { name: '端点', exact: true }).click();
  await expect(page.getByRole('article', { name: '端点 wg-a', exact: true })).toBeVisible();
  await expect(page.getByLabel('端点目录查询次数')).not.toHaveText(reads!);
});

test('main tab round-trip keeps the endpoint traffic peak on the first frame and appends the next sample', async ({ page }) => {
  await page.clock.install();
  await page.goto('/?panel=endpoints-shell&tab=endpoints');
  const row = page.getByRole('article', { name: '端点 wg-a', exact: true });
  await expect(row.getByLabel('端点实时流量')).toBeVisible();
  const chart = row.locator('.traffic svg[data-ceiling]');
  const rx = row.locator('.traffic path.rx');
  const segments = async () => ((await rx.getAttribute('d'))?.match(/[ML]/g) ?? []).length;
  const refresh = page.getByRole('button', { name: '刷新端点', exact: true });
  await page.clock.runFor(3000);
  await refresh.click();
  await expect(rx).toHaveCount(1);
  const firstD = await rx.getAttribute('d');
  await page.clock.runFor(1000);
  await expect(refresh).toBeEnabled();
  await refresh.click();
  await expect.poll(async () => await rx.getAttribute('d')).not.toBe(firstD);
  const peakCeiling = Number(await chart.getAttribute('data-ceiling'));

  await page.getByRole('tab', { name: '节点', exact: true }).click();
  await expect(page.locator('.endpoints-workspace')).toHaveCount(0);
  await page.clock.runFor(1000);
  await page.getByRole('tab', { name: '端点', exact: true }).click();

  // First frame after returning must reuse the persisted peak and history.
  await expect(row.getByLabel('端点实时流量')).toBeVisible();
  await expect(rx).toHaveCount(1);
  expect(Number(await chart.getAttribute('data-ceiling'))).toBeGreaterThanOrEqual(peakCeiling);
  const returnedSegments = await segments();
  expect(returnedSegments).toBeGreaterThan(2);

  // The next sample appends to the restored curve without shrinking the peak scale.
  await page.clock.runFor(1000);
  await expect(refresh).toBeEnabled();
  await refresh.click();
  await expect.poll(segments).toBeGreaterThan(returnedSegments);
  expect(Number(await chart.getAttribute('data-ceiling'))).toBeGreaterThanOrEqual(peakCeiling);
});

test('lite navigation does not expose or query endpoint management', async ({ page }) => {
  await page.goto('/?panel=endpoints-shell&mode=lite');
  await expect(page.locator('.nodes-root')).toBeVisible();
  await expect(page.getByRole('tab', { name: '端点', exact: true })).toHaveCount(0);
  await expect(page.getByRole('button', { name: '端点管理', exact: true })).toHaveCount(0);
  await expect(page.getByLabel('端点目录查询次数')).toHaveText('0');
});


test('compact cards plot counter deltas without save or apply steps', async ({page}) => {
  await open(page);
  const row = page.getByRole('article', {name:'端点 wg-a',exact:true});
  await expect(row.getByLabel('端点实时流量')).toBeVisible();
  await expect(row.locator('.save-options')).toHaveCount(0);
  await expect(row.getByRole('button', {name:'重启端点',exact:true})).toBeHidden();
  await page.getByRole('button', {name:'刷新端点',exact:true}).click();
  await expect(row.locator('.traffic path.rx')).toHaveCount(1);
  await expect(row.locator('.rates')).not.toContainText('—');
  await row.getByLabel('wg-a 更多操作').click();
  await expect(row.getByRole('button',{name:/保存到配置|应用方向/})).toHaveCount(0);
  await expect(page.getByRole('dialog')).toHaveCount(0);
  await expect(page.getByLabel('保存结果')).toBeEmpty();
});

test('a temporary loss of both endpoint counters leaves a gap in the retained curve', async ({ page }) => {
  await page.clock.install();
  await open(page);
  const row = page.getByRole('article', { name: '端点 wg-a', exact: true });
  const rx = row.locator('.traffic path.rx');
  const refresh = async () => {
    await page.clock.runFor(1000);
    await page.getByRole('button', { name: '刷新端点', exact: true }).click();
  };
  await expect(row.getByLabel('端点实时流量')).toBeVisible();
  await refresh();
  await expect(rx).toHaveCount(1);
  await page.evaluate(() => history.replaceState(null, '', location.search + '&missing-counters=1'));
  await refresh();
  await expect(row.locator('.rates')).toContainText('—');
  await expect(rx).toHaveCount(1);
  await page.evaluate(() => history.replaceState(null, '', '?panel=endpoints-shell'));
  await refresh();
  await refresh();
  await expect.poll(async () => ((await rx.getAttribute('d'))?.match(/M/g) ?? []).length).toBeGreaterThanOrEqual(2);
});

test('missing byte counters do not become a fake zero rate or decorative chart', async ({page}) => {
  await open(page,'&missing-counters=1');
  const row = page.getByRole('article', {name:'端点 wg-a',exact:true});
  await expect(row.getByLabel('端点实时流量')).toContainText('暂无流量数据');
  await expect(row.locator('.traffic path.rx')).toHaveCount(0);
  await expect(row.locator('.rates')).toContainText('—');
});


test('stale counter observations hide the live rate and restart its baseline on recovery', async ({page}) => {
  await page.clock.install();
  await open(page, '&frozen-samples=1');
  const row = page.getByRole('article', {name:'端点 wg-a',exact:true});
  await expect(row.getByText('运行中', {exact:true})).toBeVisible();
  await page.clock.runFor(6000);
  await expect(row.locator('.rates')).not.toContainText('—');
  // Stop the source after a real interval; startup/focus reads may share a timestamp.
  await page.evaluate(() => window.dispatchEvent(new Event('fixture-freeze-traffic')));
  await page.clock.runFor(20000);
  await expect(row.getByLabel('端点实时流量')).toContainText('采样中断');
  await expect(row.locator('.rates')).toContainText('—');
  await page.evaluate(() => window.dispatchEvent(new Event('fixture-resume-traffic')));
  await page.getByRole('button', {name:'刷新端点',exact:true}).click();
  await expect(row.locator('.rates')).toContainText('—');
  await expect(row.getByLabel('端点实时流量')).not.toContainText('采样中断');
  await page.clock.runFor(6000);
  await expect(row.locator('.rates')).not.toContainText('—');
  await expect(row.getByLabel('端点实时流量')).not.toContainText('采样中断');
});

test('direction failure retains confirmed state and unmatched endpoint declarations are observation-only',async({page})=>{
  await open(page,'&conflict=1');
  const row=page.getByRole('article',{name:'端点 wg-a',exact:true});
  await row.getByLabel('wg-a 允许入站').click();
  await expect(page.locator('.panel-error-banner')).toContainText('端点意图已变化');
  await expect(row.getByLabel('wg-a 允许入站')).toBeChecked();
  await open(page,'&unowned=1');
  await expect(row.getByRole('switch',{name:'停用端点',exact:true})).toBeDisabled();
  await expect(row.getByLabel('wg-a 允许入站')).toBeDisabled();
});

test('failed composite direction switch restores the original enable and direction state',async({page})=>{
  await open(page,'&restart-failure=1');
  const row=page.getByRole('article',{name:'端点 wg-a',exact:true});
  await row.getByLabel('wg-a 允许出站').click();
  await expect(page.locator('.panel-error-banner')).toContainText('已恢复原状态');
  await expect(row.getByLabel('wg-a 允许出站')).toBeChecked();
  await expect(row.getByRole('switch',{name:'停用端点',exact:true})).toBeChecked();
  await expect(row.getByText('运行中',{exact:true})).toBeVisible();
  await expect(row).not.toContainText('本地');
  await open(page,'&old-preconditions=1');
  await expect(row.getByLabel('wg-a 允许出站')).toBeDisabled();
  await expect(row.getByLabel('wg-a 允许出站')).toHaveAttribute('title',/升级内核/);
});


test('endpoint details retain long public facts at narrow widths and distinguish missing counters from zero', async ({page}) => {
  await open(page, '&long-details=1&zero-counters=1');
  const row = page.getByRole('article', {name:'端点 wg-a', exact:true});
  await menu(row, '协议详情');
  const dialog = page.getByRole('dialog');
  await expect(dialog.getByRole('heading', { level: 4, name: 'Peer 1', exact: true })).toBeVisible();
  await expect(dialog).toContainText('q3b2T3yN7WvK5sR8dM1xP4cL6jH9aF0uE2nG5zB7kVQ=');
  await expect(dialog).toContainText('fd00:1234:5678:9abc::/64');
  for (const width of [752, 360]) {
    await page.setViewportSize({width, height:800});
    await expect(row.getByLabel('本机隧道 IP')).toContainText('fd66:1234:5678:90ab::2/128');
    expect(await row.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
    await expect(page.getByRole('region', {name:'Peer 1', exact:true})).toBeVisible();
    expect(await dialog.evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
    expect(await page.getByRole('region', {name:'Peer 1', exact:true}).evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
    await page.screenshot({path:test.info().outputPath(`protocol-detail-${width}.png`)});
  }
  await dialog.getByRole('button', {name:'关闭',exact:true}).click();
  await menu(row, '观测详情');
  await expect(dialog.getByLabel('内层累计流量')).toContainText(/接收\s*0 B/);
  await expect(dialog.getByLabel('内层累计流量')).toContainText(/发送\s*0 B/);
  await expect(dialog.getByLabel('外层累计流量')).toContainText(/接收\s*—/);
  await expect(dialog).toContainText('健康未知');
  expect(await dialog.getByLabel('端点观测详情').evaluate(el => el.scrollWidth <= el.clientWidth)).toBe(true);
  await page.screenshot({path:test.info().outputPath('observation-detail-360.png')});
});

for (const [width, height] of [[900, 650], [1200, 800]]) {
  for (const theme of ['light', 'dark']) {
    test(`endpoint DNS declaration remains accessible via toolbar dialog and card detail when runtime directory fails ${width} ${theme}`, async ({page}, info) => {
      await page.setViewportSize({width, height});
      await open(page, `&dns-endpoints&theme=${theme}`);
      // Compact toolbar entry replaces the old bulky banner above the card grid.
      await expect(page.locator('.endpoint-dns-bar')).toHaveCount(0);
      const trigger = page.getByRole('button', {name: '端点策略与 DNS', exact: true});
      await expect(trigger).toBeVisible();
      await trigger.click();
      const dialog = page.getByRole('dialog');
      const dns = dialog.getByRole('region', {name: '端点 DNS 声明'});
      await expect(dns).toContainText('Starters');
      await expect(dns).toContainText('UDP 192.168.1.180:53');
      await expect(dns).toContainText('非默认 · 需 DNS 分流规则');
      await expect(dialog.getByRole('button', {name: 'DNS 设置与分流'})).toBeEnabled();
      await dialog.getByRole('button', {name: '关闭', exact: true}).click();

      // Still accessible even when runtime catalog refresh fails.
      await page.evaluate(() => window.dispatchEvent(new CustomEvent('fixture-endpoint-read-state', {detail: {catalogError: true}})));
      await page.getByRole('button', {name: '刷新端点', exact: true}).click();
      await expect(page.getByLabel('端点目录状态')).toContainText('同步失败');
      await expect(trigger).toBeEnabled();
      await trigger.click();
      await expect(page.getByRole('region', {name: '端点 DNS 声明'})).toContainText('Starters');
      await page.screenshot({path: info.outputPath('endpoint-dns.png'), animations: 'disabled'});
    });
  }
}
test('tailscale endpoint renders zero.endpoint.tailscale.v1 protocol details and supports local authoring', async ({page}) => {
  await page.addInitScript(() => {
    (window as any).savedWrites = [];
    window.addEventListener('fixture-save', event => (window as any).savedWrites.push((event as CustomEvent).detail));
  });
  await open(page, '&tailscale=1');

  // 1. Inspect runtime Tailscale protocol details
  const tsCard = page.getByRole('article', { name: '端点 ts-office', exact: true });
  await expect(tsCard).toBeVisible();
  await expect(tsCard).toContainText('tailscale');
  await expect(tsCard.getByLabel('本机隧道 IP')).toContainText('100.64.0.12 · fd7a:115c:a1e0::12');
  await menu(tsCard, '协议详情');
  const detailDialog = page.getByRole('dialog');
  await expect(detailDialog).toContainText('Tailscale 节点状态');
  await expect(detailDialog).toContainText('100.64.0.12');
  await expect(detailDialog).toContainText('DERP #4');
  await expect(detailDialog).toContainText('tailnet-demo.ts.net');
  await expect(detailDialog).toContainText('直连已验证');
  await expect(detailDialog).toContainText('203.0.113.42:41641');
  await detailDialog.getByRole('button', { name: '关闭', exact: true }).click();

  // 2. Author a new local Tailscale endpoint
  await page.getByRole('button', { name: '创建端点', exact: true }).click();
  const editor = page.getByRole('dialog', { name: '创建本地端点' });
  await expect(editor).toBeVisible();
  await editor.getByRole('radio', { name: 'Tailscale', exact: true }).click();
  await editor.getByLabel('端点名称（Tag）').fill('ts-lab');
  await editor.getByLabel('Auth Key').fill('tskey-auth-demo-123456');
  await editor.getByLabel('节点主机名（Hostname）').fill('lab-node');
  await editor.getByRole('button', { name: '保存端点', exact: true }).click();
  await expect(editor).toHaveCount(0);

  await expect(page.getByRole('article', { name: '本地端点 ts-lab', exact: true })).toBeVisible();
  const writes = await page.evaluate(() => (window as any).savedWrites);
  expect(writes.at(-1)?.userEndpoints?.[0]).toMatchObject({
    tag: 'ts-lab',
    enabled: true,
    protocol: {
      type: 'tailscale',
      control_url: 'https://controlplane.tailscale.com',
      auth_key: 'tskey-auth-demo-123456',
      hostname: 'lab-node',
    },
  });
});

test('endpoint policy authoring persists capture CIDRs, DNS server, and domain splits into overview dialog', async ({page}) => {
  await page.addInitScript(() => {
    (window as any).savedWrites = [];
    window.addEventListener('fixture-save', event => (window as any).savedWrites.push((event as CustomEvent).detail));
  });
  await open(page, '&tailscale=1');

  await page.getByRole('button', { name: '创建端点', exact: true }).click();
  const editor = page.getByRole('dialog', { name: '创建本地端点' });
  await expect(editor).toBeVisible();
  await editor.getByRole('radio', { name: 'Tailscale', exact: true }).click();
  await editor.getByLabel('端点名称（Tag）').fill('office');
  await editor.getByLabel('接管网段（IP / CIDR，每行或逗号分隔）').fill('192.168.1.0/24');
  await editor.getByLabel('端点 DNS 服务器 IP（逗号或换行分隔）').fill('192.168.1.180');
  await editor.getByLabel('DNS 分流域名（后缀，每行或逗号分隔）').fill('corp.example.com');
  await editor.getByRole('button', { name: '保存端点', exact: true }).click();
  await expect(editor).toHaveCount(0);

  await page.getByRole('button', { name: '端点策略与 DNS', exact: true }).click();
  const summaryDialog = page.getByRole('region', { name: '端点 DNS 声明' });
  await expect(summaryDialog).toBeVisible();
  await expect(summaryDialog).toContainText('office');
  await expect(summaryDialog).toContainText('192.168.1.0/24');
  await expect(summaryDialog).toContainText('UDP 192.168.1.180:53');
  await expect(summaryDialog).toContainText('corp.example.com');

  const writes = await page.evaluate(() => (window as any).savedWrites);
  expect(writes.at(-1)?.userEndpoints?.[0]).toMatchObject({
    tag: 'office',
    dns: {
      servers: ['192.168.1.180'],
      use_as_default: false,
    },
    policy: {
      capture_cidrs: ['192.168.1.0/24'],
      dns_domains: ['corp.example.com'],
    },
  });
});

test('wireguard .conf import without AllowedIPs warns, refuses implicit 0.0.0.0/0 widening, and keeps DNS search domains separate from split DNS', async ({page}) => {
  await page.addInitScript(() => {
    (window as any).savedWrites = [];
    window.addEventListener('fixture-save', event => (window as any).savedWrites.push((event as CustomEvent).detail));
  });
  await open(page);

  await page.getByRole('button', { name: '创建端点', exact: true }).click();
  const editor = page.getByRole('dialog', { name: '创建本地端点' });
  await expect(editor).toBeVisible();
  await editor.getByLabel('端点名称（Tag）').fill('wg-narrow');

  await editor.getByRole('button', { name: '导入 .conf', exact: true }).click();
  const priv = 'BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc=';
  const pub = 'CQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQkJCQk=';
  await editor.locator('.import-box textarea').fill(
    `[Interface]\nPrivateKey = ${priv}\nAddress = 10.66.0.2/32\nDNS = 10.66.0.1, search.test\n\n[Peer]\nPublicKey = ${pub}\nEndpoint = vpn.example.com:51820\n`,
  );
  await editor.getByRole('button', { name: '解析并填入表单', exact: true }).click();

  // Warning shown and AllowedIPs stays empty rather than silently widening to 0.0.0.0/0, ::/0
  await expect(editor).toContainText('未声明 AllowedIPs');
  await expect(editor.getByLabel('允许网段（AllowedIPs）')).toHaveValue('');
  await expect(editor.getByLabel('DNS 搜索域（可选，仅搜索后缀，不等同于分流）')).toHaveValue('search.test');
  await expect(editor.getByLabel('DNS 分流域名（后缀，每行或逗号分隔）')).toHaveValue('');

  // Trying to save with empty AllowedIPs is blocked before writing to host
  await editor.getByRole('button', { name: '保存端点', exact: true }).click();
  await expect(editor).toBeVisible();
  expect(await page.evaluate(() => (window as any).savedWrites.length)).toBe(0);

  // User explicitly fills narrow CIDR and saves cleanly
  await editor.getByLabel('允许网段（AllowedIPs）').fill('10.66.0.0/24');
  await editor.getByRole('button', { name: '保存端点', exact: true }).click();
  await expect(editor).toHaveCount(0);

  const writes = await page.evaluate(() => (window as any).savedWrites);
  expect(writes.at(-1)?.userEndpoints?.[0]).toMatchObject({
    tag: 'wg-narrow',
    protocol: {
      type: 'wireguard',
      peers: [{ public_key: pub, allowed_ips: ['10.66.0.0/24'] }],
    },
    dns: {
      servers: ['10.66.0.1'],
      search_domains: ['search.test'],
      use_as_default: false,
    },
  });
  expect(writes.at(-1)?.userEndpoints?.[0]?.policy?.dns_domains).toBeUndefined();
});

test('tailscale identity form checks real on-disk state for nonexistent path, persisted identity, and post-reset re-enrollment', async ({page}) => {
  await open(page, '&tailscale=1');

  // 1. New endpoint with nonexistent custom state_path must NOT claim persisted managed identity or offer clearing Auth Key
  await page.getByRole('button', { name: '创建端点', exact: true }).click();
  let editor = page.getByRole('dialog', { name: '创建本地端点' });
  await editor.getByRole('radio', { name: 'Tailscale', exact: true }).click();
  await editor.getByLabel('端点名称（Tag）').fill('ts-fresh');
  await editor.getByLabel('Auth Key').fill('tskey-auth-fresh-1234');
  await editor.locator('details.advanced summary').click();
  await editor.getByLabel('状态文件路径（State Path，一般保持默认）').fill('/nonexistent/custom.json');
  await expect(editor).toContainText('自定义路径尚无身份文件');
  await expect(editor).not.toContainText('已持久化（自动管理）');
  await expect(editor.getByRole('button', { name: '清除已保存密钥' })).toHaveCount(0);

  // Save with default managed path and then simulate an actually enrolled on-disk identity
  await editor.getByLabel('状态文件路径（State Path，一般保持默认）').fill('');
  await editor.getByRole('button', { name: '保存端点', exact: true }).click();
  await expect(editor).toHaveCount(0);

  await page.evaluate(() => {
    window.dispatchEvent(
      new CustomEvent('fixture-tailscale-identity', {
        detail: {
          key: 'ts-fresh',
          exists: true,
          managed: true,
          statePath: '/data/endpoint-state/tailscale/ts-fresh.json',
        },
      }),
    );
  });

  // 2. Re-open existing enrolled endpoint -> shows valid local identity (distinct from online), allows clearing Auth Key, allows reset
  const localCard = page.getByRole('article', { name: '本地端点 ts-fresh', exact: true });
  await localCard.locator('summary').click();
  await localCard.getByRole('button', { name: '编辑端点' }).click();
  editor = page.getByRole('dialog', { name: '编辑本地端点 · ts-fresh' });
  await expect(editor).toContainText('本地身份有效 · 当前离线');
  await expect(editor.getByRole('button', { name: '清除已保存密钥' })).toBeVisible();
  await expect(editor.getByRole('button', { name: '重置身份' })).toBeVisible();

  // 3. Reset identity -> immediately flips to unregistered state and removes clear-key / reset actions
  await editor.getByRole('button', { name: '重置身份' }).click();
  await editor.getByRole('button', { name: '确认清除' }).click();
  await expect(editor).toContainText('尚未注册（首次连接需 Auth Key）');
  await expect(editor.getByRole('button', { name: '清除已保存密钥' })).toHaveCount(0);
  await expect(editor.getByRole('button', { name: '重置身份' })).toHaveCount(0);
  await editor.getByRole('button', { name: '取消', exact: true }).click();
  await expect(editor).toHaveCount(0);

  // 4. Corrupt managed identity file -> blocks clearing Auth Key and offers one-click cleanup
  await page.evaluate(() => {
    window.dispatchEvent(
      new CustomEvent('fixture-tailscale-identity', {
        detail: {
          key: 'ts-fresh',
          status: 'corrupt',
          fileExists: true,
          localIdentityValid: false,
          managed: true,
          statePath: '/data/endpoint-state/tailscale/ts-fresh.json',
          reasonCode: 'missing_fields',
        },
      }),
    );
  });
  await localCard.locator('summary').click();
  await localCard.getByRole('button', { name: '编辑端点' }).click();
  editor = page.getByRole('dialog', { name: '编辑本地端点 · ts-fresh' });
  await expect(editor).toContainText('身份文件已损坏（不可复用）');
  await expect(editor.getByRole('button', { name: '清除已保存密钥' })).toHaveCount(0);
  await expect(editor.getByRole('button', { name: '清除损坏文件' })).toBeVisible();
  await editor.getByRole('button', { name: '清除损坏文件' }).click();
  await editor.getByRole('button', { name: '确认清除' }).click();
  await expect(editor).toContainText('尚未注册（首次连接需 Auth Key）');
  await editor.getByRole('button', { name: '取消', exact: true }).click();
  await expect(editor).toHaveCount(0);

  // 5. Incompatible version (v2) and unreadable file both refuse clearing Auth Key
  await page.evaluate(() => {
    window.dispatchEvent(
      new CustomEvent('fixture-tailscale-identity', {
        detail: {
          key: '/custom/v2-state.json',
          status: 'incompatible_version',
          fileExists: true,
          localIdentityValid: false,
          managed: false,
          statePath: '/custom/v2-state.json',
          formatVersion: 2,
          reasonCode: 'unsupported_version',
        },
      }),
    );
    window.dispatchEvent(
      new CustomEvent('fixture-tailscale-identity', {
        detail: {
          key: '/custom/unreadable.json',
          status: 'unreadable',
          fileExists: true,
          localIdentityValid: false,
          managed: false,
          statePath: '/custom/unreadable.json',
          reasonCode: 'permission_denied',
        },
      }),
    );
    window.dispatchEvent(
      new CustomEvent('fixture-tailscale-identity', {
        detail: {
          key: '/custom/symlink.json',
          status: 'unreadable',
          fileExists: true,
          localIdentityValid: false,
          managed: false,
          statePath: '/custom/symlink.json',
          reasonCode: 'symlink',
        },
      }),
    );
  });
  await localCard.locator('summary').click();
  await localCard.getByRole('button', { name: '编辑端点' }).click();
  editor = page.getByRole('dialog', { name: '编辑本地端点 · ts-fresh' });
  await editor.locator('details.advanced summary').click();
  await editor.getByLabel('状态文件路径（State Path，一般保持默认）').fill('/custom/v2-state.json');
  await expect(editor).toContainText('身份文件版本不兼容（v2）');
  await expect(editor.getByRole('button', { name: '清除已保存密钥' })).toHaveCount(0);
  await editor.getByLabel('状态文件路径（State Path，一般保持默认）').fill('/custom/unreadable.json');
  await expect(editor).toContainText('身份文件无读取权限');
  await expect(editor.getByRole('button', { name: '清除已保存密钥' })).toHaveCount(0);
  await editor.getByLabel('状态文件路径（State Path，一般保持默认）').fill('/custom/symlink.json');
  await expect(editor).toContainText('状态路径不能为符号链接');
  await expect(editor.getByRole('button', { name: '清除已保存密钥' })).toHaveCount(0);
  await editor.getByRole('button', { name: '取消', exact: true }).click();
});

test('tailscale form distinguishes valid local identity that is online vs revoked by control plane', async ({page}) => {
  await open(page, '&tailscale=1');

  // Create local definition matching runtime endpoint tag `ts-office`
  await page.getByRole('button', { name: '创建端点', exact: true }).click();
  let editor = page.getByRole('dialog', { name: '创建本地端点' });
  await editor.getByRole('radio', { name: 'Tailscale', exact: true }).click();
  await editor.getByLabel('端点名称（Tag）').fill('ts-office');
  await editor.getByLabel('Auth Key').fill('tskey-auth-office-1234');
  await editor.getByRole('button', { name: '保存端点', exact: true }).click();
  await expect(editor).toHaveCount(0);

  // Mark local identity valid AND runtime healthy -> shows online & allows clearing Auth Key
  await page.evaluate(() => {
    window.dispatchEvent(
      new CustomEvent('fixture-tailscale-identity', {
        detail: {
          key: 'ts-office',
          status: 'valid_local',
          fileExists: true,
          localIdentityValid: true,
          managed: true,
          statePath: '/data/endpoint-state/tailscale/ts-office.json',
        },
      }),
    );
    window.dispatchEvent(
      new CustomEvent('fixture-endpoint-facts', {
        detail: { tag: 'ts-office', health: 'healthy', error: false },
      }),
    );
  });
  await page.getByRole('button', { name: '刷新端点', exact: true }).click();

  const officeCard = page.getByRole('article', { name: '端点 ts-office', exact: true });
  await menu(officeCard, '编辑本地端点');
  editor = page.getByRole('dialog', { name: '编辑本地端点 · ts-office' });
  await expect(editor).toContainText('本地身份有效 · 当前在线');
  await expect(editor.getByRole('button', { name: '清除已保存密钥' })).toBeVisible();
  await editor.getByRole('button', { name: '取消', exact: true }).click();
  await expect(editor).toHaveCount(0);

  // Simulate control-plane revocation error while local file is still structurally valid
  await page.evaluate(() => {
    window.dispatchEvent(
      new CustomEvent('fixture-endpoint-facts', {
        detail: { tag: 'ts-office', health: 'degraded', error: '401 unauthorized: node key revoked' },
      }),
    );
  });
  await page.getByRole('button', { name: '刷新端点', exact: true }).click();

  await menu(officeCard, '编辑本地端点');
  editor = page.getByRole('dialog', { name: '编辑本地端点 · ts-office' });
  await expect(editor).toContainText('本地身份已失效 · 需重新认证');
  await expect(editor).toContainText('401 unauthorized: node key revoked');
  await expect(editor.getByRole('button', { name: '清除已保存密钥' })).toHaveCount(0);
  await editor.getByRole('button', { name: '取消', exact: true }).click();
});
