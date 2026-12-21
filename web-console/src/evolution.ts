// SPDX-License-Identifier: AGPL-3.0-only
export {};
type Settings = {
  revision: number;
  assistant: string;
  owners: string[];
  job: string;
  analysis: boolean;
  learning: boolean;
  publish: boolean;
  rollback: boolean;
  hour: number;
  threshold: number;
  rounds: number;
  budget: number;
  high_cost: number;
};
type Scores = { attempts: number; deliveries: number; median_tokens: number | null };
type Report = { base: Scores; candidate: Scores; retain: boolean; reasons: string[] };
type Job = {
  id: string;
  assistant: string;
  skill: string;
  name: string;
  description: string;
  phase: string;
  rounds: number;
  max_rounds: number;
  max_tokens: number;
  charged: number;
  message: string;
  reason: string | string[];
  reports: Record<string, Report>;
  experience: unknown;
  revision: number;
  restore: boolean;
  auto_publish: boolean;
  auto_rollback: boolean;
  monitor?: { samples: number; status: string; restored_revision?: number; suspended?: boolean };
};
type Issue = {
  class: string;
  count: number;
  time: number;
  tokens: number | null;
  session: string;
  run: string;
};
type View = {
  reserved: number;
  settings: Settings;
  learning_status: "off" | "waiting_job" | "bound" | "unavailable";
  profiles: { id: string; name: string; model: string }[];
  busy: boolean;
  server_time: string;
  jobs: Job[];
  invalid_jobs: number;
  signals: {
    count: number;
    groups: Record<string, Issue>;
    checked?: number;
    last_page?: number;
    overflow?: number;
  };
  schedule?: { status: string; message: string; at: number };
};
type Account = { id: string; username: string; display_name: string };
type Skill = {
  id: string;
  revision: number;
  enabled: boolean;
  manifest: { name: string; description: string; scope: { kind: string; user_id?: string } };
};
const path = "/v1/management/evolution";
const auth = (window as unknown as { ExoAuth: { fetch: typeof fetch } }).ExoAuth;
async function api<T>(url: string, method = "GET", payload?: unknown): Promise<T> {
  const r = await auth.fetch(url, {
    method,
    headers: payload ? { "Content-Type": "application/json" } : {},
    body: payload ? JSON.stringify(payload) : undefined,
  });
  const data = await r.json().catch(() => null);
  if (!r.ok || data === null) throw Error(data?.error?.message || "服务暂时无法读取，请刷新后重试");
  return data;
}
const el = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;
const input = (id: string) => el<HTMLInputElement>(id);
const select = (id: string) => el<HTMLSelectElement>(id);
function node<K extends keyof HTMLElementTagNameMap>(tag: K, text = "", cls = "") {
  const n = document.createElement(tag);
  n.textContent = text;
  if (cls) n.className = cls;
  return n;
}
function datum(text: string) {
  const n = node("b", text);
  n.dataset.i18n = "off";
  return n;
}
function line(...items: HTMLElement[]) {
  const n = node("div", "", "line");
  n.append(...items);
  return n;
}
function row(...items: HTMLElement[]) {
  const n = node("div", "", "row");
  n.append(...items);
  return n;
}
function link(text: string, href: string) {
  const n = node("a", text);
  n.href = href;
  return n;
}
function button(text: string, click: () => void, cls = "button secondary") {
  const b = node("button", text, cls);
  b.type = "button";
  b.onclick = click;
  return b;
}
function empty(id: string, text: string) {
  el(id).replaceChildren(node("p", text, "empty"));
}
const fmt = (x: number | null | undefined) => (x == null ? "—" : x.toLocaleString("en-US"));
const time = (v?: number) => (v ? new Date(v).toLocaleString() : "—");
const labels: Record<string, string> = {
  like: "点赞",
  dislike: "点踩",
  failed: "执行失败",
  succeeded: "执行成功",
  recoverable: "待恢复",
  selected: "已选样本",
  approved: "已审核",
  ignored: "已忽略",
  positive_feedback: "用户正面反馈",
  strategy: "执行策略问题",
  model_failure: "模型调用失败",
  framework_failure: "框架或文件交付异常",
  tool_failure: "工具执行失败",
  budget_limit: "执行预算耗尽",
  output_present: "已有输出",
  incorrect: "结果错误",
  irrelevant: "偏离需求",
  incomplete: "内容不完整",
  poor_style: "表达不合适",
  other: "其他",
  ready: "等待启动",
  running: "执行中",
  admitted: "已预留预算",
  blocked: "待核对",
  waiting_samples: "等待更多样本",
  learning: "学习中",
  published: "已发布",
  pilot: "灰度观察",
  validated: "待发布",
  validation_rejected: "验证未通过",
  test_rejected: "留出测试未通过",
  pilot_rejected: "灰度未通过",
  unchanged: "经验未变化",
  exhausted: "已达轮数上限",
  awaiting_validation_review: "验证待审核",
  awaiting_test_review: "留出测试待审核",
  analyzed: "已分析",
  complete: "已处理",
  finished: "已结束",
  monitored: "已监控",
  unresolved: "工具结果未知",
  negative_feedback: "用户负面反馈",
  permission: "权限不足",
  outage: "服务不可用",
  repeated_correction: "重复修正参数",
  repeated_call: "重复调用",
  needs_diagnosis: "需查看追踪",
  missing_usage: "缺少用量",
  high_cost: "Token 消耗偏高",
  recovered: "工具失败后已恢复",
  manual_restore: "已手动回退",
  observing: "观察中",
  regression: "效果退化",
  train_feedback: "训练检查失败",
  candidate_delivery_failed: "候选交付失败",
  delivery_review_pending: "等待审核交付结果",
  unchanged_candidate: "经验未变化",
  attempt_token_ceiling: "单次消耗超限",
  delivery_token_ceiling: "交付成本超限",
  unrelated_experience_read: "无关任务读取了经验",
  experience_not_read_in_every_candidate_attempt: "候选经验未被正确读取",
};
const badge = (t: string) =>
  node(
    "span",
    labels[t] || t,
    "tag " +
      (t === "published" || t === "validated" || t === "complete"
        ? "on"
        : /rejected|blocked|regression/.test(t)
          ? "warn"
          : ""),
  );
