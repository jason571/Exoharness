"use strict";
(() => {
  // src/evolution.ts
  var path = "/v1/management/evolution";
  var auth = window.ExoAuth;
  async function api(url, method = "GET", payload) {
    const r = await auth.fetch(url, {
      method,
      headers: payload ? { "Content-Type": "application/json" } : {},
      body: payload ? JSON.stringify(payload) : void 0
    });
    const data2 = await r.json().catch(() => null);
    if (!r.ok || data2 === null) throw Error(data2?.error?.message || "\u670D\u52A1\u6682\u65F6\u65E0\u6CD5\u8BFB\u53D6\uFF0C\u8BF7\u5237\u65B0\u540E\u91CD\u8BD5");
    return data2;
  }
  var el = (id) => document.getElementById(id);
  var input = (id) => el(id);
  var select = (id) => el(id);
  function node(tag, text = "", cls = "") {
    const n = document.createElement(tag);
    n.textContent = text;
    if (cls) n.className = cls;
    return n;
  }
  function datum(text) {
    const n = node("b", text);
    n.dataset.i18n = "off";
    return n;
  }
  function line(...items) {
    const n = node("div", "", "line");
    n.append(...items);
    return n;
  }
  function row(...items) {
    const n = node("div", "", "row");
    n.append(...items);
    return n;
  }
  function link(text, href) {
    const n = node("a", text);
    n.href = href;
    return n;
  }
  function button(text, click, cls = "button secondary") {
    const b = node("button", text, cls);
    b.type = "button";
    b.onclick = click;
    return b;
  }
  function empty(id, text) {
    el(id).replaceChildren(node("p", text, "empty"));
  }
  var fmt = (x) => x == null ? "\u2014" : x.toLocaleString("en-US");
  var time = (v) => v ? new Date(v).toLocaleString() : "\u2014";
  var labels = {
    like: "\u70B9\u8D5E",
    dislike: "\u70B9\u8E29",
    failed: "\u6267\u884C\u5931\u8D25",
    succeeded: "\u6267\u884C\u6210\u529F",
    recoverable: "\u5F85\u6062\u590D",
    selected: "\u5DF2\u9009\u6837\u672C",
    approved: "\u5DF2\u5BA1\u6838",
    ignored: "\u5DF2\u5FFD\u7565",
    positive_feedback: "\u7528\u6237\u6B63\u9762\u53CD\u9988",
    strategy: "\u6267\u884C\u7B56\u7565\u95EE\u9898",
    model_failure: "\u6A21\u578B\u8C03\u7528\u5931\u8D25",
    framework_failure: "\u6846\u67B6\u6216\u6587\u4EF6\u4EA4\u4ED8\u5F02\u5E38",
    tool_failure: "\u5DE5\u5177\u6267\u884C\u5931\u8D25",
    budget_limit: "\u6267\u884C\u9884\u7B97\u8017\u5C3D",
    output_present: "\u5DF2\u6709\u8F93\u51FA",
    incorrect: "\u7ED3\u679C\u9519\u8BEF",
    irrelevant: "\u504F\u79BB\u9700\u6C42",
    incomplete: "\u5185\u5BB9\u4E0D\u5B8C\u6574",
    poor_style: "\u8868\u8FBE\u4E0D\u5408\u9002",
    other: "\u5176\u4ED6",
    ready: "\u7B49\u5F85\u542F\u52A8",
    running: "\u6267\u884C\u4E2D",
    admitted: "\u5DF2\u9884\u7559\u9884\u7B97",
    blocked: "\u5F85\u6838\u5BF9",
    waiting_samples: "\u7B49\u5F85\u66F4\u591A\u6837\u672C",
    learning: "\u5B66\u4E60\u4E2D",
    published: "\u5DF2\u53D1\u5E03",
    pilot: "\u7070\u5EA6\u89C2\u5BDF",
    validated: "\u5F85\u53D1\u5E03",
    validation_rejected: "\u9A8C\u8BC1\u672A\u901A\u8FC7",
    test_rejected: "\u7559\u51FA\u6D4B\u8BD5\u672A\u901A\u8FC7",
    pilot_rejected: "\u7070\u5EA6\u672A\u901A\u8FC7",
    unchanged: "\u7ECF\u9A8C\u672A\u53D8\u5316",
    exhausted: "\u5DF2\u8FBE\u8F6E\u6570\u4E0A\u9650",
    awaiting_validation_review: "\u9A8C\u8BC1\u5F85\u5BA1\u6838",
    awaiting_test_review: "\u7559\u51FA\u6D4B\u8BD5\u5F85\u5BA1\u6838",
    analyzed: "\u5DF2\u5206\u6790",
    complete: "\u5DF2\u5904\u7406",
    finished: "\u5DF2\u7ED3\u675F",
    monitored: "\u5DF2\u76D1\u63A7",
    unresolved: "\u5DE5\u5177\u7ED3\u679C\u672A\u77E5",
    negative_feedback: "\u7528\u6237\u8D1F\u9762\u53CD\u9988",
    permission: "\u6743\u9650\u4E0D\u8DB3",
    outage: "\u670D\u52A1\u4E0D\u53EF\u7528",
    repeated_correction: "\u91CD\u590D\u4FEE\u6B63\u53C2\u6570",
    repeated_call: "\u91CD\u590D\u8C03\u7528",
    needs_diagnosis: "\u9700\u67E5\u770B\u8FFD\u8E2A",
    missing_usage: "\u7F3A\u5C11\u7528\u91CF",
    high_cost: "Token \u6D88\u8017\u504F\u9AD8",
    recovered: "\u5DE5\u5177\u5931\u8D25\u540E\u5DF2\u6062\u590D",
    manual_restore: "\u5DF2\u624B\u52A8\u56DE\u9000",
    observing: "\u89C2\u5BDF\u4E2D",
    regression: "\u6548\u679C\u9000\u5316",
    train_feedback: "\u8BAD\u7EC3\u68C0\u67E5\u5931\u8D25",
    candidate_delivery_failed: "\u5019\u9009\u4EA4\u4ED8\u5931\u8D25",
    delivery_review_pending: "\u7B49\u5F85\u5BA1\u6838\u4EA4\u4ED8\u7ED3\u679C",
    unchanged_candidate: "\u7ECF\u9A8C\u672A\u53D8\u5316",
    attempt_token_ceiling: "\u5355\u6B21\u6D88\u8017\u8D85\u9650",
    delivery_token_ceiling: "\u4EA4\u4ED8\u6210\u672C\u8D85\u9650",
    unrelated_experience_read: "\u65E0\u5173\u4EFB\u52A1\u8BFB\u53D6\u4E86\u7ECF\u9A8C",
    experience_not_read_in_every_candidate_attempt: "\u5019\u9009\u7ECF\u9A8C\u672A\u88AB\u6B63\u786E\u8BFB\u53D6"
  };
  var badge = (t) => node(
    "span",
    labels[t] || t,
    "tag " + (t === "published" || t === "validated" || t === "complete" ? "on" : /rejected|blocked|regression/.test(t) ? "warn" : "")
  );
  function notice(text = "", error = false) {
    el("notice").textContent = text;
    el("notice").classList.toggle("error", error);
  }
  function fail(e) {
    notice(e instanceof Error ? e.message : "\u64CD\u4F5C\u5931\u8D25", true);
  }
  var data;
  var owners = /* @__PURE__ */ new Set();
  var dirty = false;
  var working = false;
  var loading = false;
  var accounts = [];
  var request = 0;
  var timer = 0;
  var names = /* @__PURE__ */ new Map();
  var numbers = ["hour", "threshold", "rounds", "budget", "high_cost"];
  var switches = ["analysis", "learning", "publish", "rollback"];
  var tabs = Array.from(document.querySelectorAll(".tabs a"));
  function tab() {
    const active = tabs.find((a) => a.hash === location.hash) || tabs[0];
    for (const a of tabs) {
      const current = a === active;
      if (current) a.setAttribute("aria-current", "page");
      else a.removeAttribute("aria-current");
      el(a.hash.slice(1)).hidden = !current;
    }
    el("configure").hidden = active.hash === "#settings";
    if (active.hash === "#samples" && data) {
      if (openRun) {
        void inspectSample(openRun);
        openRun = "";
      } else void samples();
    } else {
      sampleRequest++;
      el("sample-content").replaceChildren();
    }
    if (active.hash === "#library" && data) void library();
    if (active.hash === "#settings" && data && !accounts.length) void search();
  }
  window.addEventListener("hashchange", tab);
  for (let h = 0; h < 24; h++) select("hour").add(new Option(String(h).padStart(2, "0") + ":00", String(h)));
  function mark(value = true) {
    dirty = value;
    el("dirty").textContent = value ? "\u5C1A\u672A\u4FDD\u5B58" : "";
    sync();
  }
  function sync() {
    if (!data) return;
    const profile = data.profiles.find((p) => p.id === select("assistant").value);
    el("model").textContent = profile?.model || "\u2014";
    const task = data.jobs.find((j) => j.id === select("job").value);
    const ready = !!task && !!profile && task.assistant === profile.id;
    el("policy").replaceChildren();
    if (task)
      el("policy").append(
        line(node("span", "\u53D1\u5E03\u76EE\u6807"), datum(task.skill)),
        line(
          node("span", "\u5BA1\u6838\u4EFB\u52A1\u4E0A\u9650"),
          datum(fmt(task.max_rounds) + " / " + fmt(task.max_tokens) + " Token")
        )
      );
    input("threshold").max = ready && input("learning").checked && input("analysis").checked ? "8" : "1000";
    input("publish").disabled = (!ready || !task?.auto_publish || !input("learning").checked) && !input("publish").checked;
    el("prerequisite").textContent = ready ? task.auto_publish ? "\u4EFB\u52A1\u7B56\u7565\u5141\u8BB8\u81EA\u52A8\u53D1\u5E03\u3002" : "\u8BE5\u4EFB\u52A1\u4EC5\u652F\u6301\u4EBA\u5DE5\u53D1\u5E03\u3002" : select("job").value ? "\u5DF2\u7ED1\u5B9A\u7684\u5BA1\u6838\u4EFB\u52A1\u4E0D\u53EF\u7528\uFF0C\u8BF7\u91CD\u65B0\u9009\u62E9\u6216\u89E3\u9664\u7ED1\u5B9A\u3002" : input("learning").checked ? "\u7B49\u5F85\u5BA1\u6838\u4EFB\u52A1\u3002\u8BF7\u9009\u62E9\u52A9\u7406\u5E76\u7ED1\u5B9A\u5DF2\u5BA1\u6838\u4EFB\u52A1\uFF0C\u4FDD\u5B58\u540E\u6309\u8BA1\u5212\u5B66\u4E60\u3002\u7B49\u5F85\u671F\u95F4\u4E0D\u9884\u7559 Token\u3002" : "\u53EF\u4EE5\u5148\u5F00\u542F\u81EA\u52A8\u5B66\u4E60\u3002\u7ED1\u5B9A\u5DF2\u5BA1\u6838\u4EFB\u52A1\u540E\u624D\u4F1A\u8BAD\u7EC3\u3002";
    el("fields").disabled = working || data.busy;
    input("analyze").disabled = dirty || working || data.busy || !data.settings.assistant || !data.settings.owners.length;
    input("refresh").disabled = working || loading;
  }
  function drawOwners() {
    el("selected").replaceChildren(
      ...Array.from(owners, (id) => {
        const b = button(
          (names.get(id) || id) + " \xD7",
          () => {
            owners.delete(id);
            drawOwners();
            mark();
          },
          "chip"
        );
        b.dataset.i18n = "off";
        return b;
      })
    );
    el("accounts").replaceChildren(
      ...accounts.map((u) => {
        const l = node("label"), c = node("input");
        c.type = "checkbox";
        c.checked = owners.has(u.id);
        c.onchange = () => {
          if (c.checked) owners.add(u.id);
          else owners.delete(u.id);
          drawOwners();
          mark();
        };
        l.append(c, datum(names.get(u.id) || u.id));
        return l;
      })
    );
    if (!accounts.length) empty("accounts", "\u6CA1\u6709\u5339\u914D\u7684\u7528\u6237");
  }
  async function search() {
    const n = ++request;
    try {
      const r = await api(
        "/v1/management/users?limit=20&search=" + encodeURIComponent(input("search").value.trim())
      );
      if (n !== request) return;
      accounts = r.users;
      for (const a of accounts)
        names.set(
          a.id,
          a.display_name && a.display_name !== a.username ? a.display_name + " \xB7 " + a.username : a.username
        );
      drawOwners();
    } catch (e) {
      if (n === request) fail(e);
    }
  }
  input("search").oninput = () => {
    request++;
    clearTimeout(timer);
    timer = window.setTimeout(search, 300);
  };
  function showJobs(v, selected) {
    const assistant = select("assistant").value;
    const choices = v.jobs.filter((j) => j.assistant === assistant);
    const job = select("job");
    job.replaceChildren(new Option("\u672A\u7ED1\u5B9A", ""), ...choices.map((j) => new Option(j.id, j.id)));
    if (selected && !choices.some((j) => j.id === selected))
      job.add(new Option(selected, selected));
    job.value = selected;
    el("job-availability").textContent = !v.jobs.length ? v.invalid_jobs ? "\u90E8\u5206\u5BA1\u6838\u4EFB\u52A1\u914D\u7F6E\u65E0\u6548\uFF0C\u5DF2\u9694\u79BB\u3002" : "\u670D\u52A1\u5668\u5C1A\u672A\u767B\u8BB0\u5BA1\u6838\u4EFB\u52A1\u3002\u53EF\u5148\u914D\u7F6E\u81EA\u52A8\u5206\u6790\u3002" : assistant && !choices.length ? "\u5F53\u524D\u52A9\u7406\u6CA1\u6709\u53EF\u7ED1\u5B9A\u7684\u5BA1\u6838\u4EFB\u52A1\u3002" : "";
  }
  function fill(v) {
    const c = v.settings;
    select("assistant").replaceChildren(
      new Option("\u9009\u62E9\u52A9\u7406", ""),
      ...v.profiles.map((p) => new Option(p.name, p.id))
    );
    select("assistant").value = c.assistant;
    showJobs(v, c.job);
    owners = new Set(c.owners);
    drawOwners();
    for (const id of switches) input(id).checked = c[id];
    for (const id of numbers) input(id).value = String(c[id]);
    mark(false);
  }
  el("config").oninput = (e) => {
    if (e.target === input("search")) return;
    if (e.target === select("assistant") && data) showJobs(data, "");
    if (e.target === select("job") || e.target === select("assistant") || !input("learning").checked)
      input("publish").checked = false;
    mark();
  };
  input("reset").onclick = () => {
    if (data) fill(data);
  };
  el("config").onsubmit = async (e) => {
    e.preventDefault();
    if (!data || working) return;
    const c = {
      ...data.settings,
      owners: [...owners],
      assistant: select("assistant").value,
      job: select("job").value
    };
    for (const id of switches) c[id] = input(id).checked;
    for (const id of numbers) c[id] = Number(input(id).value);
    if (c.analysis && (!c.assistant || !owners.size)) return notice("\u8BF7\u5148\u9009\u62E9\u52A9\u7406\u548C\u8981\u5206\u6790\u7684\u7528\u6237", true);
    if (c.publish && !data.settings.publish && !confirm("\u786E\u8BA4\u5141\u8BB8\u901A\u8FC7\u72EC\u7ACB\u6D4B\u8BD5\u7684\u7ECF\u9A8C\u81EA\u52A8\u53D1\u5E03\u5230\u5F53\u524D\u670D\u52A1\uFF1F"))
      return;
    if (c.learning && c.job && (!data.settings.learning || c.job !== data.settings.job || c.assistant !== data.settings.assistant) && !confirm("\u5F00\u542F\u81EA\u52A8\u5B66\u4E60\u5C06\u6309\u5BA1\u6838\u4EFB\u52A1\u8C03\u7528\u6A21\u578B\u5E76\u6D88\u8017 Token\uFF0C\u786E\u8BA4\u7EE7\u7EED\uFF1F"))
      return;
    working = true;
    sync();
    try {
      await api(path, "PUT", c);
      mark(false);
      await load("\u914D\u7F6E\u5DF2\u4FDD\u5B58");
    } catch (e2) {
      fail(e2);
    } finally {
      working = false;
      sync();
    }
  };
  async function act(action) {
    if (!data || working || data.busy) return;
    if (dirty) return notice("\u8BF7\u5148\u4FDD\u5B58\u6216\u64A4\u9500\u4FEE\u6539", true);
    const prompt = {
      run: "\u786E\u8BA4\u6267\u884C\u5DF2\u5BA1\u6838\u4EFB\u52A1\u5E76\u4F7F\u7528\u6A21\u578B\u9884\u7B97\uFF1F",
      publish: "\u786E\u8BA4\u53D1\u5E03\u5F53\u524D\u5DF2\u9A8C\u8BC1\u7684\u7ECF\u9A8C\uFF1F",
      rollback: "\u786E\u8BA4\u6062\u590D\u8BE5\u4EFB\u52A1\u53D1\u5E03\u524D\u7684\u7ECF\u9A8C\u7248\u672C\uFF1F",
      monitor: "\u76D1\u63A7\u53EF\u80FD\u6309\u5DF2\u542F\u7528\u7684\u7B56\u7565\u56DE\u9000\u6216\u505C\u7528\u7ECF\u9A8C\uFF0C\u786E\u8BA4\u7EE7\u7EED\uFF1F"
    };
    if (prompt[action] && !confirm(prompt[action])) return;
    working = true;
    sync();
    notice("\u6B63\u5728\u5904\u7406\uFF0C\u5237\u65B0\u9875\u9762\u53EF\u67E5\u770B\u72B6\u6001\u3002");
    const c = data.settings;
    try {
      const result = await api(path + "/actions", "POST", {
        action,
        revision: c.revision,
        job: c.job
      });
      await load(result.pending ? "\u6B63\u5728\u5904\u7406\uFF0C\u5237\u65B0\u9875\u9762\u53EF\u67E5\u770B\u72B6\u6001\u3002" : "\u64CD\u4F5C\u5DF2\u5B8C\u6210");
    } catch (e) {
      await load();
      fail(e);
    } finally {
      working = false;
      sync();
    }
  }
  input("analyze").onclick = () => void act("analyze");
  function scores(t, r) {
    return line(
      node("span", t),
      datum(r.deliveries + " / " + r.attempts),
      node("span", "Token \u4E2D\u4F4D\u6570"),
      datum(fmt(r.median_tokens))
    );
  }
  function report(r) {
    return row(scores("\u57FA\u7EBF", r.base), scores("\u5019\u9009\u7ECF\u9A8C", r.candidate));
  }
  function draw(v) {
    const c = v.settings, g = v.signals, groups = Object.values(g.groups).sort((a, b) => b.count - a.count || b.time - a.time);
    const final = v.jobs.filter((j) => j.reports.test);
    const cost = v.jobs.filter(
      (j) => [
        "validated",
        "published",
        "test_rejected",
        "validation_rejected",
        "pilot_rejected",
        "exhausted",
        "unchanged",
        "pilot"
      ].includes(j.phase)
    ).reduce((n, j) => n + j.charged, 0);
    el("metrics").replaceChildren(
      ...[
        ["\u5DF2\u5206\u6790\u4EFB\u52A1", fmt(g.count)],
        ["\u95EE\u9898\u5206\u7EC4", fmt(groups.length)],
        ["\u5DF2\u53D1\u5E03\u4EFB\u52A1", fmt(v.jobs.filter((j) => j.revision).length)],
        ["\u5DF2\u7ED3\u7B97 Token", fmt(cost)]
      ].map(([label, value]) => {
        const n = node("div", "", "tile");
        n.append(node("small", label), node("strong", value));
        return n;
      })
    );
    el("server-time").textContent = v.server_time;
    el("reserved").textContent = fmt(v.reserved) + " / " + fmt(c.budget);
    const enabled = (on) => node("span", on ? "\u5DF2\u5F00\u542F" : "\u672A\u5F00\u542F", on ? "tag on" : "tag");
    const learning = v.learning_status === "waiting_job" ? node("span", "\u7B49\u5F85\u5BA1\u6838\u4EFB\u52A1", "tag warn") : v.learning_status === "unavailable" ? node("span", "\u5BA1\u6838\u4EFB\u52A1\u4E0D\u53EF\u7528", "tag warn") : enabled(c.learning);
    el("automation").replaceChildren(
      row(line(node("span", "\u81EA\u52A8\u5206\u6790"), enabled(c.analysis))),
      row(line(node("span", "\u81EA\u52A8\u5B66\u4E60"), learning)),
      row(line(node("span", "\u81EA\u52A8\u53D1\u5E03"), enabled(c.publish)))
    );
    el("last").replaceChildren(
      node("span", "\u4E0A\u6B21\u5B9A\u65F6\u6267\u884C"),
      document.createTextNode(" " + time(v.schedule?.at) + " "),
      badge(v.schedule?.status || "\u2014"),
      node("span", v.schedule?.message || "")
    );
    el("activity").textContent = v.busy ? "\u6267\u884C\u4E2D" : "\u7A7A\u95F2";
    el("job-note").textContent = v.invalid_jobs ? "\u90E8\u5206\u5BA1\u6838\u4EFB\u52A1\u914D\u7F6E\u65E0\u6548\uFF0C\u5DF2\u9694\u79BB\u3002" : "\u4EC5\u6267\u884C\u670D\u52A1\u5668\u5DF2\u5BA1\u6838\u7684\u4EFB\u52A1\u3002\u8FD0\u884C\u4E2D\u548C\u5F85\u6838\u5BF9\u4EFB\u52A1\u7684\u989D\u5EA6\u542B\u9884\u7559\u503C\u3002";
    el("recent").replaceChildren(...v.jobs.slice(0, 4).map((j) => row(line(datum(j.id), badge(j.phase)))));
    el("comparison").replaceChildren(
      ...final.map((j) => row(line(datum(j.id), badge(j.phase)), report(j.reports.test)))
    );
    if (!final.length) empty("comparison", "\u6682\u65E0\u7559\u51FA\u6D4B\u8BD5\u7ED3\u679C\u3002\u901A\u8FC7\u9A8C\u8BC1\u540E\u5C06\u5728\u8FD9\u91CC\u663E\u793A\u4EA4\u4ED8\u7387\u4E0E Token \u6D88\u8017\u3002");
    el("task-list").replaceChildren(
      ...v.jobs.map((j) => {
        const r = row(
          line(datum(j.id), badge(j.phase)),
          datum(j.description),
          line(node("span", "\u53D1\u5E03\u76EE\u6807"), datum(j.skill)),
          line(
            node("span", "\u5B66\u4E60\u8F6E\u6570"),
            datum(j.rounds + " / " + j.max_rounds),
            node("span", "\u5DF2\u8BB0\u8D26 / \u4E0A\u9650"),
            datum(fmt(j.charged) + " / " + fmt(j.max_tokens) + " Token")
          )
        );
        const progress = node("progress");
        progress.max = j.max_tokens;
        progress.value = j.charged;
        r.append(progress);
        if (j.message) r.append(node("p", j.message, "warn"));
        for (const reason of [j.reason].flat().filter(Boolean))
          r.append(node("p", labels[reason] || reason, "warn"));
        for (const [k, val] of Object.entries(j.reports))
          r.append(node("b", k === "test" ? "\u7559\u51FA\u6D4B\u8BD5" : "\u9A8C\u8BC1\u7ED3\u679C"), report(val));
        if (j.experience) {
          const d = node("details");
          d.append(node("summary", "\u67E5\u770B\u5019\u9009\u7ECF\u9A8C"), node("pre", JSON.stringify(j.experience, null, 2)));
          r.append(d);
        }
        if (j.monitor)
          r.append(line(badge(j.monitor.status), node("span", "\u76D1\u63A7\u6837\u672C"), datum(fmt(j.monitor.samples))));
        if (j.monitor?.restored_revision)
          r.append(line(node("span", "\u5DF2\u6062\u590D\u7248\u672C"), datum(String(j.monitor.restored_revision))));
        else if (j.monitor?.suspended) r.append(badge("\u5DF2\u505C\u7528"));
        const actions = node("div", "", "actions");
        if (j.id !== c.job)
          actions.append(
            button("\u9009\u62E9\u4EFB\u52A1", () => {
              if (dirty) return notice("\u8BF7\u5148\u4FDD\u5B58\u6216\u64A4\u9500\u4FEE\u6539", true);
              select("assistant").value = j.assistant;
              showJobs(v, j.id);
              input("publish").checked = false;
              mark();
              location.hash = "settings";
            })
          );
        else if (!v.busy) {
          if (["ready", "learning", "awaiting_validation_review", "awaiting_test_review"].includes(j.phase))
            actions.append(button(j.phase === "ready" ? "\u7ACB\u5373\u5B66\u4E60" : "\u7EE7\u7EED\u5BA1\u6838\u4EFB\u52A1", () => void act("run")));
          if (["validated", "pilot"].includes(j.phase))
            actions.append(button("\u5BA1\u6838\u53D1\u5E03", () => void act("publish")));
          if (j.phase === "published" && !j.monitor?.suspended && !j.monitor?.restored_revision) {
            actions.append(button("\u68C0\u67E5\u6548\u679C", () => void act("monitor")));
            if (j.restore) actions.append(button("\u56DE\u9000\u524D\u7248", () => void act("rollback")));
          }
        }
        r.append(actions);
        return r;
      })
    );
    if (!v.jobs.length) {
      empty("recent", "\u5C1A\u672A\u767B\u8BB0\u5B66\u4E60\u4EFB\u52A1\u3002");
      empty("task-list", "\u6682\u65E0\u4EFB\u52A1\u3002\u8BF7\u5148\u5728\u670D\u52A1\u7AEF\u767B\u8BB0\u5305\u542B\u8BAD\u7EC3\u3001\u9A8C\u8BC1\u548C\u7559\u51FA\u9898\u7684\u5BA1\u6838\u4EFB\u52A1\u3002");
    }
    el("cursor").replaceChildren(node("span", "\u4E0A\u6B21\u5206\u6790"), document.createTextNode(" " + time(g.checked)));
    if (g.last_page === 100) el("cursor").append(node("span", "\u672C\u6279\u5DF2\u6EE1\uFF0C\u53EF\u7EE7\u7EED\u5206\u6790\u4E0B\u4E00\u6279\u3002"));
    if (g.overflow) el("cursor").append(node("span", "\u5206\u7EC4\u5DF2\u8FBE\u4E0A\u9650\uFF0C\u90E8\u5206\u95EE\u9898\u672A\u5217\u51FA\u3002"));
    el("groups").replaceChildren(
      ...groups.map(
        (i) => row(
          line(node("b", labels[i.class] || i.class), badge("\xD7 " + fmt(i.count)), datum(time(i.time))),
          line(
            node("span", "\u6700\u8FD1\u4E00\u6B21\u7528\u91CF"),
            datum(fmt(i.tokens) + " Token"),
            button("\u67E5\u770B\u4E0A\u4E0B\u6587", () => {
              openRun = i.run;
              location.hash = "samples";
            }),
            link("\u67E5\u770B\u8FD0\u884C\u8FFD\u8E2A", "/trace?" + new URLSearchParams({ session: i.session, run: i.run }))
          )
        )
      )
    );
    if (!groups.length)
      empty(
        "groups",
        c.assistant && c.owners.length ? "\u5F53\u524D\u8303\u56F4\u6682\u65E0\u95EE\u9898\u8BB0\u5F55\u3002" : "\u8BF7\u5148\u5728\u5B66\u4E60\u914D\u7F6E\u4E2D\u9009\u62E9\u52A9\u7406\u548C\u7528\u6237\u3002"
      );
  }
  async function library() {
    empty("skills", "\u6B63\u5728\u8BFB\u53D6\u7ECF\u9A8C\u5E93\u2026");
    try {
      const skills = (await api("/v1/capabilities")).filter(
        (s) => s.id.startsWith("skill:") && s.id.split(":").at(-1)?.startsWith("experience-")
      );
      el("skills").replaceChildren(
        ...skills.map((s) => {
          const url = "/v1/capabilities/" + encodeURIComponent(s.id);
          const r = row(
            line(datum(s.manifest.name), badge(s.enabled ? "\u5DF2\u542F\u7528" : "\u5DF2\u505C\u7528"), datum("R" + s.revision)),
            datum(s.manifest.description),
            node("small", s.id)
          );
          const box = node("div");
          const view = button("\u5185\u5BB9\u4E0E\u7248\u672C", async () => {
            try {
              const [p, versions] = await Promise.all([
                api(url + "/skill-instructions"),
                api(url + "/versions")
              ]);
              if (p.revision !== s.revision) throw Error("\u7248\u672C\u5DF2\u53D8\u5316\uFF0C\u8BF7\u5237\u65B0");
              box.replaceChildren(
                node("pre", p.content),
                ...versions.map(
                  (x) => line(
                    datum("R" + x.revision),
                    datum(time(x.created_at)),
                    datum(x.source_digest?.slice(0, 12) || "\u2014")
                  )
                )
              );
            } catch (e) {
              fail(e);
            }
          });
          const toggle = button(s.enabled ? "\u505C\u7528" : "\u542F\u7528", async () => {
            if (!confirm(s.enabled ? "\u786E\u8BA4\u505C\u7528\u8FD9\u6761\u7ECF\u9A8C\uFF1F" : "\u786E\u8BA4\u542F\u7528\u8FD9\u6761\u7ECF\u9A8C\uFF1F")) return;
            toggle.disabled = true;
            try {
              await api(url + "/enabled", "PUT", { enabled: !s.enabled, expected_revision: s.revision });
              await library();
            } catch (e) {
              fail(e);
            } finally {
              toggle.disabled = false;
            }
          });
          r.append(line(view, toggle), box);
          return r;
        })
      );
      if (!skills.length) empty("skills", "\u5C1A\u65E0\u5DF2\u767B\u8BB0\u7684\u7ECF\u9A8C\u6280\u80FD\u3002");
    } catch (e) {
      empty("skills", "\u65E0\u6CD5\u8BFB\u53D6\u7ECF\u9A8C\u5E93");
      fail(e);
    }
  }
  async function load(msg = "") {
    if (loading) return;
    loading = true;
    sync();
    try {
      const next = await api(path);
      if (dirty && data && data.settings.revision !== next.settings.revision)
        throw Error("\u914D\u7F6E\u5DF2\u88AB\u5176\u4ED6\u7BA1\u7406\u5458\u4FEE\u6539\uFF0C\u8BF7\u64A4\u9500\u4FEE\u6539\u540E\u5237\u65B0");
      data = next;
      if (!dirty) fill(next);
      else showJobs(next, select("job").value);
      draw(next);
      notice(msg);
      if (location.hash === "#settings" && !accounts.length) void search();
      if (location.hash === "#samples" && el("sample-review").hidden) void samples();
      if (location.hash === "#library") void library();
      el("service-label").textContent = "\u670D\u52A1\u6B63\u5E38";
      el("service-dot").classList.add("online");
    } catch (e) {
      fail(e);
    } finally {
      loading = false;
      sync();
    }
  }
  input("refresh").onclick = () => {
    el("sample-review").hidden = true;
    void load();
  };
  setInterval(() => {
    if (!document.hidden && !working && !dirty && (data?.busy || location.hash === "#jobs") && !document.querySelector("#jobs details[open]"))
      void load();
  }, 8e3);
  var sampleUrl = path + "/samples";
  var samplePage = 1;
  var sampleRequest = 0;
  var openRun = "";
  var savingReview = false;
  var sampleFilter = select("sample-filter");
  var sampleQuery = input("sample-query");
  var sampleTags = (i) => line(
    badge(i.status),
    ...i.feedback ? [badge(i.feedback)] : [],
    ...i.decision ? [badge(i.decision)] : [],
    datum(time(i.time)),
    datum(fmt(i.tokens) + " Token")
  );
  async function samples() {
    const seq = ++sampleRequest;
    el("sample-list").hidden = false;
    el("sample-review").hidden = true;
    el("sample-content").replaceChildren();
    el("sample-job").textContent = data?.settings.job || "\u672A\u7ED1\u5B9A\u5B66\u4E60\u4EFB\u52A1";
    for (const id of ["sample-prev", "sample-next"]) input(id).disabled = true;
    el("sample-page").textContent = String(samplePage);
    if (!data?.settings.assistant || !data?.settings.owners.length) {
      empty("sample-rows", "\u8BF7\u5148\u5728\u5B66\u4E60\u914D\u7F6E\u4E2D\u9009\u62E9\u52A9\u7406\u548C\u7528\u6237\u3002");
      return;
    }
    empty("sample-rows", "\u6B63\u5728\u52A0\u8F7D\u6837\u672C\u2026");
    try {
      const query = new URLSearchParams({
        filter: sampleFilter.value,
        q: sampleQuery.value.trim(),
        page: String(samplePage)
      });
      const v = await api(sampleUrl + "?" + query);
      if (seq !== sampleRequest) return;
      if (v.revision !== data.settings.revision) throw Error("\u914D\u7F6E\u5DF2\u53D8\u5316\uFF0C\u8BF7\u5237\u65B0\u540E\u91CD\u8BD5");
      input("sample-prev").disabled = samplePage === 1;
      input("sample-next").disabled = !v.more;
      el("sample-rows").replaceChildren(
        ...v.items.map(
          (i) => row(
            sampleTags(i),
            line(
              datum(i.session),
              button("\u67E5\u770B\u4E0A\u4E0B\u6587", () => void inspectSample(i.id))
            )
          )
        )
      );
      if (!v.items.length) empty("sample-rows", "\u5F53\u524D\u7B5B\u9009\u6761\u4EF6\u4E0B\u6682\u65E0\u6837\u672C\u3002");
    } catch (e) {
      if (seq === sampleRequest) {
        empty("sample-rows", "\u65E0\u6CD5\u8BFB\u53D6\u6837\u672C");
        fail(e);
      }
    }
  }
  async function inspectSample(run) {
    const seq = ++sampleRequest;
    el("sample-list").hidden = true;
    el("sample-review").hidden = false;
    const box = el("sample-content");
    empty("sample-content", "\u6B63\u5728\u52A0\u8F7D\u6837\u672C\u2026");
    try {
      const v = await api(sampleUrl + "?" + new URLSearchParams({ run }));
      if (seq !== sampleRequest) return;
      if (v.revision !== data?.settings.revision) throw Error("\u914D\u7F6E\u5DF2\u53D8\u5316\uFF0C\u8BF7\u5237\u65B0\u540E\u91CD\u8BD5");
      const status = v.entry?.status;
      const stale = status && status !== "ignored" && v.entry?.fingerprint !== v.fingerprint;
      box.replaceChildren(
        sampleTags({ ...v, decision: status }),
        line(
          badge(v.signals.cause),
          link("\u67E5\u770B\u8FD0\u884C\u8FFD\u8E2A", "/trace?" + new URLSearchParams({ session: v.session, run }))
        )
      );
      if (stale) box.append(node("p", "\u8BC4\u4EF7\u6216\u4E0A\u4E0B\u6587\u5DF2\u53D8\u5316\uFF0C\u8BF7\u91CD\u65B0\u9009\u62E9\u5E76\u590D\u6838\u3002", "warn"));
      if (v.signals.reason || v.detail) box.append(line(badge(v.signals.reason || "other"), datum(v.detail)));
      const history = node("details");
      history.append(node("summary", "\u67E5\u770B\u524D\u6587"));
      if (v.turns.length > 1) box.append(history);
      for (const [idx, t] of v.turns.entries()) {
        const target = idx === v.turns.length - 1;
        const card = node("div", "", "excerpt" + (target ? " target" : ""));
        card.append(
          node("small", target ? "\u5F53\u524D\u8F6E \xB7 \u7528\u6237" : "\u524D\u6587 \xB7 \u7528\u6237"),
          datum(t.prompt),
          node("small", "\u52A9\u7406"),
          datum(t.answer || "\u2014")
        );
        (target ? box : history).append(card);
      }
      if (v.tools.length)
        box.append(
          line(node("span", "\u5DE5\u5177\u56DE\u6267"), datum(v.tools.map((t) => t.tool + " \xB7 " + t.outcome).join(" \u2192 ")))
        );
      if (v.comparison) box.append(row(node("h2", "\u76F8\u540C\u63D0\u95EE\u7684\u6210\u529F\u5BF9\u7167"), datum(v.comparison)));
      const actions = node("div", "", "actions");
      const train = node("select"), note = node("textarea");
      const sendReview = async (action) => {
        if (savingReview) return;
        savingReview = true;
        try {
          await api(sampleUrl, "POST", {
            action,
            run,
            version: v.version,
            revision: v.revision,
            fingerprint: v.fingerprint,
            train_id: train.value,
            note: note.value
          });
          if (seq !== sampleRequest) return;
          notice("\u5BA1\u6838\u8BB0\u5F55\u5DF2\u4FDD\u5B58");
          if (action === "select") await inspectSample(run);
          else await samples();
        } catch (e) {
          fail(e);
        } finally {
          savingReview = false;
        }
      };
      if (!v.learnable) box.append(node("p", "\u4EC5\u4F9B\u6392\u67E5\uFF0C\u4E0D\u8FDB\u5165\u5B66\u4E60\u3002"));
      if (status === "approved" && v.entry?.material) {
        box.append(
          row(
            line(node("span", "\u5B66\u4E60\u4EFB\u52A1"), datum(v.job), datum(v.entry.material.train_id)),
            datum(v.entry.material.context_summary)
          )
        );
      }
      if (status === "selected" && !stale && v.learnable) {
        if (v.training.length) {
          train.add(new Option("\u8BF7\u9009\u62E9\u8BAD\u7EC3\u9898", ""));
          for (const id of v.training) train.add(new Option(id, id));
          note.maxLength = 400;
          const a = node("label", "\u5173\u8054\u8BAD\u7EC3\u9898"), b = node("label", "\u5BA1\u6838\u6458\u8981");
          a.append(train);
          b.append(note);
          box.append(
            row(
              line(node("span", "\u5B66\u4E60\u4EFB\u52A1"), datum(v.job)),
              a,
              b,
              node(
                "p",
                "\u7ED3\u5408\u524D\u6587\u6982\u62EC\u7528\u6237\u9700\u6C42\u3001\u7ED3\u679C\u548C\u6539\u8FDB\u5EFA\u8BAE\u3002\u5B66\u4E60\u6A21\u578B\u4EC5\u63A5\u6536\u8BAD\u7EC3\u9898 ID\u3001\u8BC4\u4EF7\u548C\u6267\u884C\u5206\u7C7B\u53CA\u6B64\u6458\u8981\u3002\u4E0D\u8981\u586B\u5199\u8EAB\u4EFD\u3001\u94FE\u63A5\u6216\u539F\u6587\u3002"
              ),
              datum(JSON.stringify(v.signals))
            )
          );
          const approve = button("\u786E\u8BA4\u52A0\u5165\u5B66\u4E60", () => void sendReview("approve"), "button primary");
          approve.disabled = true;
          train.onchange = note.oninput = () => {
            approve.disabled = !note.value.trim() || !train.value;
          };
          actions.append(approve);
        } else
          box.append(
            node(
              "p",
              v.locked ? "\u5B66\u4E60\u4EFB\u52A1\u5DF2\u542F\u52A8\uFF0C\u6750\u6599\u5DF2\u9501\u5B9A\u3002" : "\u8BF7\u5728\u5B66\u4E60\u914D\u7F6E\u4E2D\u9009\u62E9\u53EF\u63A5\u6536\u8BE5\u6837\u672C\u7684\u5BA1\u6838\u4EFB\u52A1\u3002"
            )
          );
      }
      if (!(v.locked && status === "approved")) {
        if (v.learnable && (!status || stale))
          actions.append(button("\u9009\u4E3A\u6837\u672C", () => void sendReview("select"), "button primary"));
        if (status) actions.append(button("\u64A4\u9500\u9009\u62E9", () => void sendReview("restore")));
        if (status !== "ignored") actions.append(button("\u5FFD\u7565", () => void sendReview("ignore")));
      }
      box.append(actions);
    } catch (e) {
      if (seq === sampleRequest) {
        empty("sample-content", "\u65E0\u6CD5\u8BFB\u53D6\u6837\u672C");
        fail(e);
      }
    }
  }
  el("sample-search").onsubmit = (e) => {
    e.preventDefault();
    samplePage = 1;
    void samples();
  };
  sampleFilter.onchange = () => {
    samplePage = 1;
    void samples();
  };
  el("sample-prev").onclick = () => {
    samplePage--;
    void samples();
  };
  el("sample-next").onclick = () => {
    samplePage++;
    void samples();
  };
  el("sample-back").onclick = () => void samples();
  tab();
  void load();
})();
