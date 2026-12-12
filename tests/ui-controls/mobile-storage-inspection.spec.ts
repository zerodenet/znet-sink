import { test, expect, type Page } from '@playwright/test';
// Simulated host metadata only; these tests do not verify a real process/VPN.
test.use({viewport:{width:320,height:800}});
const panel=(page:Page)=>page.getByRole('region',{name:'连接记录检查',exact:true});
const state=(page:Page)=>page.evaluate(()=>(window as any).storageInspectionFixture.calls);
async function click(page:Page){await panel(page).getByRole('button',{name:'检查本地记录',exact:true}).click();}
async function open(page:Page){await page.goto('/?panel=packet-pagination&fixture=packet-recovery');await expect(panel(page)).toBeVisible();await expect(page.getByLabel('Packet 分页范围')).toContainText('偏移 0');}

test('packet: no automatic inspection; explicit metadata read stays bounded and grants no runtime success',async({page})=>{
  await open(page);expect(await state(page)).toEqual([]);
  const button=panel(page).getByRole('button',{name:'检查本地记录',exact:true});expect((await button.boundingBox())!.height).toBeGreaterThanOrEqual(28);
  await click(page);await expect(panel(page).getByLabel('本地存储检查结果')).toBeVisible();expect(await state(page)).toEqual(['packet']);
  await expect(panel(page)).toContainText('不代表原会话已经结束');await expect(panel(page)).not.toContainText('HOST_SECRET_CANARY');
  await expect(page.getByLabel('Packet 关闭提交次数')).toHaveText('0');
  expect(await panel(page).evaluate(p=>p.scrollWidth<=p.clientWidth)).toBe(true);expect(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth)).toBe(true);
});
test('packet: absent storage, blocked storage and read failure are distinct; failure cannot erase evidence',async({page})=>{
  await open(page);await page.evaluate(()=>(window as any).storageInspectionFixture.mode='absent');await click(page);await expect(panel(page)).toContainText('尚无');await expect(panel(page).getByRole('alert')).toHaveCount(0);
  await page.evaluate(()=>(window as any).storageInspectionFixture.mode='blocked');await click(page);await expect(panel(page)).toContainText('系统拒绝');
  await page.evaluate(()=>(window as any).storageInspectionFixture.fail=true);await click(page);await expect(panel(page).getByRole('alert')).toContainText('屏障保留');await expect(panel(page)).toContainText('历史检查结果');await expect(panel(page)).toContainText('系统拒绝');await expect(page.locator('body')).not.toContainText('HOST_SECRET_CANARY');
});
test('packet: changing client generation rejects a held old check; only another explicit click reads again',async({page})=>{
  await open(page);await page.evaluate(()=>(window as any).storageInspectionFixture.hold=true);await click(page);await expect(panel(page)).toContainText('正在只读检查');await expect(panel(page).getByRole('button')).toBeDisabled();
  await page.evaluate(()=>window.dispatchEvent(new CustomEvent('client-core:updated',{detail:{revision:2,scopeGeneration:3,scope:{profileId:'replacement',configRevision:2,coreInstanceId:2},sourceStatus:'ready',activeProbeJobs:[]}})));
  await page.evaluate(()=>(window as any).storageInspectionFixture.release());await expect(panel(page).getByRole('button')).toBeEnabled();await expect(panel(page).getByLabel('本地存储检查结果')).toHaveCount(0);expect(await state(page)).toEqual(['packet']);
  await page.evaluate(()=>(window as any).storageInspectionFixture.hold=false);await click(page);await expect(panel(page).getByLabel('本地存储检查结果')).toBeVisible();expect(await state(page)).toEqual(['packet','packet']);
});
test('Packet inspection failure neither reconciles nor clears the original durable close barrier',async({page})=>{
  await open(page);const first=page.locator('.packet-panel article').filter({has:page.getByText('packet:0',{exact:true})}).first();await first.getByRole('button',{name:'关闭会话',exact:true}).click();await page.getByRole('dialog').getByRole('button',{name:'确认关闭',exact:true}).click();await expect(page.getByLabel('原 Packet 关闭屏障')).toContainText('close-operation-1');
  const before=await page.getByLabel('Packet 详情目标').textContent();await page.evaluate(()=>(window as any).storageInspectionFixture.fail=true);await click(page);await expect(panel(page).getByRole('alert')).toBeVisible();await expect(page.getByLabel('原 Packet 关闭屏障')).toContainText('close-operation-1');await expect(page.getByLabel('Packet 关闭提交次数')).toHaveText('1');expect(await page.getByLabel('Packet 详情目标').textContent()).toEqual(before);
});
