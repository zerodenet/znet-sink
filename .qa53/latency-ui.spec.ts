import {expect,test} from '@playwright/test';
test('measure desktop configuration refresh rendering with a synthetic completed command', async ({page}) => {
 await page.goto('/?panel=profiles&mode=unified-mixed');
 const card=page.getByRole('article',{name:'配置 待同步来源',exact:true});
 await card.getByRole('button',{name:'更新配置'}).click();
 await expect(card.getByRole('button',{name:'启用配置'})).toBeEnabled();
 const button=card.getByRole('button',{name:'更新配置'});
 for(let i=0;i<6;i++){
 const result=await button.evaluate(async (el:HTMLButtonElement) => {
   const t=performance.now();
   const command=new Promise<number>(resolve=>window.addEventListener('fixture-card-command',()=>resolve(performance.now()),{once:true}));
   el.click(); const reply=await command;
   await new Promise<void>(resolve=>requestAnimationFrame(()=>resolve()));
   if(el.disabled) throw Error('UI still busy at paint');
   return [reply-t,performance.now()-reply];
 });
 console.log('UI_BENCH',i,...result);
 }
});
