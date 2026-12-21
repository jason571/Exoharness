// SPDX-License-Identifier: AGPL-3.0-only
// Run against a disposable service only. The test changes model defaults.
import { browser, until } from "./support/browser.mjs";
import assert from "node:assert/strict";
import { readFile, writeFile } from "node:fs/promises";
const base = process.env.EXOHARNESS_TEST_MANAGEMENT_ORIGIN;
const root = process.env.EXOHARNESS_TEST_DATA;
assert.match(base, /^http:\/\/127\.0\.0\.1:\d+$/);
assert.ok(root && process.env.EXOHARNESS_DISPOSABLE_TEST === "1");
const creds = JSON.parse(await readFile(root + "/credentials.json", "utf8"));
const key = creds.find((u) => u.id === "admin").token;
import { createServer } from "node:http";
let expectedKey = "";
let verified = 0;
const fixture = createServer((request, response) => {
  if (request.headers.authorization !== "Bearer " + expectedKey) {
    response.writeHead(401);
    response.end();
    return;
  }
  if (request.url === "/v1/models") verified++;
  response.setHeader("content-type", "application/json");
  response.end(
    JSON.stringify(
      request.url === "/v1/models"
        ? {
            data: ["llm", "tts", "asr"].map((type) => ({
              id: "mock-" + type,
              type,
            })),
          }
        : {
            model: "mock-tts",
            data: [
              { id: "0", name: "voice zero" },
              { id: "2", name: "voice two" },
            ],
          },
    ),
  );
});
await new Promise((resolve) => fixture.listen(0, "127.0.0.1", resolve));
const endpoint = "http://127.0.0.1:" + fixture.address().port + "/v1";
const c = await browser();
const { evaluate: E, send } = c;
const wait = (q, label) => until(() => E("Boolean(" + q + ")").catch(() => false), label);
const click = (selector) => E("document.querySelector(" + JSON.stringify(selector) + ").click()");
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
  await wait("document.readyState==='complete'&&!!document.querySelector('#login-password')", "login");
  await E(
    "document.querySelector('#login-password').value=" +
      JSON.stringify(key) +
      ";document.querySelector('#login-form').requestSubmit()",
  );
  await wait("location.pathname==='/overview'&&document.body?.dataset.authRole==='admin'", "admin");
  await E(
    "localStorage.setItem('exoharness.management.theme','light');localStorage.setItem('exoharness.ui-language','zh-CN')",
  );
  const navigate = async () => {
    await send("Page.navigate", { url: base + "/models" });
    await wait(
      "document.querySelectorAll('.mc-card').length===3&&!document.querySelector('#new-model').disabled",
      "model catalog",
    );
    await E("window.confirm=()=>true");
  };
  const catalog = () => E("(async()=>await (await ExoAuth.fetch('/v1/model-catalog')).json())()");
  const prefix = "browser-" + Date.now() + "-";
  const set = (selector, value, ev = "input") =>
    E(
      "(()=>{let el=document.querySelector(" +
        JSON.stringify(selector) +
        ");el.value=" +
        JSON.stringify(value) +
        ";el.dispatchEvent(new Event('" +
        ev +
        "'))})()",
    );
  const closeWait = () => wait("!document.querySelector('#model-editor').open", "save configuration");
  await navigate();
  const types = ["llm", "asr", "tts"];
  for (const t of types) {
    await click('#model-filters [data-kind="' + t + '"]');
    for (const n of [1, 2]) {
      await click("#new-model");
      assert.equal(await E("document.querySelector('#model-type').value"), t);
      assert.equal(await E("document.querySelector('#thinking-field').hidden"), t !== "llm");
      assert.equal(await E("document.querySelector('#visual-inputs').hidden"), t !== "llm");
      if (t === "llm") {
        assert.deepEqual(await E("Array.from(document.querySelector('#model-thinking').options,o=>o.value)"), [
          "none",
          "low",
          "medium",
          "high",
          "xhigh",
        ]);
        await set("#model-mode", "api", "change");
        await set("#provider-api", "anthropic", "change");
        assert.equal(await E("document.querySelector('#model-thinking').disabled"), true);
        await set("#model-mode", "local", "change");
        assert.equal(await E("document.querySelector('#model-max-tokens').value"), "16384");
        if (n === 1) await set("#model-max-tokens", "32768");
        await click(n === 1 ? "#model-image-input" : "#model-video-input");
        assert.equal(await E("document.querySelector('#model-image-transport').value"), "signed_url");
        if (n === 1) await set("#model-image-transport", "multipart", "change");
        await set("#model-thinking", n === 1 ? "none" : "low", "change");
      }
      await set("#provider-name", prefix + t + n);
      await set("#provider-base-url", endpoint);
      expectedKey = "fixture-secret-" + t + n;
      await set("#provider-api-key", expectedKey);
      await click("#discover-models");
      await wait("document.querySelectorAll('#discovered-options button').length===1", "filter by type");
      assert.equal(await E("document.querySelector('#model-display-name').value"), "mock-" + t);
      if (t === "tts") {
        await click("#voice-options-list button:last-child");
        assert.equal(await E("document.querySelector('#tts-speaker').value"), "2");
        await capture("editor");
      }
      await set("#model-name", prefix + t + n);
      if (n === 1) await click("#model-enabled");
      await click(".save-configuration");
      await closeWait();
    }
  }
  const expected = Object.fromEntries(types.map((t) => [t, prefix + t + 1]));
  assert.deepEqual((await catalog()).default_models, expected);
  await click('#model-filters [data-kind="all"]');
  for (const n of [2, 1])
    for (const t of types) {
      const name = prefix + t + n;
      await click('.model-item[data-name="' + name + '"] [data-action=model-use]');
      await wait("document.querySelector('.model-item[data-name=" + name + "] .is-active')", "active " + t);
      expected[t] = name;
      assert.deepEqual((await catalog()).default_models, expected);
      expectedKey = "fixture-secret-" + t + n;
      await click('.model-item[data-name="' + name + '"] [data-action=model-edit]');
      await set("#model-mode", "api", "change");
      await set("#model-mode", "local", "change");
      assert.equal(await E("document.querySelector('#provider-name').value"), name);
      if (t === "llm")
        assert.equal(await E("document.querySelector('#model-thinking').value"), n === 1 ? "none" : "low");
      assert.equal(await E("document.querySelector('#model-image-transport').value"), t === "llm" && n === 1 ? "multipart" : "signed_url");
      assert.equal(await E("document.querySelector('#model-image-input').checked"), t === "llm" && n === 1);
      assert.equal(await E("document.querySelector('#model-video-input').checked"), t === "llm" && n === 2);
      assert.equal(await E("document.querySelector('#provider-api-key').value"), "");
      await click("#discover-models");
      await wait(
        "document.querySelectorAll('#discovered-options button').length===1",
        "saved credential after switch",
      );
      if (n === 1) {
        await click(".save-configuration");
        await closeWait();
        await click('#model-filters [data-kind="all"]');
      } else await click("#cancel-editor");
    }
  assert.equal(verified, 12);
  await navigate();
  const saved = await catalog();
  assert.deepEqual(saved.default_models, expected);
  assert.equal(saved.models.find((m) => m.name === expected.llm).max_tokens, 32768);
  assert.equal(saved.models.find((m) => m.name === prefix+"llm2").max_tokens, 16384);
  assert.equal(saved.models.find((m) => m.name === expected.tts).tts.speaker, "2");
  assert.equal(saved.models.find((m) => m.name === expected.asr).max_recording_seconds, 30);
  assert.ok(!JSON.stringify(saved).includes("fixture-secret"));
  await set("#model-search", prefix);
  for (const t of types) {
    expectedKey = "fixture-secret-" + t + "1";
    await click('.model-item[data-name="' + expected[t] + '"] [data-action=model-edit]');
    await click("#discover-models");
    await wait(
      "document.querySelectorAll('#discovered-options button').length===1",
      "credential after blank save and reload",
    );
    await click("#cancel-editor");
  }
  assert.equal(verified, 15);
  const standby = prefix + "llm2";
  for (const effort of ["medium", "high", "xhigh", "none", "low"]) {
    await click('.model-item[data-name="' + standby + '"] [data-action=model-edit]');
    await set("#model-thinking", effort, "change");
    await click(".save-configuration");
    await closeWait();
    await wait(
      "document.querySelector('.model-item[data-name=" +
        standby +
        "] .mc-name .mc-sub').textContent.split(\' · \').includes('" +
        effort +
        "')",
      "saved effort",
    );
    const current = await catalog();
    assert.equal(current.models.find((m) => m.name === standby).thinking, effort);
    assert.equal(current.models.find((m) => m.name === expected.llm).thinking, "none");
    assert.deepEqual(current.default_models, expected);
  }
  await navigate();
  await set("#model-search", prefix);
  await click('.model-item[data-name="' + standby + '"] [data-action=model-edit]');
  assert.equal(await E("document.querySelector('#model-thinking').value"), "low");
  await E("document.querySelector('#model-thinking').scrollIntoView({block:'center'})");
  await capture("effort");
  await click("#cancel-editor");
  await capture("desktop");
  await click('.model-item[data-name="' + expected.tts + '"]');
  assert.equal(await E("document.querySelector('#provider-api-key').value"), "");
  await click("#cancel-editor");
  await E(
    "localStorage.setItem('exoharness.management.theme','dark');localStorage.setItem('exoharness.ui-language','en')",
  );
  await send("Emulation.setDeviceMetricsOverride", {
    width: 390,
    height: 844,
    deviceScaleFactor: 1,
    mobile: true,
  });
  await navigate();
  await wait("document.documentElement.lang.startsWith('en')", "english");
  await set("#model-search", prefix);
  await capture("mobile");
  assert.ok(
    await E(
      "document.documentElement.scrollWidth<=innerWidth && [...document.querySelectorAll('.mc-actions button')].every(b=>b.getBoundingClientRect().right<=innerWidth)",
    ),
  );
  assert.deepEqual(c.errors, []);
  console.log(
    "PASS 6 profiles, discovery, voice, isolated defaults, persistence, redaction, mobile, English and themes",
  );
} catch (e) {
  console.error(
    await E(
      "[document.querySelector('#editor-message')?.textContent,document.querySelector('#discovery-status')?.textContent,Array.from(document.querySelectorAll(':invalid')).map(e=>e.id)]",
    ),
    c.errors,
  );
  await capture("failure");
  throw e;
} finally {
  fixture.close();
  await c.close();
}
