// SPDX-License-Identifier: AGPL-3.0-only
// Run against a disposable service only. The test changes analysis settings.
import { browser, until } from "./support/browser.mjs";
import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
const base = process.env.EXOHARNESS_TEST_MANAGEMENT_ORIGIN;
const root = process.env.EXOHARNESS_TEST_DATA;
assert.match(base, /^http:\/\/127\.0\.0\.1:\d+$/);
assert.ok(root && process.env.EXOHARNESS_DISPOSABLE_TEST === "1");
const creds = JSON.parse(await readFile(root + "/credentials.json", "utf8"));
const key = creds.find((u) => u.id === "admin").token;
const c = await browser();
const { evaluate: E, send } = c;
const wait = (q, label) => until(() => E("Boolean(" + q + ")").catch(() => false), label);
const click = (selector) => E("document.querySelector(" + JSON.stringify(selector) + ").click()");
async function checkSwitch() {
  const colors = await E(`['analysis','learning'].map(id=>{
    const el=document.getElementById(id);
    return [getComputedStyle(el).backgroundColor, getComputedStyle(el,'::before').backgroundColor]
  })`);
  assert.notEqual(colors[0][0], colors[1][0], "checked and unchecked tracks should differ");
  for (const [track, knob] of colors) assert.notEqual(track, knob, "thumb must be visible");
}
const capture = async (name) => {
  if (process.env.EXOHARNESS_CAPTURE)
    await writeFile(
      root + "/" + name + ".png",
      Buffer.from((await send("Page.captureScreenshot")).data, "base64"),
    );
};
try {
  await send("Emulation.setDeviceMetricsOverride", {
    width: 1440,
    height: 980,
    deviceScaleFactor: 1,
    mobile: false,
  });
  await send("Page.navigate", { url: base + "/login" });
  await wait("!!document.querySelector('#login-password')", "login");
  await E(
    "document.querySelector('#login-password').value=" +
      JSON.stringify(key) +
      ";document.querySelector('#login-form').requestSubmit()",
  );
  await wait("location.pathname==='/overview'&&document.body?.dataset.authRole==='admin'", "admin");
  await E(
    "localStorage.setItem('exoharness.management.theme','light');localStorage.setItem('exoharness.ui-language','zh-CN')",
  );
  await click('.main-nav [href="/evolution"]');
  await wait(
    "location.pathname==='/evolution' && document.querySelectorAll('#metrics .tile').length===4",
    "dashboard",
  );
  await capture("overview");
  await click("#configure");
  await wait(
    "document.querySelector('#assistant')?.options.length>1 && document.querySelector('#accounts input')",
    "profile and user",
  );
  await E(
    "let a=document.querySelector('#assistant');a.selectedIndex=1;a.dispatchEvent(new Event('input',{bubbles:true}));",
  );
  await E(
    "for(const q of ['#accounts input','#analysis']){const x=document.querySelector(q); if(!x.checked)x.click()}",
  );
  await E(
    "let h=document.querySelector('#hour');h.value='23';document.querySelector('#config').requestSubmit()",
  );
  await wait("document.querySelector('#notice').textContent==='配置已保存'", "save");
  await capture("settings");
  await checkSwitch();
  await send("Page.reload");
  await wait(
    "!!document.querySelector('#selected .chip') && document.querySelector('#analysis').checked",
    "saved after reload",
  );
  assert.equal(await E("document.querySelector('#hour').value"), "23");
  assert.equal(await E("document.querySelector('#learning').disabled"), false);
  await click("#learning");
  assert.equal(await E("document.querySelector('#publish').disabled"), true);
  assert.equal(await E("document.querySelector('#prerequisite').textContent.includes('等待审核任务')"), true);
  await E("document.querySelector('#config').requestSubmit()");
  await wait("!document.querySelector('#dirty').textContent && document.querySelector('#notice').textContent==='配置已保存'", "waiting saved");
  await send("Page.reload");
  await wait("document.querySelector('#learning')?.checked && document.querySelector('#automation').textContent.includes('等待审核任务')", "waiting after reload");
  assert.equal(await E("document.querySelector('#job').value"), "");
  assert.equal(await E("document.querySelector('#publish').disabled"), true);
  await click("#learning");
  await E("document.querySelector('#config').requestSubmit()");
  await wait("!document.querySelector('#dirty').textContent && document.querySelector('#notice').textContent==='配置已保存'", "learning off");
  assert.equal(
    await E(
      "fetch('/v1/management/evolution',{method:'PUT',headers:{'Content-Type':'application/json'},body:'{}'}).then(r=>r.status)",
    ),
    403,
  );
  await click('[href="#issues"]');
  await click("#analyze");
  await wait("document.querySelector('#notice').textContent==='操作已完成'", "analysis");
  await click('.tabs a[href="#samples"]');
  await wait(
    "!document.querySelector('#sample-list').hidden && document.querySelector('#sample-rows').innerText.length>0",
    "sample tab",
  );
  if (process.env.EXOHARNESS_SAMPLE_FIXTURE === "1") {
    const filter = async (value) =>
      E(
        "document.querySelector('#sample-filter').value=" +
          JSON.stringify(value) +
          ";document.querySelector('#sample-filter').dispatchEvent(new Event('change'))",
      );
    await filter("all");
    await wait("document.querySelectorAll('#sample-rows .row').length===10", "first page");
    await click("#sample-next");
    await wait("document.querySelectorAll('#sample-rows .row').length===2", "second page");
    await filter("dislike");
    await wait(
      "document.querySelector('#sample-page').innerText==='1' && document.querySelector('#sample-rows button')",
      "filter",
    );
    await click("#sample-rows button");
    await wait("document.querySelectorAll('#sample-content .excerpt').length===4", "preceding turns");
    assert.equal(
      await E("document.querySelector('#sample-content').innerText.includes('example@example.org')"),
      false,
    );
    await capture("review");
    await click("#sample-content summary");
    assert.equal(await E("document.querySelector('#sample-content details').open"), true);
    await click("#sample-content .actions .primary");
    await wait("document.querySelector('#sample-content').innerText.includes('已选样本')", "selected");
    await click("#sample-content .actions button:last-child");
    await wait("!document.querySelector('#sample-list').hidden", "ignored");
    await filter("ignored");
    await wait("document.querySelector('#sample-rows button')", "ignored list");
    await click("#sample-rows button");
    await wait("document.querySelector('#sample-content .actions button')", "undo");
    await click("#sample-content .actions button");
    await wait("document.querySelector('#sample-rows .empty')?.innerText.includes('暂无样本')", "restored");
    await filter("like");
    await wait("document.querySelectorAll('#sample-rows .row').length===10", "likes");
  }
  const skill = "skill:global:_:experience-example";
  const request = async (path, body) => {
    const response = await fetch(base + "/v1/" + path, {
      method: body ? "POST" : "GET",
      headers: { Authorization: "Bearer " + key, "Content-Type": "application/json" },
      body: body ? JSON.stringify(body) : undefined,
    });
    assert.ok(response.ok);
    return response.json();
  };
  if (!(await request("capabilities")).some((s) => s.id === skill)) {
    const contents =
      "---\nname: experience-example\ndescription: A reviewed test example\n---\nReview the verified outputs.";
    await request("imports/skill/package", {
      package_kind: "skill",
      file_name: "fixture",
      files: [{ path: "fixture/SKILL.md", content_base64: Buffer.from(contents).toString("base64") }],
    });
  }
  await click('.tabs a[href="#library"]');
  await wait("document.querySelector('#skills button')", "experience");
  await click("#skills button");
  await wait(
    "document.querySelector('#skills pre')?.textContent.includes('Review the verified outputs')",
    "instructions",
  );
  await E("window.confirm=()=>true");
  for (const enabled of [true, false]) {
    await E("document.querySelectorAll('#skills button')[1].click()");
    await wait(
      "document.querySelectorAll('#skills button')[1]?.textContent===" +
        JSON.stringify(enabled ? "停用" : "启用"),
      "experience toggle",
    );
    assert.equal((await request("capabilities")).find((s) => s.id === skill).enabled, enabled);
  }
  await E(
    "window.ExoManagementTheme.apply('dark');document.querySelector('.ui-language-switch select').value='en';document.querySelector('.ui-language-switch select').dispatchEvent(new Event('change'))",
  );
  await send("Emulation.setDeviceMetricsOverride", {
    width: 390,
    height: 850,
    deviceScaleFactor: 1,
    mobile: true,
  });
  await new Promise((resolve) => setTimeout(resolve, 400));
  for (const name of ["jobs", "library", "settings", "issues", "samples", "overview"]) {
    await click('.tabs a[href="#' + name + '"]');
    await wait("!document.getElementById(" + JSON.stringify(name) + ").hidden", name);
    assert.equal(await E("document.documentElement.scrollWidth<=innerWidth+1"), true, name + " overflow");
    if (name === "settings") {
      await checkSwitch();
      await capture("mobile");
    }
  }
  assert.equal(await E("document.querySelector('h1').textContent"), "Self-evolution");
  assert.deepEqual(c.errors, []);
  console.log(
    "OK admin navigation, settings persistence, CSRF, incremental analysis, experience read and toggle, 6 mobile tabs, EN, light/dark",
  );
} finally {
  await c.close();
}
