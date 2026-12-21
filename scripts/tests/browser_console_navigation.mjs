// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.
import assert from 'node:assert/strict';
import {createServer} from 'node:http';
import {readFile} from 'node:fs/promises';
import {resolve} from 'node:path';
import {browser, until} from './support/browser.mjs';

const root = resolve(import.meta.dirname, '../../web');
const pages = new Map([['/', 'overview.html'], ['/users', 'users.html'], ['/exoharness-login', 'login.html']]);
const searches = [];
let releaseFirst;
const first = new Promise(resolve => { releaseFirst = resolve; });
const server = createServer(async (req, res) => {
  const url = new URL(req.url, 'http://localhost');
  const json = (data, status=200) => res.writeHead(status, {'content-type':'application/json'}).end(JSON.stringify(data));
  if (url.pathname === '/v1/auth/session') return json({role:'admin',authentication_enabled:true});
  if (url.pathname === '/v1/auth/login') return json({error:{message:'Invalid credentials'}},403);
  if (url.pathname === '/v1/management/users') {
    searches.push(url.searchParams.get('search'));
    if (searches.length === 1) {
      await first;
      return json({error:{message:'Outdated response'}},503);
    }
    if (searches.at(-1) === 'failure') return json({error:{message:'<b>Unavailable</b>'}},503);
    return json({users:[]});
  }
  if (url.pathname.startsWith('/v1/')) return json({},503);
  const name = pages.get(url.pathname) || url.pathname.match(/^\/assets\/([a-z0-9-]+\.(css|js))$/)?.[1];
  if (!name) return res.writeHead(404).end();
  const type = name.endsWith('.js')?'text/javascript':name.endsWith('.css')?'text/css':'text/html;charset=utf-8';
  try { res.writeHead(200, {'content-type':type}).end(await readFile(resolve(root,name))); }
  catch { res.end(); }
});
const chrome = await browser();
await new Promise(resolve => server.listen(0,'127.0.0.1',resolve));
const base = 'http://127.0.0.1:' + server.address().port;
const visit = path => chrome.send('Page.navigate',{url:base+path});
const check = (expression, label) => until(()=>chrome.evaluate(expression).catch(()=>false),label);
const key = (key, code, windowsVirtualKeyCode, modifiers=0) =>
  chrome.send('Input.dispatchKeyEvent',{type:'keyDown',key,code,windowsVirtualKeyCode,modifiers});
const type = (selector, value) => chrome.evaluate(`{
  const field=document.querySelector('${selector}');
  field.value='${value}';
  field.dispatchEvent(new Event("input",{bubbles:true}));
}`);
try {
  await visit('/exoharness-login');
  await check('!!document.querySelector("#password-toggle") && document.readyState==="complete"','login');
  await type('#login-password','fixture-value');
  await chrome.evaluate('document.querySelector("#password-toggle").click()');
  assert.equal(await chrome.evaluate('document.querySelector("#login-password").type'), 'text');
  await chrome.evaluate('document.querySelector("#login-form").requestSubmit()');
  await check('document.querySelector("#login-error").innerText==="Invalid credentials"','login rejection');
  assert.ok(await chrome.evaluate('document.querySelector("#login-password").type==="password" && document.querySelector("#login-password").value==="fixture-value" && !document.querySelector("#login-submit").disabled'));
  await visit('/');
  await check('document.querySelector(".main-nav [aria-current]")?.pathname==="/overview"','root navigation');
  await key('k','KeyK',75,2);
  await check('document.querySelector(".page-finder").open && document.activeElement.matches(".page-finder input")','search shortcut');
  await type('.page-finder input','nomatches');
  assert.ok(await chrome.evaluate('!document.querySelector(".page-finder p").hidden'));
  await type('.page-finder input','trace');
  await key('ArrowDown','ArrowDown',40);
  assert.equal(await chrome.evaluate('document.activeElement.pathname'),'/trace');
  await key('Escape','Escape',27);
  await check('!document.querySelector(".page-finder").open','escape');
  await chrome.evaluate('document.querySelector(".page-search").click()');
  await type('.page-finder input','用户管理');
  await key('Enter','Enter',13);
  await until(()=>searches.length===1,'user search opened');
  await type('#users-search','latest');
  await chrome.evaluate('document.querySelector("#users-filter").requestSubmit()');
  releaseFirst();
  await check('document.querySelector("#users-status").innerText.includes("latest") && document.querySelector("#users-error").hidden','latest filter');
  assert.deepEqual(searches,[null,'latest']);
  await type('#users-search','failure');
  await check('document.querySelector("#users-error").innerText==="<b>Unavailable</b>"','safe nested error');
  assert.equal(await chrome.evaluate('document.querySelector("#users-error").childElementCount'),0);
  assert.deepEqual(chrome.errors,[]);
  console.log('PASS: password masking, failed login, root, Ctrl+K, keyboard search, stale responses, safe errors.');
} finally {
  releaseFirst();
  await chrome.close();
  await new Promise(resolve=>server.close(resolve));
}