function notice(text = "", error = false) {
  el("notice").textContent = text;
  el("notice").classList.toggle("error", error);
}
function fail(e: unknown) {
  notice(e instanceof Error ? e.message : "操作失败", true);
}
let data: View | undefined,
  owners = new Set<string>(),
  dirty = false,
  working = false,
  loading = false;
let accounts: Account[] = [],
  request = 0,
  timer = 0;
const names = new Map<string, string>();
const numbers = ["hour", "threshold", "rounds", "budget", "high_cost"] as const;
const switches = ["analysis", "learning", "publish", "rollback"] as const;
const tabs = Array.from(document.querySelectorAll<HTMLAnchorElement>(".tabs a"));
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
  el("dirty").textContent = value ? "尚未保存" : "";
  sync();
}
function sync() {
  if (!data) return;
  const profile = data.profiles.find((p) => p.id === select("assistant").value);
  el("model").textContent = profile?.model || "—";
  const task = data.jobs.find((j) => j.id === select("job").value);
  const ready = !!task && !!profile && task.assistant === profile.id;
  el("policy").replaceChildren();
  if (task)
    el("policy").append(
      line(node("span", "发布目标"), datum(task.skill)),
      line(
        node("span", "审核任务上限"),
        datum(fmt(task.max_rounds) + " / " + fmt(task.max_tokens) + " Token"),
      ),
    );
  input("threshold").max = ready && input("learning").checked && input("analysis").checked ? "8" : "1000";
  input("publish").disabled =
    (!ready || !task?.auto_publish || !input("learning").checked) && !input("publish").checked;
  el("prerequisite").textContent = ready
    ? task.auto_publish ? "任务策略允许自动发布。" : "该任务仅支持人工发布。"
    : select("job").value
      ? "已绑定的审核任务不可用，请重新选择或解除绑定。"
      : input("learning").checked
        ? "等待审核任务。请选择助理并绑定已审核任务，保存后按计划学习。等待期间不预留 Token。"
        : "可以先开启自动学习。绑定已审核任务后才会训练。";
  el<HTMLFieldSetElement>("fields").disabled = working || data.busy;
  input("analyze").disabled =
    dirty || working || data.busy || !data.settings.assistant || !data.settings.owners.length;
  input("refresh").disabled = working || loading;
}
function drawOwners() {
  el("selected").replaceChildren(
    ...Array.from(owners, (id) => {
      const b = button(
        (names.get(id) || id) + " ×",
        () => {
          owners.delete(id);
          drawOwners();
          mark();
        },
        "chip",
      );
      b.dataset.i18n = "off";
      return b;
    }),
  );
  el("accounts").replaceChildren(
    ...accounts.map((u) => {
      const l = node("label"),
        c = node("input");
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
    }),
  );
  if (!accounts.length) empty("accounts", "没有匹配的用户");
}
async function search() {
  const n = ++request;
  try {
    const r = await api<{ users: Account[] }>(
      "/v1/management/users?limit=20&search=" + encodeURIComponent(input("search").value.trim()),
    );
    if (n !== request) return;
    accounts = r.users;
    for (const a of accounts)
      names.set(
        a.id,
        a.display_name && a.display_name !== a.username ? a.display_name + " · " + a.username : a.username,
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
function showJobs(v: View, selected: string) {
  const assistant = select("assistant").value;
  const choices = v.jobs.filter((j) => j.assistant === assistant);
  const job = select("job");
  job.replaceChildren(new Option("未绑定", ""), ...choices.map((j) => new Option(j.id, j.id)));
  if (selected && !choices.some((j) => j.id === selected))
    job.add(new Option(selected, selected));
  job.value = selected;
  el("job-availability").textContent = !v.jobs.length
    ? v.invalid_jobs ? "部分审核任务配置无效，已隔离。" : "服务器尚未登记审核任务。可先配置自动分析。"
    : assistant && !choices.length ? "当前助理没有可绑定的审核任务。" : "";
}
function fill(v: View) {
  const c = v.settings;
  select("assistant").replaceChildren(
    new Option("选择助理", ""),
    ...v.profiles.map((p) => new Option(p.name, p.id)),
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
  const c: Settings = {
    ...data.settings,
    owners: [...owners],
    assistant: select("assistant").value,
    job: select("job").value,
  };
  for (const id of switches) c[id] = input(id).checked;
  for (const id of numbers) c[id] = Number(input(id).value);
  if (c.analysis && (!c.assistant || !owners.size)) return notice("请先选择助理和要分析的用户", true);
  if (c.publish && !data.settings.publish && !confirm("确认允许通过独立测试的经验自动发布到当前服务？"))
    return;
  if (
    c.learning && c.job &&
    (!data.settings.learning || c.job !== data.settings.job || c.assistant !== data.settings.assistant) &&
    !confirm("开启自动学习将按审核任务调用模型并消耗 Token，确认继续？")
  )
    return;
  working = true;
  sync();
  try {
    await api(path, "PUT", c);
    mark(false);
    await load("配置已保存");
  } catch (e) {
    fail(e);
  } finally {
    working = false;
    sync();
  }
};
async function act(action: string) {
  if (!data || working || data.busy) return;
  if (dirty) return notice("请先保存或撤销修改", true);
  const prompt: Record<string, string> = {
    run: "确认执行已审核任务并使用模型预算？",
    publish: "确认发布当前已验证的经验？",
    rollback: "确认恢复该任务发布前的经验版本？",
    monitor: "监控可能按已启用的策略回退或停用经验，确认继续？",
  };
  if (prompt[action] && !confirm(prompt[action])) return;
  working = true;
  sync();
  notice("正在处理，刷新页面可查看状态。");
  const c = data.settings;
  try {
    const result = await api<{ pending?: boolean }>(path + "/actions", "POST", {
      action,
      revision: c.revision,
      job: c.job,
    });
    await load(result.pending ? "正在处理，刷新页面可查看状态。" : "操作已完成");
  } catch (e) {
    await load();
    fail(e);
  } finally {
    working = false;
    sync();
  }
}
input("analyze").onclick = () => void act("analyze");
function scores(t: string, r: Scores) {
  return line(
    node("span", t),
    datum(r.deliveries + " / " + r.attempts),
    node("span", "Token 中位数"),
    datum(fmt(r.median_tokens)),
  );
}
function report(r: Report) {
  return row(scores("基线", r.base), scores("候选经验", r.candidate));
}
function draw(v: View) {
  const c = v.settings,
    g = v.signals,
    groups = Object.values(g.groups).sort((a, b) => b.count - a.count || b.time - a.time);
  const final = v.jobs.filter((j) => j.reports.test);
  const cost = v.jobs
    .filter((j) =>
      [
        "validated",
        "published",
        "test_rejected",
        "validation_rejected",
        "pilot_rejected",
        "exhausted",
        "unchanged",
        "pilot",
      ].includes(j.phase),
    )
    .reduce((n, j) => n + j.charged, 0);
  el("metrics").replaceChildren(
    ...[
      ["已分析任务", fmt(g.count)],
      ["问题分组", fmt(groups.length)],
      ["已发布任务", fmt(v.jobs.filter((j) => j.revision).length)],
      ["已结算 Token", fmt(cost)],
    ].map(([label, value]) => {
      const n = node("div", "", "tile");
      n.append(node("small", label), node("strong", value));
      return n;
    }),
  );
  el("server-time").textContent = v.server_time;
  el("reserved").textContent = fmt(v.reserved) + " / " + fmt(c.budget);
  const enabled = (on: boolean) => node("span", on ? "已开启" : "未开启", on ? "tag on" : "tag");
  const learning = v.learning_status === "waiting_job"
    ? node("span", "等待审核任务", "tag warn")
    : v.learning_status === "unavailable"
      ? node("span", "审核任务不可用", "tag warn")
      : enabled(c.learning);
  el("automation").replaceChildren(
    row(line(node("span", "自动分析"), enabled(c.analysis))),
    row(line(node("span", "自动学习"), learning)),
    row(line(node("span", "自动发布"), enabled(c.publish))),
  );
  el("last").replaceChildren(
    node("span", "上次定时执行"),
    document.createTextNode(" " + time(v.schedule?.at) + " "),
    badge(v.schedule?.status || "—"),
    node("span", v.schedule?.message || ""),
  );
  el("activity").textContent = v.busy ? "执行中" : "空闲";
  el("job-note").textContent = v.invalid_jobs
    ? "部分审核任务配置无效，已隔离。"
    : "仅执行服务器已审核的任务。运行中和待核对任务的额度含预留值。";
  el("recent").replaceChildren(...v.jobs.slice(0, 4).map((j) => row(line(datum(j.id), badge(j.phase)))));
  el("comparison").replaceChildren(
    ...final.map((j) => row(line(datum(j.id), badge(j.phase)), report(j.reports.test))),
  );
  if (!final.length) empty("comparison", "暂无留出测试结果。通过验证后将在这里显示交付率与 Token 消耗。");
  el("task-list").replaceChildren(
    ...v.jobs.map((j) => {
      const r = row(
        line(datum(j.id), badge(j.phase)),
        datum(j.description),
        line(node("span", "发布目标"), datum(j.skill)),
        line(
          node("span", "学习轮数"),
          datum(j.rounds + " / " + j.max_rounds),
          node("span", "已记账 / 上限"),
          datum(fmt(j.charged) + " / " + fmt(j.max_tokens) + " Token"),
        ),
      );
      const progress = node("progress");
      progress.max = j.max_tokens;
      progress.value = j.charged;
      r.append(progress);
      if (j.message) r.append(node("p", j.message, "warn"));
      for (const reason of [j.reason].flat().filter(Boolean))
        r.append(node("p", labels[reason] || reason, "warn"));
      for (const [k, val] of Object.entries(j.reports))
        r.append(node("b", k === "test" ? "留出测试" : "验证结果"), report(val));
      if (j.experience) {
        const d = node("details");
        d.append(node("summary", "查看候选经验"), node("pre", JSON.stringify(j.experience, null, 2)));
        r.append(d);
      }
      if (j.monitor)
        r.append(line(badge(j.monitor.status), node("span", "监控样本"), datum(fmt(j.monitor.samples))));
      if (j.monitor?.restored_revision)
        r.append(line(node("span", "已恢复版本"), datum(String(j.monitor.restored_revision))));
      else if (j.monitor?.suspended) r.append(badge("已停用"));
      const actions = node("div", "", "actions");
      if (j.id !== c.job)
        actions.append(
          button("选择任务", () => {
            if (dirty) return notice("请先保存或撤销修改", true);
            select("assistant").value = j.assistant;
            showJobs(v, j.id);
            input("publish").checked = false;
            mark();
            location.hash = "settings";
          }),
        );
      else if (!v.busy) {
        if (["ready", "learning", "awaiting_validation_review", "awaiting_test_review"].includes(j.phase))
          actions.append(button(j.phase === "ready" ? "立即学习" : "继续审核任务", () => void act("run")));
        if (["validated", "pilot"].includes(j.phase))
          actions.append(button("审核发布", () => void act("publish")));
        if (j.phase === "published" && !j.monitor?.suspended && !j.monitor?.restored_revision) {
          actions.append(button("检查效果", () => void act("monitor")));
          if (j.restore) actions.append(button("回退前版", () => void act("rollback")));
        }
      }
      r.append(actions);
      return r;
    }),
  );
  if (!v.jobs.length) {
    empty("recent", "尚未登记学习任务。");
    empty("task-list", "暂无任务。请先在服务端登记包含训练、验证和留出题的审核任务。");
  }
  el("cursor").replaceChildren(node("span", "上次分析"), document.createTextNode(" " + time(g.checked)));
  if (g.last_page === 100) el("cursor").append(node("span", "本批已满，可继续分析下一批。"));
  if (g.overflow) el("cursor").append(node("span", "分组已达上限，部分问题未列出。"));
  el("groups").replaceChildren(
    ...groups.map((i) =>
      row(
        line(node("b", labels[i.class] || i.class), badge("× " + fmt(i.count)), datum(time(i.time))),
        line(
          node("span", "最近一次用量"),
          datum(fmt(i.tokens) + " Token"),
          button("查看上下文", () => {
            openRun = i.run;
            location.hash = "samples";
          }),
          link("查看运行追踪", "/trace?" + new URLSearchParams({ session: i.session, run: i.run })),
        ),
      ),
    ),
  );
  if (!groups.length)
    empty(
      "groups",
      c.assistant && c.owners.length ? "当前范围暂无问题记录。" : "请先在学习配置中选择助理和用户。",
    );
}
async function library() {
  empty("skills", "正在读取经验库…");
  try {
    const skills = (await api<Skill[]>("/v1/capabilities")).filter(
      (s) => s.id.startsWith("skill:") && s.id.split(":").at(-1)?.startsWith("experience-"),
    );
    el("skills").replaceChildren(
      ...skills.map((s) => {
        const url = "/v1/capabilities/" + encodeURIComponent(s.id);
        const r = row(
          line(datum(s.manifest.name), badge(s.enabled ? "已启用" : "已停用"), datum("R" + s.revision)),
          datum(s.manifest.description),
          node("small", s.id),
        );
        const box = node("div");
        const view = button("内容与版本", async () => {
          try {
            const [p, versions] = await Promise.all([
              api<{ content: string; revision: number }>(url + "/skill-instructions"),
              api<{ revision: number; created_at: number; source_digest: string }[]>(url + "/versions"),
            ]);
            if (p.revision !== s.revision) throw Error("版本已变化，请刷新");
            box.replaceChildren(
              node("pre", p.content),
              ...versions.map((x) =>
                line(
                  datum("R" + x.revision),
                  datum(time(x.created_at)),
                  datum(x.source_digest?.slice(0, 12) || "—"),
                ),
              ),
            );
          } catch (e) {
            fail(e);
          }
        });
        const toggle = button(s.enabled ? "停用" : "启用", async () => {
          if (!confirm(s.enabled ? "确认停用这条经验？" : "确认启用这条经验？")) return;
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
      }),
    );
    if (!skills.length) empty("skills", "尚无已登记的经验技能。");
  } catch (e) {
    empty("skills", "无法读取经验库");
    fail(e);
  }
}
async function load(msg = "") {
  if (loading) return;
  loading = true;
  sync();
  try {
    const next = await api<View>(path);
    if (dirty && data && data.settings.revision !== next.settings.revision)
      throw Error("配置已被其他管理员修改，请撤销修改后刷新");
    data = next;
    if (!dirty) fill(next);
    else showJobs(next, select("job").value);
    draw(next);
    notice(msg);
    if (location.hash === "#settings" && !accounts.length) void search();
    if (location.hash === "#samples" && el("sample-review").hidden) void samples();
    if (location.hash === "#library") void library();
    el("service-label").textContent = "服务正常";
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
  if (
    !document.hidden &&
    !working &&
    !dirty &&
    (data?.busy || location.hash === "#jobs") &&
    !document.querySelector("#jobs details[open]")
  )
    void load();
}, 8000);
type Sample = {
  id: string;
  session: string;
  status: string;
  feedback: string | null;
  class: string;
  decision?: string;
  tokens: number | null;
  time: number;
};
type Detail = Sample & {
  job: string;
  locked: boolean;
  revision: number;
  version: number;
  fingerprint: string;
  learnable: boolean;
  signals: { cause: string; reason?: string };
  detail: string;
  turns: { prompt: string; answer: string }[];
  comparison?: string;
  tools: { tool: string; outcome: string }[];
  training: string[];
  entry?: { status: string; fingerprint: string; material?: { train_id: string; context_summary: string } };
};
const sampleUrl = path + "/samples";
let samplePage = 1,
  sampleRequest = 0,
  openRun = "",
  savingReview = false;
const sampleFilter = select("sample-filter"),
  sampleQuery = input("sample-query");
const sampleTags = (i: Sample) =>
  line(
    badge(i.status),
    ...(i.feedback ? [badge(i.feedback)] : []),
    ...(i.decision ? [badge(i.decision)] : []),
    datum(time(i.time)),
    datum(fmt(i.tokens) + " Token"),
  );
async function samples() {
  const seq = ++sampleRequest;
  el("sample-list").hidden = false;
  el("sample-review").hidden = true;
  el("sample-content").replaceChildren();
  el("sample-job").textContent = data?.settings.job || "未绑定学习任务";
  for (const id of ["sample-prev", "sample-next"]) input(id).disabled = true;
  el("sample-page").textContent = String(samplePage);
  if (!data?.settings.assistant || !data?.settings.owners.length) {
    empty("sample-rows", "请先在学习配置中选择助理和用户。");
    return;
  }
  empty("sample-rows", "正在加载样本…");
  try {
    const query = new URLSearchParams({
      filter: sampleFilter.value,
      q: sampleQuery.value.trim(),
      page: String(samplePage),
    });
    const v = await api<{ items: Sample[]; more: boolean; revision: number }>(sampleUrl + "?" + query);
    if (seq !== sampleRequest) return;
    if (v.revision !== data.settings.revision) throw Error("配置已变化，请刷新后重试");
    input("sample-prev").disabled = samplePage === 1;
    input("sample-next").disabled = !v.more;
    el("sample-rows").replaceChildren(
      ...v.items.map((i) =>
        row(
          sampleTags(i),
          line(
            datum(i.session),
            button("查看上下文", () => void inspectSample(i.id)),
          ),
        ),
      ),
    );
    if (!v.items.length) empty("sample-rows", "当前筛选条件下暂无样本。");
  } catch (e) {
    if (seq === sampleRequest) {
      empty("sample-rows", "无法读取样本");
      fail(e);
    }
  }
}
async function inspectSample(run: string) {
  const seq = ++sampleRequest;
  el("sample-list").hidden = true;
  el("sample-review").hidden = false;
  const box = el("sample-content");
  empty("sample-content", "正在加载样本…");
  try {
    const v = await api<Detail>(sampleUrl + "?" + new URLSearchParams({ run }));
    if (seq !== sampleRequest) return;
    if (v.revision !== data?.settings.revision) throw Error("配置已变化，请刷新后重试");
    const status = v.entry?.status;
    const stale = status && status !== "ignored" && v.entry?.fingerprint !== v.fingerprint;
    box.replaceChildren(
      sampleTags({ ...v, decision: status }),
      line(
        badge(v.signals.cause),
        link("查看运行追踪", "/trace?" + new URLSearchParams({ session: v.session, run })),
      ),
    );
    if (stale) box.append(node("p", "评价或上下文已变化，请重新选择并复核。", "warn"));
    if (v.signals.reason || v.detail) box.append(line(badge(v.signals.reason || "other"), datum(v.detail)));
    const history = node("details");
    history.append(node("summary", "查看前文"));
    if (v.turns.length > 1) box.append(history);
    for (const [idx, t] of v.turns.entries()) {
      const target = idx === v.turns.length - 1;
      const card = node("div", "", "excerpt" + (target ? " target" : ""));
      card.append(
        node("small", target ? "当前轮 · 用户" : "前文 · 用户"),
        datum(t.prompt),
        node("small", "助理"),
        datum(t.answer || "—"),
      );
      (target ? box : history).append(card);
    }
    if (v.tools.length)
      box.append(
        line(node("span", "工具回执"), datum(v.tools.map((t) => t.tool + " · " + t.outcome).join(" → "))),
      );
    if (v.comparison) box.append(row(node("h2", "相同提问的成功对照"), datum(v.comparison)));
    const actions = node("div", "", "actions");
    const train = node("select"),
      note = node("textarea");
    const sendReview = async (action: string) => {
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
          note: note.value,
        });
        if (seq !== sampleRequest) return;
        notice("审核记录已保存");
        if (action === "select") await inspectSample(run);
        else await samples();
      } catch (e) {
        fail(e);
      } finally {
        savingReview = false;
      }
    };
    if (!v.learnable) box.append(node("p", "仅供排查，不进入学习。"));
    if (status === "approved" && v.entry?.material) {
      box.append(
        row(
          line(node("span", "学习任务"), datum(v.job), datum(v.entry.material.train_id)),
          datum(v.entry.material.context_summary),
        ),
      );
    }
    if (status === "selected" && !stale && v.learnable) {
      if (v.training.length) {
        train.add(new Option("请选择训练题", ""));
        for (const id of v.training) train.add(new Option(id, id));
        note.maxLength = 400;
        const a = node("label", "关联训练题"),
          b = node("label", "审核摘要");
        a.append(train);
        b.append(note);
        box.append(
          row(
            line(node("span", "学习任务"), datum(v.job)),
            a,
            b,
            node(
              "p",
              "结合前文概括用户需求、结果和改进建议。学习模型仅接收训练题 ID、评价和执行分类及此摘要。不要填写身份、链接或原文。",
            ),
            datum(JSON.stringify(v.signals)),
          ),
        );
        const approve = button("确认加入学习", () => void sendReview("approve"), "button primary");
        approve.disabled = true;
        train.onchange = note.oninput = () => {
          approve.disabled = !note.value.trim() || !train.value;
        };
        actions.append(approve);
      } else
        box.append(
          node(
            "p",
            v.locked ? "学习任务已启动，材料已锁定。" : "请在学习配置中选择可接收该样本的审核任务。",
          ),
        );
    }
    if (!(v.locked && status === "approved")) {
      if (v.learnable && (!status || stale))
        actions.append(button("选为样本", () => void sendReview("select"), "button primary"));
      if (status) actions.append(button("撤销选择", () => void sendReview("restore")));
      if (status !== "ignored") actions.append(button("忽略", () => void sendReview("ignore")));
    }
    box.append(actions);
  } catch (e) {
    if (seq === sampleRequest) {
      empty("sample-content", "无法读取样本");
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
