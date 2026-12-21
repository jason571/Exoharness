const fs=require("fs"),assert=require("node:assert/strict"),http=require('http');
// Run only against a disposable local service. This test changes its active provider.
const {chromium}=require(process.env.PLAYWRIGHT_CORE || "playwright-core");
assert(process.env.EMBEDDING_TEST_CREDENTIALS && process.env.EMBEDDING_TEST_PORT);
assert(/^\d+$/.test(process.env.EMBEDDING_TEST_PORT));
(async()=>{
const browser=await chromium.launch({headless:true,executablePath:process.env.CHROME_PATH});
let calls=0;
const mock=http.createServer((req,res)=>{let buf='';req.on('data',b=>buf+=b);req.on('end',()=>{
const b=JSON.parse(buf);calls++;assert.equal(req.url,'/v1/embeddings');assert.equal(req.headers.authorization,'Bearer test-embedding-spec');
res.writeHead(200,{'Content-Type':'application/json'});res.end(JSON.stringify({data:b.input.map((_,index)=>({index,embedding:Array(b.model==='invalid'?512:1024).fill(1.0)}))}))
})});
await new Promise(resolve=>mock.listen(0,'127.0.0.1',resolve));
const p=await browser.newPage({viewport:{width:1320,height:900}});
p.setDefaultTimeout(12000);
const base='http://127.0.0.1:'+process.env.EMBEDDING_TEST_PORT,errors=[];
p.on("pageerror",e=>errors.push(String(e)));
try{
await p.goto(base+'/exoharness-login');await p.fill('#login-password',JSON.parse(fs.readFileSync(process.env.EMBEDDING_TEST_CREDENTIALS))[0].token);await p.click('#login-submit');await p.waitForURL('**/overview');
await p.evaluate(()=>localStorage.setItem('exoharness.management.theme','light'));
await p.goto(base+'/models');
const ready=async()=>await p.waitForSelector('#embedding-fields:enabled',{state:'attached'});
const check=async()=>assert(await p.evaluate(()=>document.documentElement.scrollWidth<=innerWidth+1));
const save=async(selector='#embedding-form button[type=submit]')=>{
const reply=p.waitForResponse(r=>r.url().includes('embedding-configuration')&&r.request().method()!=='GET');
await p.click(selector);const result=await reply;await ready();const data=await result.json();
assert(!JSON.stringify(data).includes('test-embedding-spec'));return [result.status(),data]};
await ready();await p.click('#embedding-panel summary');await check();

await p.selectOption('#embedding-device','gpu');assert(await p.isVisible('#embedding-gpu'));
assert.equal((await save())[0],200);await p.reload();await ready();assert.equal(await p.inputValue('#embedding-device'),'gpu');
if(!await p.isVisible('#embedding-mode'))await p.click('#embedding-panel summary');
await p.selectOption('#embedding-mode','api');assert(!await p.isVisible('#embedding-gpu'));assert(!await p.isVisible('#embedding-directory'));
await p.fill('#embedding-endpoint','http://127.0.0.1:'+mock.address().port+'/v1/embeddings');await p.fill('#embedding-model','invalid');await p.fill('#embedding-key','test-embedding-spec');
assert.equal((await save())[0],422);assert((await p.textContent('#embedding-current')).includes("GPU"));
await p.fill('#embedding-model','valid');assert.equal((await save('#embedding-test'))[0],200);assert((await p.textContent('#embedding-current')).includes("GPU"));
assert.equal((await save())[0],200);assert.equal(await p.inputValue('#embedding-key'),'');
await p.evaluate(()=>{localStorage.setItem('exoharness.management.theme','dark');localStorage.setItem('exoharness.ui-language','en')});
await p.setViewportSize({width:390,height:850});await p.reload();await ready();
if(!await p.isVisible('#embedding-mode'))await p.click('#embedding-panel summary');
assert.equal(await p.inputValue('#embedding-mode'),'api');assert(await p.isVisible('#embedding-clear'));
await p.locator('#embedding-panel').scrollIntoViewIfNeeded();console.log('width',await p.evaluate(()=>[innerWidth,document.documentElement.scrollWidth,document.querySelector('#embedding-panel').getBoundingClientRect().right]));
assert.equal((await save('#embedding-test'))[0],200);
await p.selectOption('#embedding-mode','local');await p.selectOption('#embedding-device','cpu');assert.equal((await save())[0],200);assert.equal(calls,4);
await p.reload();await ready();
if(!await p.isVisible('#embedding-mode'))await p.click('#embedding-panel summary');
assert.equal(await p.inputValue('#embedding-mode'),'local');
await p.selectOption('#embedding-mode','api');
assert.equal(await p.inputValue('#embedding-endpoint'),'http://127.0.0.1:'+mock.address().port+'/v1/embeddings');
assert.equal(await p.inputValue('#embedding-model'),'valid');
assert.equal(await p.inputValue('#embedding-key'),'');
assert(await p.isVisible('#embedding-clear'));
assert.equal((await save('#embedding-test'))[0],200);
assert.equal((await save())[0],200);
assert.equal(calls,6);
await p.selectOption('#embedding-mode','local');
assert.equal((await save())[0],200);
assert.equal(errors.length,0);await check();
console.log("PASS: GPU reload, 512 rejection, API save, CPU reload, authenticated API reuse without re-entry, final CPU, desktop and mobile")
} catch(e){console.error(String(e).slice(0,370),errors.slice(0,2));process.exitCode=1}finally{await browser.close();mock.close()}
})()
