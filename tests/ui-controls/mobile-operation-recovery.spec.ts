import { test, expect, type Page } from '@playwright/test';
// These fixtures reconstruct host facts and UI, not a real process or native VPN.
test.use({ viewport: { width: 320, height: 800 } });

const packetURL='/?panel=packet-pagination&fixture=packet-recovery';
async function packet(page: Page) { await page.goto(packetURL);await expect(page.getByLabel('Packet 分页范围')).toContainText('偏移 0'); }
const control=(page: Page,name:string)=>page.evaluate(name=>(window as any).packetFixture[name](),name);
const first=(page: Page)=>page.locator('.packet-panel article').filter({has:page.getByText('packet:0',{exact:true})}).first();
async function closeFirst(page: Page) { await first(page).getByRole('button',{name:'关闭会话',exact:true}).click();await page.getByRole('dialog').getByRole('button',{name:'确认关闭',exact:true}).click();await expect(page.getByLabel('Packet 关闭提交次数')).toHaveText('1'); }
async function rebuildPacket(page: Page) { await control(page,'prepareHostRebuild');await page.reload();await expect(page.getByLabel('Packet 分页范围')).toContainText('偏移 0'); }
test('host reconstruction retains original Packet operation and only explicit readonly ended receipt clears its durable barrier',async({page})=>{
  await packet(page);await closeFirst(page);await rebuildPacket(page);
  const barrier=page.getByLabel('原 Packet 关闭屏障');await expect(barrier).toContainText('close-operation-1');await expect(barrier).toContainText('从宿主持久记录恢复');await expect(page.getByLabel('Packet 关闭提交次数')).toHaveText('1');
  await expect(first(page).getByRole('button',{name:'关闭会话',exact:true})).toBeDisabled();await expect(page.getByText('这是原操作元资料，不代表会话已关闭，不会自动重放。',{exact:false})).toBeVisible();
  await barrier.getByRole('button',{name:'只读核对原会话',exact:true}).click();await expect(barrier).toBeVisible();await expect(page.getByLabel('Packet 详情目标')).toContainText('"hostSessionId":"host-session-reconstructed"');await expect(page.getByLabel('Packet 详情目标')).toContainText('"closeOperationId":"close-operation-1"');
  await control(page,'endOriginal');await barrier.getByRole('button',{name:'只读核对原会话',exact:true}).click();await expect(barrier).toHaveCount(0);await expect(page.getByLabel('Packet 关闭提交次数')).toHaveText('1');
  expect(await page.locator('.packet-panel').evaluate(p=>p.scrollWidth<=p.clientWidth)).toBe(true);
});
test('restored Packet metadata from a retired core is explicit history and never controls a same-name replacement',async({page})=>{
  await packet(page);await closeFirst(page);await control(page,'changeCore');await rebuildPacket(page);const barrier=page.getByLabel('原 Packet 关闭屏障');await expect(barrier).toContainText('仅作历史');await expect(barrier.getByRole('button',{name:'只读核对原会话',exact:true})).toBeDisabled();await expect(page.getByLabel('Packet 关闭提交次数')).toHaveText('1');
});
test('Packet storage failure stays visible and prevents false ended delivery or repeated close after host reconstruction',async({page})=>{
  await packet(page);await closeFirst(page);await control(page,'blockStorage');await rebuildPacket(page);await expect(page.getByRole('alert').filter({hasText:'关闭账本写入失败'})).toBeVisible();await expect(first(page).getByRole('button',{name:'关闭会话',exact:true})).toBeDisabled();
  await control(page,'endOriginal');await page.getByLabel('原 Packet 关闭屏障').getByRole('button',{name:'只读核对原会话',exact:true}).click();await expect(page.getByLabel('原 Packet 关闭屏障')).toContainText('close-operation-1');await expect(page.getByText('原物理会话已确认结束',{exact:true})).toHaveCount(0);await expect(page.getByLabel('Packet 关闭提交次数')).toHaveText('1');
});
test('a new host with the same numeric generation cannot receive an old confirmation; fresh first-page discovery is explicit',async({page})=>{
  await packet(page);await first(page).getByRole('button',{name:'关闭会话',exact:true}).click();await control(page,'replaceHost');await page.getByRole('dialog').getByRole('button',{name:'确认关闭',exact:true}).click();
  await expect(page.getByLabel('Packet 关闭提交次数')).toHaveText('0');await page.getByRole('button',{name:'返回第一页重新检查',exact:true}).click();await expect(page.getByLabel('Packet 分页范围')).toContainText('偏移 0');await closeFirst(page);await expect(page.getByLabel('Packet 原始关闭目标')).toContainText('"hostSessionId":"different-live-host"');
});
