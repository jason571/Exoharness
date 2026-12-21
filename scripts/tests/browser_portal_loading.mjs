import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {readFile,writeFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {browser,until} from './support/browser.mjs';

const root=resolve(import.meta.dirname,'../..');
const profile={id:'test',display_name:'Demo',avatar_text:'D',revision:1};
const requests=[],writes=[];
const archivedLink='session-'+'a'.repeat(32);
const foreignLink='session-'+'b'.repeat(32);
const routes={
  '/v1/account/assistants':{current_id:profile.id,assistants:[profile]},
  '/v1/auth/status':{registration_available:true},
  '/v1/auth/session':{account:{username:'fixture',display_name:'Test',email:'test@example.org'}},
  '/v1/agent-profile':profile, '/v1/application-info':{version:'0.2.0'},
  '/v1/chat/configuration':{model_display_name:'Test'},
  '/v1/speech-input/configuration':{available:false},
  '/v1/sessions':Array.from({length:88},(_,i)=>({id:'session-'+i,title:'Test '+i,created_at:1,
    updated_at:Date.now(),pinned:false,turn_count:1,agent_profile:profile,latest_run_status:'succeeded'}))
};
const server=createServer(async(req,res)=>{
  const path=new URL(req.url,'http://localhost').pathname;
  requests.push(path);
  if(req.method!=='GET')writes.push(path);
  try {
    if (['/login','/register','/chat','/settings'].includes(path)) {
      res.setHeader('content-type','text/html');
      return res.end(await readFile(resolve(root,'web/portal-'+path.slice(1)+'.html')));
    }
    if (path.startsWith('/assets/')) {
      const name=path.slice(8);
      assert.match(name,/^[\w.-]+$/);
      const image=name.endsWith('.jpg');
      res.setHeader('content-type',image?'image/jpeg':name.endsWith('.svg')?'image/svg+xml':name.endsWith('.js')?'text/javascript':'text/css');
      return res.end(await readFile(resolve(root,image?'web-console/src/pets':'web',image?name.replace('.jpg','.png'):name)));
    }
    res.setHeader('content-type','application/json');
    if(path==='/v1/sessions/'+archivedLink) {
      assert.ok(new URL(req.url,origin).searchParams.has('turn_limit'));
      return res.end(JSON.stringify({id:archivedLink,title:'Older conversation',agent_profile:profile,
        notices:[],turns:[{id:'older-turn',ordinal:1,prompt:'older question',answer:'older answer',attachments:[],run_status:'succeeded'}]}));
    }
    if(path.startsWith('/v1/sessions/'+foreignLink))return res.writeHead(404).end('{}');
    res.end(JSON.stringify(routes[path]??{}));
  }catch {res.writeHead(404).end();}
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
const origin='http://127.0.0.1:'+server.address().port;
const {send,evaluate,errors,close}=await browser();
const pictures=()=>requests.filter(p=>p.endsWith('.jpg'));
const frame="document.querySelector('#portal-settings-frame').contentDocument";
async function checkPortalDesign() {
  const size = (width,height) => send('Emulation.setDeviceMetricsOverride',{width,height,deviceScaleFactor:1,mobile:width<900});
  async function open(path,condition) {
    await send('Page.navigate',{url:origin+path});
    await until(()=>evaluate("location.pathname==='"+path+"' && document.readyState==='complete' && "+condition),path);
    assert.equal(await evaluate("document.documentElement.scrollWidth<=innerWidth"),true,path);
  }
  async function capture(name) {
    await evaluate("Promise.all(document.getAnimations().filter(a=>a instanceof CSSTransition).map(a=>a.finished.catch(()=>{})))");
    if (!process.env.EXOHARNESS_CAPTURE) return;
    const {width,height}=await evaluate('({width:innerWidth,height:innerHeight})');
    const {data}=await send('Page.captureScreenshot',{format:'png',clip:{x:0,y:0,width,height,scale:Math.min(1,980/width)}});
    await writeFile(resolve(process.env.EXOHARNESS_CAPTURE,name+'.png'),Buffer.from(data,'base64'));
  }
  await size(1340,820);
  await open('/login',"document.querySelector('.portal-orbit')?.naturalWidth>0");
  await capture('login');
  await evaluate("document.querySelector('.password-visibility').click()");
  assert.equal(await evaluate("document.querySelector('#portal-login-password').type"),'text');
  await size(390,844);
  await capture('login-phone');
  assert.equal(await evaluate("Math.abs(document.querySelector('#portal-login-password').getBoundingClientRect().y+24-document.querySelector('.password-visibility').getBoundingClientRect().y-16)<2"),true);
  await open('/register',"!!document.querySelector('#portal-register-form')");
  await capture('register');
  await size(1340,820);
  await open('/chat',"document.querySelector('#session-list')?.textContent.includes('Test 87')");
  await capture('chat');
  const visible = "!!document.querySelector('.portal-starters button')?.offsetWidth";
  assert.equal(await evaluate(visible),true);
  await evaluate("document.querySelector('[data-example=slides]').click()");
  assert.match(await evaluate("document.activeElement.value"),/PPT/);
  assert.equal(await evaluate(visible),false);
  await evaluate("document.querySelector('[data-example=music]').click()");
  assert.match(await evaluate("document.querySelector('#chat-prompt').value"),/PPT/);
  await evaluate("const box=document.querySelector('#chat-prompt'); box.value=''; box.dispatchEvent(new Event('input')); ExoTheme.apply('light')");
  await capture('chat-light');
  assert.equal(await evaluate("getComputedStyle(document.querySelector('.portal-brand-mark')).backgroundImage.includes('gradient')"),true);
  assert.equal(await evaluate("getComputedStyle(document.querySelector('#chat-send')).backgroundImage.includes('gradient')"),true);
  await size(390,844);
  await capture('chat-phone');
  await evaluate("const language=document.querySelector('.ui-language-switch select');language.value='en';language.dispatchEvent(new Event('change'))");
  await until(()=>evaluate("document.querySelector('[data-example=poster]').textContent.includes('poster')"),'English starters');
  await size(320,568);
  await capture('chat-small');
  assert.equal(await evaluate("document.querySelector('.portal-starters').getBoundingClientRect().bottom<=document.querySelector('.chat-pet').getBoundingClientRect().top"),true);
  assert.equal(await evaluate("document.querySelector('.portal-chat-header').scrollWidth<=innerWidth"),true);
  assert.equal(await evaluate("document.querySelector('.portal-session-group').textContent"),'Last 3 days');
  await evaluate("document.querySelector('[data-example=poster]').click()");
  assert.match(await evaluate("document.activeElement.value"),/poster/);
  assert.deepEqual(writes,[]);
  await size(812,375);
  await capture('chat-landscape');
  assert.equal(await evaluate("document.querySelector('.ui-language-switch').getBoundingClientRect().right<=innerWidth"),true);
  assert.equal(await evaluate("document.querySelector('#chat-form').getBoundingClientRect().bottom<=document.querySelector('.chat-pet').getBoundingClientRect().top"),true);
  await evaluate('ExoTheme.apply("light")');
  await size(1340,820);
  await open('/login',"document.querySelector('.portal-orbit')?.naturalWidth>0");
  await capture('login-light');
  assert.equal(await evaluate("getComputedStyle(document.querySelector('#portal-login-submit')).backgroundImage.includes('gradient')"),true);
  await evaluate("localStorage.removeItem('exoharness.ui-language');localStorage.removeItem('exoharness.portal.theme')");
  await size(1340,820);
  await open('/settings',"!!document.querySelector('.chat-pet-card')");
  await capture('settings');
  assert.equal(await evaluate("document.querySelector('#settings-error').classList.contains('hidden')"),true);
  requests.length=0;
}
try {
  await checkPortalDesign();
  await send('Page.navigate',{url:origin+'/chat'});
  await until(()=>evaluate("document.querySelector('#session-list')?.textContent.includes('Test 87') && !!document.querySelector('.chat-pet-sprite')?.style.backgroundImage"),'chat with 88 sessions');
  assert.deepEqual(pictures(),[]);
  await evaluate(`document.querySelector('#portal-account-toggle').click();document.querySelector('a[href="/settings#password"]').click()`);
  await until(()=>evaluate(frame+".querySelector('[data-settings-panel=password]')?.hidden === false"),'password panel');
  assert.deepEqual(pictures(),[]);
  await evaluate(`document.querySelector('a[href="/settings"]').click()`);
  await until(()=>evaluate(frame+".querySelectorAll('.chat-pet-card').length===12"),'settings gallery');
  assert.deepEqual(await evaluate(`[...${frame}.querySelectorAll('.portal-contacts a')].map(a=>a.href)`),
    ['mailto:a_flyang@126.com','https://www.flyang.art/','https://github.com/jason571/Exoharness']);
  assert.equal(await evaluate(frame+".querySelector('.portal-contacts dd:nth-of-type(2)').textContent"),'a_flyang');
  await evaluate(frame+".querySelector('[data-kind=mint]').scrollIntoView()");
  await until(()=>evaluate("!!"+frame+".querySelector('.chat-pet-card[data-kind=mint] span')?.style.backgroundImage"),'visible gallery portrait');
  assert.ok(pictures().every(p=>p.endsWith('-poses.jpg')));
  await evaluate(frame+".querySelector('.chat-pet-card[data-kind=mint]').click();"+frame+".querySelector('a[href=\"/chat\"]').click()");
  await until(()=>evaluate("document.querySelector('#chat-pet')?.dataset.kind==='mint' && !!document.querySelector('.chat-pet-sprite')?.style.backgroundImage"),'selected companion rendered');
  requests.length=0;
  await send('Page.reload');
  await until(()=>pictures().length>=3,'selected companion images');
  assert.deepEqual(pictures().sort(),['/assets/girl-mint-gen.jpg','/assets/girl-mint-poses.jpg','/assets/girl-mint.jpg']);
  await evaluate("localStorage.setItem('exoharness.ui-language','en');localStorage.setItem('exoharness.portal.theme','light')");
  await send('Emulation.setDeviceMetricsOverride',{width:390,height:844,deviceScaleFactor:1,mobile:true});
  await send('Page.navigate',{url:origin+'/settings'});
  await until(()=>evaluate("document.querySelector('.portal-contacts')?.textContent.includes('WeChat ID')"),'English settings');
  assert.equal(await evaluate("document.documentElement.scrollWidth<=innerWidth"),true);
  assert.equal(await evaluate("document.documentElement.dataset.portalTheme"),'light');
  routes['/v1/sessions']=Array.from({length:200},(_,i)=>({...routes['/v1/sessions'][0],id:'session-'+i}));
  await send('Page.navigate',{url:origin+'/chat?session='+archivedLink});
  await until(()=>evaluate("document.querySelector('#chat-messages')?.textContent.includes('older answer')"),'deep link outside the session list');
  assert.equal(await evaluate("localStorage.getItem('exoharness.session')"),archivedLink);
  assert.equal(requests.filter(p=>p==='/v1/sessions/'+archivedLink).length,1);
  await send('Page.navigate',{url:origin+'/chat?session='+foreignLink});
  await until(()=>evaluate("location.pathname==='/chat' && !location.search && !localStorage.getItem('exoharness.session')"),'missing session link cleared');
  assert.deepEqual(errors,[]);
  console.log('PASS portal chat, embedded settings, on-demand gallery, selection/reload, contact links, mobile layout and English');
} finally {
  await close(); server.close();
}
