// Copyright (C) 2026 Jason Yang <flyangqn@gmail.com>
// SPDX-License-Identifier: AGPL-3.0-only
// Commercial licensing: contact flyangqn@gmail.com.

type ModelType = "llm" | "tts" | "asr";
type ModelApi =
  | "openai_compatible"
  | "anthropic"
  | "volcengine_tts_sse"
  | "aliyun_qwen_tts_http"
  | "aliyun_qwen_audio_tts_websocket"
  | "openai_speech"
  | "openai_transcription";

interface ModelProvider {
  name: string;
  model_type: ModelType;
  api: ModelApi;
  output_token_parameter?: "max_tokens" | "max_completion_tokens" | "omit" | null;
  base_url: string;
  secret_env: string | null;
  api_key_configured: boolean;
  enabled: boolean;
}

interface TtsModelSettings {
  profile_id: string;
  speaker: string;
  language_type?: string | null;
  audio_format?: string | null;
  sample_rate?: number | null;
}

interface ConfiguredModel {
  max_recording_seconds?: number;
  name: string;
  model_id: string;
  display_name: string;
  provider: string;
  model_type: ModelType;
  context_window: number;
  max_tokens: number;
  image_input?: boolean;
  video_input?: boolean;
  image_transport?: "signed_url" | "multipart";
  thinking: "none" | "low" | "medium" | "high" | "xhigh" | "openai" | "anthropic" | "qwen";
  temperature?: number | null;
  top_p?: number | null;
  top_k?: number | null;
  tts?: TtsModelSettings | null;
  enabled: boolean;
}

interface ModelCatalog {
  revision?: number;
  providers: ModelProvider[];
  models: ConfiguredModel[];
  default_model: string | null;
  default_models?: Partial<Record<ModelType, string>>;
}

interface ApiOptions extends Omit<RequestInit, "body"> {
  body?: unknown;
}

const state: {
  catalog: ModelCatalog;
  selectedModel: string | null;
} = {
  catalog: { providers: [], models: [], default_model: null, default_models: {} },
  selectedModel: null,
};

const $ = <T extends Element = HTMLElement>(selector: string): T => {
  const node = document.querySelector<T>(selector);
  if (!node) throw new Error(`Missing UI element: ${selector}`);
  return node;
};

async function api<T = unknown>(path: string, options: ApiOptions = {}): Promise<T> {
  const headers = new Headers(options.headers);
  let body: BodyInit | undefined;
  if (options.body !== undefined) {
    headers.set("content-type", "application/json");
    body = JSON.stringify(options.body);
  }
  const response = await (window as unknown as { ExoAuth: { fetch: typeof fetch } }).ExoAuth.fetch(path, {
    ...options,
    headers,
    body,
  });
  const text = await response.text();
  let payload: unknown = null;
  if (text) {
    try {
      payload = JSON.parse(text);
    } catch {
      payload = text;
    }
  }
  if (!response.ok) {
    const message =
      typeof payload === "object" && payload && "error" in payload
        ? (payload as { error?: { message?: string } }).error?.message
        : null;
    throw new Error(message || `${response.status} ${response.statusText}`);
  }
  return payload as T;
}

async function checkService(): Promise<void> {
  try {
    await api("/health");
    $("#service-dot").classList.add("online");
    $("#service-label").textContent = "服务在线";
  } catch {
    $("#service-dot").classList.add("offline");
    $("#service-label").textContent = "服务不可用";
  }
}

function element<K extends keyof HTMLElementTagNameMap>(
  tag: K,
  className = "",
  text?: string,
): HTMLElementTagNameMap[K] {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function selectedType(): ModelType {
  return $<HTMLSelectElement>("#model-type").value as ModelType;
}

function typeLabel(modelType: ModelType): string {
  return { llm: "LLM", tts: "TTS", asr: "ASR" }[modelType];
}

function providerNamed(name: string): ModelProvider | null {
  return state.catalog.providers.find((provider) => provider.name === name) || null;
}

function defaultNameFor(modelType: ModelType): string | null {
  return (
    state.catalog.default_models?.[modelType] ||
    (modelType === "llm" ? state.catalog.default_model : null) ||
    null
  );
}

function effectiveModelEnabled(model: ConfiguredModel): boolean {
  return model.enabled && providerNamed(model.provider)?.enabled === true;
}

function actionButton(text: string, action: string, name: string, style = "ghost"): HTMLButtonElement {
  const button = element("button", `button ${style}`, text);
  button.type = "button";
  button.dataset.action = action;
  button.dataset.name = name;
  return button;
}

function configureOutputTokenField(): void {
  const applicable =
    selectedType() === "llm" && $<HTMLSelectElement>("#provider-api").value === "openai_compatible";
  $("#provider-output-token-field").toggleAttribute("hidden", !applicable);
  $<HTMLSelectElement>("#provider-output-token-parameter").disabled = !applicable;
}

function configureTtsProtocolFields(applyDefaults = false): void {
  if (selectedType() !== "tts") return;
  const api = $<HTMLSelectElement>("#provider-api").value as ModelApi;
  const speech = api === "openai_speech";
  $("#sample-rate-field").hidden = speech;
  for (const opt of Array.from($<HTMLSelectElement>("#tts-audio-format").options))
    opt.hidden = speech && !["wav", "mp3"].includes(opt.value);
  const aliyunHttp = api === "aliyun_qwen_tts_http";
  const aliyunRealtime = api === "aliyun_qwen_audio_tts_websocket";
  $("#tts-language-field").toggleAttribute("hidden", !aliyunHttp);
  $("#tts-stream-fields").toggleAttribute("hidden", !(aliyunRealtime || speech));
  $<HTMLSelectElement>("#tts-language-type").disabled = !aliyunHttp;
  $<HTMLSelectElement>("#tts-audio-format").disabled = !(aliyunRealtime || speech);
  if (speech) {
    $("#tts-speaker-label").textContent = "音色 ID";
    $("#tts-speaker-help").textContent = "填写语音服务提供的音色 ID";
    field("tts-speaker").value = mode.value === "local" ? "0" : "alloy";
    field("tts-profile-id").value = "voice-default";
    field("tts-audio-format").value = mode.value === "local" ? "wav" : "mp3";
    field("tts-sample-rate").disabled = true;
    return;
  }
  $<HTMLInputElement>("#tts-sample-rate").disabled = !aliyunRealtime;
  $("#tts-speaker-label").textContent = aliyunHttp || aliyunRealtime ? "音色（voice）" : "音色（Speaker）";
  $("#tts-speaker-help").textContent = aliyunHttp
    ? "例如 Cherry；将作为 input.voice 发送"
    : aliyunRealtime
      ? "例如 longanhuan_v3.6；将作为 parameters.voice 发送"
      : "火山引擎音色标识";
  $("#connection-section-copy").textContent = aliyunHttp
    ? "连接阿里云千问 TTS 非实时 HTTP；整段文本提交后下载并持久化最终音频。"
    : aliyunRealtime
      ? "连接阿里云 Qwen-Audio TTS WebSocket；实时接收二进制音频。"
      : "连接火山引擎 TTS SSE 服务；API Key 仅写入本机密钥存储。";
  $("#model-section-copy").textContent = aliyunHttp
    ? "模型、音色与语言均可配置；language_type 会随每次合成发送。"
    : aliyunRealtime
      ? "模型、音色、格式与采样率均可配置；音频通过 WebSocket 实时接收。"
      : "Resource ID 选择语音模型，Profile ID 标识声音角色，Speaker 指定实际音色。";
  $("#model-id-label").textContent = aliyunHttp || aliyunRealtime ? "模型名称" : "Resource ID";
  $("#model-id-help").textContent = aliyunHttp
    ? "例如 qwen3-tts-flash"
    : aliyunRealtime
      ? "例如 qwen-audio-3.0-tts-flash"
      : "例如 seed-tts-2.0";
  $("#provider-base-url-help").textContent = aliyunHttp
    ? "阿里云百炼多模态生成非实时 HTTP 地址"
    : aliyunRealtime
      ? "阿里云百炼实时语音合成 WebSocket 地址（wss://）"
      : "火山引擎 V3 Server-Sent Events 单向流式地址";
  if (!applyDefaults) return;
  if (aliyunHttp) {
    $<HTMLInputElement>("#provider-base-url").value =
      "https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation";
    $<HTMLInputElement>("#model-display-name").value = "qwen3-tts-flash";
    $<HTMLInputElement>("#tts-profile-id").value = "aliyun-qwen3-voice";
    $<HTMLInputElement>("#tts-speaker").value = "Cherry";
    $<HTMLSelectElement>("#tts-language-type").value = "English";
  } else if (aliyunRealtime) {
    $<HTMLInputElement>("#provider-base-url").value = "wss://dashscope.aliyuncs.com/api-ws/v1/inference";
    $<HTMLInputElement>("#model-display-name").value = "qwen-audio-3.0-tts-flash";
    $<HTMLInputElement>("#tts-profile-id").value = "aliyun-qwen-audio-voice";
    $<HTMLInputElement>("#tts-speaker").value = "longanhuan_v3.6";
    $<HTMLSelectElement>("#tts-audio-format").value = "mp3";
    $<HTMLInputElement>("#tts-sample-rate").value = "22050";
  } else {
    $<HTMLInputElement>("#provider-base-url").value =
      "https://openspeech.bytedance.com/api/v3/tts/unidirectional/sse";
    $<HTMLInputElement>("#model-display-name").value = "seed-tts-2.0";
    $<HTMLInputElement>("#tts-profile-id").value = "persona-nova";
    $<HTMLInputElement>("#tts-speaker").value = "zh_female_vv_uranus_bigtts";
  }
}

const types: ModelType[] = ["llm", "asr", "tts"];
const paths = {
  llm: "M5 18l-2 3V6a3 3 0 0 1 3-3h12a3 3 0 0 1 3 3v9a3 3 0 0 1-3 3H5ZM8 9h8M8 13h5",
  asr: "M3 10v4m4-9v14m5-17v20m5-15v10m4-7v4",
  tts: "M3 9h4l5-5v16l-5-5H3ZM16 8q4 4 0 8m3-11q6 7 0 14",
};
const titles = { llm: "大语言模型", asr: "语音识别", tts: "语音合成" };
const protocols = { llm: "openai_compatible", asr: "openai_transcription", tts: "openai_speech" };
const preset = "http://127.0.0.1:8820/v1";
const editor = $<HTMLDialogElement>("#model-editor");
const form = $<HTMLFormElement>("#model-config-form");
const field = (name: string) => $<HTMLInputElement>("#" + name);
const mode = $<HTMLSelectElement>("#model-mode");
const protocol = $<HTMLSelectElement>("#provider-api");
const providerName = field("provider-name"),
  base = field("provider-base-url"),
  key = field("provider-api-key");
const alias = field("model-name"),
  modelId = field("model-display-name");
let kind: ModelType | "all" = "all",
  serial = 0;
function localBase(url: string): boolean {
  return /^https?:\/\/(127\.0\.0\.1|localhost|\[::1\]):[1-9]\d{0,4}\/v1\/?$/.test(url);
}
function isLocal(p?: ModelProvider | null) {
  return !!p && protocols[p.model_type] === p.api && localBase(p.base_url);
}
function selectFilter(filter: typeof kind) {
  kind = filter;
  field("model-search").value = "";
  renderModels();
}
function modelSummary(model: ConfiguredModel, label: string) {
  return model.model_type === "llm" && providerNamed(model.provider)?.api === "openai_compatible"
    ? [label, model.thinking || "none", model.image_input && "Image", model.video_input && "Video"].filter(Boolean).join(" · ")
    : label;
}
function renderModels() {
  const summary = $("#default-model-summary"),
    list = $("#model-list");
  summary.replaceChildren();
  list.replaceChildren();
  for (const t of types) {
    const active = state.catalog.models.find((m) => m.name === defaultNameFor(t) && effectiveModelEnabled(m));
    const card = element("button", "mc-card");
    card.dataset.kind = t;
    card.setAttribute("aria-pressed", String(t === kind));
    const top = element("span", "mc-top"),
      icon = document.createElementNS("http://www.w3.org/2000/svg", "svg"),
      path = document.createElementNS(icon.namespaceURI, "path");
    icon.setAttribute("viewBox", "0 0 24 24");
    icon.setAttribute("aria-hidden", "true");
    path.setAttribute("d", paths[t]);
    icon.append(path);
    top.append(
      icon,
      element("b", "", typeLabel(t)),
      element("span", "", titles[t]),
      element("small", "", String(state.catalog.models.filter((m) => m.model_type === t).length)),
    );
    card.append(
      top,
      element("strong", "", active?.model_id || "尚未启用"),
      element("span", "mc-sub", active ? modelSummary(active, active.name) : "添加或切换模型"),
    );
    card.onclick = () => selectFilter(t);
    summary.append(card);
  }
  for (const btn of document.querySelectorAll<HTMLElement>("#model-filters button"))
    btn.setAttribute("aria-pressed", String(btn.dataset.kind === kind));
  const query = field("model-search").value.toLowerCase().trim();
  const rows = state.catalog.models.filter(
    (m) =>
      (kind === "all" || m.model_type === kind) &&
      [m.name, m.model_id, m.display_name, m.provider, m.model_type].some((v) =>
        v?.toLowerCase().includes(query),
      ),
  );
  for (const m of rows) {
    const p = providerNamed(m.provider),
      local = isLocal(p),
      active = m.name === defaultNameFor(m.model_type) && effectiveModelEnabled(m);
    const row = element("div", "mc-row model-item");
    row.dataset.name = m.name;
    row.dataset.kind = m.model_type;
    const name = element("div", "mc-name"),
      desc = element("div", "mc-stack"),
      source = element("div", "mc-stack");
    desc.append(element("b", "", m.name), element("span", "mc-sub", modelSummary(m, m.model_id)));
    desc.title = m.name + " · " + m.model_id;
    name.append(element("span", "mc-tag", typeLabel(m.model_type)), desc);
    source.append(element("span", "", local ? "本地部署" : "API 调用"), element("span", "mc-sub", m.provider));
    source.title = p?.base_url || "";
    const actions = element("div", "mc-actions");
    const test = actionButton("测试", "model-test", m.name);
    if (!local && !effectiveModelEnabled(m)) {
      test.disabled = true;
      test.title = "请先启用远程模型";
    }
    const use = actionButton("切换", "model-use", m.name);
    use.disabled = active;
    const remove = actionButton("删除", "model-delete", m.name);
    remove.disabled = active;
    if (active) remove.title = "请先切换到其他配置";
    actions.append(test, use, actionButton("编辑", "model-edit", m.name), remove);
    row.append(
      name,
      source,
      element("span", "mc-status" + (active ? " is-active" : ""), active ? "使用中" : "备用"),
      actions,
    );
    list.append(row);
  }
  if (!rows.length) list.append(element("div", "mc-empty", query ? "没有匹配的模型" : "暂无配置"));
  $("#model-count").textContent = rows.length + " / " + state.catalog.models.length;
}
async function loadCatalog() {
  state.catalog = await api<ModelCatalog>("/v1/model-catalog?versioned=true");
  renderModels();
  field("new-model").disabled = false;
}
function clearDiscovery() {
  serial++;
  $("#discovery-status").textContent = "";
  field("discover-models").disabled = false;
  for (const id of ["discovered-options", "voice-options", "voice-options-list"]) $("#" + id).replaceChildren();
}
function matchingProvider() {
  const p = providerNamed(providerName.value.trim());
  return p && p.model_type === selectedType() && p.base_url === base.value.trim() && p.api === protocol.value
    ? p
    : null;
}
function connectionChanged() {
  clearDiscovery();
  const saved = matchingProvider()?.api_key_configured;
  const needsRotation = !saved && providerNamed(providerName.value.trim())?.api_key_configured;

  key.required = !!needsRotation || (!saved && mode.value !== "local");
  key.placeholder = saved ? "留空保留已保存的密钥" : key.required ? "请输入 API Key" : "可选";
  $("#provider-api-key-help").textContent = saved
    ? "密钥已保存，不会回显"
    : needsRotation
      ? "接口已变更，请使用新接口名称或重新填写密钥"
      : "认证由模型服务决定";
}
function prepare(model?: ConfiguredModel) {
  const t = selectedType(),
    local = mode.value === "local";
  const providers = state.catalog.providers.filter((p) => p.model_type === t && isLocal(p) === local);
  const p = model
    ? providerNamed(model.provider)
    : local
      ? providers.find((p) => p.base_url === preset && p.enabled)
      : undefined;
  $("#provider-names").replaceChildren(...providers.map((x) => new Option(x.name, x.name)));
  for (const o of Array.from(protocol.options))
    o.hidden = o.dataset.modelType !== t || (local && o.value !== protocols[t]);
  protocol.value = p?.api || protocols[t];
  protocol.disabled = local;
  const prefix = (local ? "local-" : "api-") + t;
  let name = prefix;
  for (let i = 2; providerNamed(name); i++) name = prefix + "-" + i;
  providerName.value = p?.name || name;
  $("#local-discovery").hidden = !local;
  $("#tts-model-fields").hidden = t !== "tts";
  $("#llm-advanced-fields").hidden = t !== "llm";
  $("#asr-duration-field").hidden = t !== "asr";
  for (const group of ["llm-advanced-fields", "tts-model-fields", "asr-duration-field"]) {
    const root = $("#" + group);
    root.querySelectorAll<HTMLInputElement>("input,select").forEach((el) => (el.disabled = !!root.hidden));
  }
  field("tts-profile-id").required = field("tts-speaker").required = t === "tts";
  field("model-context").value = String(model?.context_window ?? (local ? 32768 : 128000));
  field("model-max-tokens").value = String(model?.max_tokens ?? 16384);
  field("model-temperature").value = String(model ? (model.temperature ?? "") : 0.7);
  field("model-top-p").value = String(model ? (model.top_p ?? "") : 0.9);
  field("model-top-k").value = String(model ? (model.top_k ?? "") : 40);
  field("asr-duration").value = String(model?.max_recording_seconds ?? (local ? 30 : 120));
  field("model-enabled").checked = model?.enabled ?? false;
  $("#model-enabled-copy").textContent = "保存后设为当前使用的模型";
  alias.value = model?.name || "";
  chooseProtocol(p, model);
}
function chooseProtocol(p?: ModelProvider | null, m?: ConfiguredModel) {
  const t = selectedType(),
    local = mode.value === "local";
  key.value = "";
  modelId.value = "";
  base.value = local
    ? preset
    : protocol.value === "anthropic"
      ? "https://api.anthropic.com/v1"
      : "https://api.openai.com/v1";
  field("provider-output-token-parameter").value = p?.output_token_parameter || "";
  $("#provider-base-url-help").textContent = local
    ? "填写服务器本机地址，包含端口和 /v1"
    : "填写服务的 API 根地址";
  $("#connection-section-copy").textContent = local ? "使用服务器上已启动的 OpenAI 兼容服务" : "连接模型服务";
  $("#model-section-copy").textContent = "同类模型可保存多套配置";
  $("#model-id-label").textContent = "模型 ID";
  $("#model-id-help").textContent = "填写服务实际使用的模型标识";
  modelId.placeholder = t === "llm" ? "gpt-5.1" : t === "asr" ? "whisper-1" : "tts-1";
  const thinking = $<HTMLSelectElement>("#model-thinking");
  const compatible = t === "llm" && protocol.value === "openai_compatible";
  $("#thinking-field").hidden = !compatible;
  thinking.disabled = !compatible;
  $("#visual-inputs").hidden = !compatible;
  field("model-image-input").checked = compatible && m?.image_input === true;
  field("model-video-input").checked = compatible && m?.video_input === true;
  field("model-image-transport").value = compatible && m?.image_transport === "multipart" ? "multipart" : "signed_url";
  thinking.querySelector("[data-legacy]")?.remove();
  const effort = m?.thinking ?? "none";
  if (compatible && !Array.from(thinking.options).some((o) => o.value === effort)) {
    const legacy = new Option("旧配置，请重新选择", "");
    legacy.dataset.legacy = "true";
    legacy.disabled = true;
    thinking.add(legacy);
    thinking.value = "";
  } else {
    thinking.value = compatible ? effort : "none";
  }
  configureOutputTokenField();
  configureTtsProtocolFields(true);
  if (p) base.value = p.base_url;
  if (m) modelId.value = m.model_id;
  if (m?.tts) {
    field("tts-profile-id").value = m.tts.profile_id;
    field("tts-speaker").value = m.tts.speaker;
    field("tts-language-type").value = m.tts.language_type || "Auto";
    field("tts-audio-format").value = m.tts.audio_format || "mp3";
    field("tts-sample-rate").value = String(m.tts.sample_rate ?? 22050);
  }
  connectionChanged();
}
function openEditor(m?: ConfiguredModel) {
  form.reset();
  state.selectedModel = m?.name || null;
  $("#editor-message").textContent = "";
  $("#model-form-title").textContent = m ? "编辑模型配置" : "添加模型配置";
  field("model-type").value = m?.model_type || (kind === "all" ? "llm" : kind);
  field("model-type").disabled = alias.readOnly = !!m;
  mode.value = m ? (!isLocal(providerNamed(m.provider)) ? "api" : "local") : "local";
  prepare(m);
  editor.showModal();
  editor.scrollTop = 0;
}
type Discovery = {
  models: { id: string; model_type?: ModelType }[];
  voices: { id: string; name?: string }[];
  voice_model?: string;
};
async function discover() {
  clearDiscovery();
  const id = serial,
    t = selectedType(),
    button = field("discover-models"),
    status = $("#discovery-status");
  button.disabled = true;
  status.textContent = "正在读取…";
  try {
    const result = await api<Discovery>("/v1/model-configuration/discover", {
      method: "POST",
      body: {
        base_url: base.value.trim(),
        provider: matchingProvider()?.name,
        api_key: key.value.trim() || null,
        voices: t === "tts",
      },
    });
    if (id !== serial) return;
    const found = result.models.filter((m) => !m.model_type || m.model_type === t);
    status.textContent = found.length ? "选择下方模型填入配置" : "未找到同类模型，可手动填写";
    const pick = (v: string) => {
      modelId.value = v;
      if (!alias.value) alias.value = v;
      $("#voice-options-list").replaceChildren();
      $("#voice-options").replaceChildren();
      if (t === "tts" && (!result.voice_model || result.voice_model === v)) {
        for (const voice of result.voices) {
          const label = [voice.id, voice.name].filter(Boolean).join(" · ");
          $("#voice-options").append(new Option(label, voice.id));
          const b = element("button", "mc-choice", label);
          b.type = "button";
          b.onclick = () => (field("tts-speaker").value = voice.id);
          $("#voice-options-list").append(b);
        }
      }
    };
    for (const option of found) {
      const b = element("button", "mc-choice", option.id);
      b.type = "button";
      b.onclick = () => pick(option.id);
      $("#discovered-options").append(b);
    }
    if (found.some((m) => m.id === modelId.value)) pick(modelId.value);
    else if (found.length === 1 && !modelId.value) pick(found[0].id);
  } catch (error) {
    if (id === serial) status.textContent = error instanceof Error ? error.message : "读取失败";
  } finally {
    if (id === serial) button.disabled = false;
  }
}
function optionalNumber(selector: string): number | null {
  const value = $<HTMLInputElement>(selector).value.trim();
  return value ? Number(value) : null;
}

async function saveConfiguration(event: SubmitEvent): Promise<void> {
  event.preventDefault();
  const modelType = selectedType();
  const identifier = $<HTMLInputElement>("#model-name").value.trim();
  const modelId = $<HTMLInputElement>("#model-display-name").value.trim();
  const apiKey = $<HTMLInputElement>("#provider-api-key").value.trim();
  const providerName = $<HTMLInputElement>("#provider-name").value.trim();
  const provider = providerNamed(providerName);
  if (!identifier || !modelId || !providerName) throw new Error("请填写接口名称、配置名称和模型 ID");
  if (provider && provider.model_type !== modelType) throw new Error("接口名称已被另一种模型类型使用");
  const previous = state.catalog.models.find((m) => m.name === identifier);
  if (previous && state.selectedModel !== identifier) throw new Error("请使用不同的配置名称");
  if (mode.value === "local" && !localBase(base.value.trim()))
    throw new Error("填写服务器本机地址，包含端口和 /v1");
  const shared = state.catalog.models.filter((m) => m.provider === providerName && m.name !== identifier);
  if (
    provider &&
    shared.length &&
    (!matchingProvider() ||
      apiKey ||
      (provider.output_token_parameter || "") !== field("provider-output-token-parameter").value ||
      !provider.enabled)
  ) {
    if (!window.confirm("修改共享接口会影响以下配置\n" + shared.map((m) => m.name).join(", "))) return;
  }
  const enabled = $<HTMLInputElement>("#model-enabled").checked;
  await api("/v1/model-configuration", {
    method: "POST",
    body: {
      actor: "web-console",
      expected_revision: state.catalog.revision,
      api_key: apiKey || null,
      provider: {
        name: providerName,
        model_type: modelType,
        api: $<HTMLSelectElement>("#provider-api").value,
        output_token_parameter:
          modelType === "llm" && $<HTMLSelectElement>("#provider-api").value === "openai_compatible"
            ? $<HTMLSelectElement>("#provider-output-token-parameter").value || null
            : null,
        base_url: $<HTMLInputElement>("#provider-base-url").value.trim(),
        secret_env: provider?.secret_env ?? null,
        api_key_configured: provider?.api_key_configured || Boolean(apiKey),
        enabled: true,
      },
      model: {
        name: identifier,
        model_id: modelId,
        display_name: previous && previous.display_name !== previous.model_id ? previous.display_name : modelId,
        ...(modelType === "asr" ? { max_recording_seconds: Number(field("asr-duration").value) } : {}),
        provider: providerName,
        model_type: modelType,
        context_window: modelType === "llm" ? Number($<HTMLInputElement>("#model-context").value) : 1,
        max_tokens: modelType === "llm" ? Number($<HTMLInputElement>("#model-max-tokens").value) : 1,
        ...(modelType === "llm" && protocol.value === "openai_compatible" ? {
          image_input: field("model-image-input").checked,
          video_input: field("model-video-input").checked,
          image_transport: field("model-image-transport").value === "multipart" ? "multipart" as const : "signed_url" as const,
        } : {}),
        thinking: modelType === "llm" ? $<HTMLSelectElement>("#model-thinking").value : "none",
        temperature: modelType === "llm" ? optionalNumber("#model-temperature") : null,
        top_p: modelType === "llm" ? optionalNumber("#model-top-p") : null,
        top_k: modelType === "llm" ? optionalNumber("#model-top-k") : null,
        tts:
          modelType === "tts"
            ? {
                profile_id: $<HTMLInputElement>("#tts-profile-id").value.trim(),
                speaker: $<HTMLInputElement>("#tts-speaker").value.trim(),
                language_type:
                  $<HTMLSelectElement>("#provider-api").value === "aliyun_qwen_tts_http"
                    ? $<HTMLSelectElement>("#tts-language-type").value
                    : null,
                audio_format: ["openai_speech", "aliyun_qwen_audio_tts_websocket"].includes(protocol.value)
                  ? $<HTMLSelectElement>("#tts-audio-format").value
                  : null,
                sample_rate:
                  $<HTMLSelectElement>("#provider-api").value === "aliyun_qwen_audio_tts_websocket"
                    ? Number($<HTMLInputElement>("#tts-sample-rate").value)
                    : null,
              }
            : null,
        enabled,
      },
    },
  });
  editor.close();
  selectFilter(modelType);
  await loadCatalog();
  showToast(enabled ? "已保存并切换" : "配置已保存");
}
async function modelAction(event: MouseEvent | KeyboardEvent): Promise<void> {
  const target = event.target as Element;
  const button = target.closest<HTMLButtonElement>("button[data-action]");
  const item = target.closest<HTMLElement>(".model-item[data-name]");
  const name = button?.dataset.name || item?.dataset.name;
  if (!name) return;
  const model = state.catalog.models.find((entry) => entry.name === name);
  if (!model) return;
  if (!button || button.dataset.action === "model-edit") {
    openEditor(model);
    return;
  }
  if (button.dataset.action === "model-test") {
    button.disabled = true;
    button.textContent = "测试中…";
    try {
      const result = await api<{
        model: { name: string; provider: string; model_id: string; model_type?: ModelType };
      }>(`/v1/models/${encodeURIComponent(model.name)}/test`, {
        method: "POST",
        body: { actor: "web-console", confirm: true, local: isLocal(providerNamed(model.provider)) },
      });
      showToast(
        model.model_type === "asr"
          ? "ASR 转录接口通过；识别效果请到对话页面录音测试"
          : `${typeLabel(model.model_type || "llm")} 测试通过：${result.model.name} · ${result.model.provider}/${result.model.model_id}`,
      );
    } finally {
      button.disabled = false;
      button.textContent = "测试";
    }
    return;
  }
  const remove = button.dataset.action === "model-delete";
  if (
    !window.confirm(
      (remove ? "删除配置" : "切换当前模型") + " · " + typeLabel(model.model_type) + " · " + name + "?",
    )
  )
    return;
  button.disabled = true;
  try {
    await api("/v1/models/" + encodeURIComponent(name) + (remove ? "" : "/default"), {
      method: remove ? "DELETE" : "PUT",
      body: { confirm: true, actor: "web-console", expected_revision: state.catalog.revision },
    });
    await loadCatalog();
    showToast(remove ? "配置已删除" : "已切换当前模型");
  } finally {
    button.disabled = false;
  }
}
let toastTimer: number | null = null;
function showToast(message: string, error = false): void {
  const toast = $("#toast");
  toast.textContent = message;
  toast.classList.toggle("error", error);
  toast.classList.add("visible");
  if (toastTimer !== null) window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => toast.classList.remove("visible"), 5000);
}

function guarded<T extends Event>(handler: (event: T) => Promise<void> | void): (event: T) => Promise<void> {
  return async (event: T) => {
    try {
      await handler(event);
    } catch (error) {
      showToast(error instanceof Error ? error.message : String(error), true);
    }
  };
}

form.onsubmit = async (e) => {
  e.preventDefault();
  const btn = $<HTMLButtonElement>(".save-configuration");
  if (btn.disabled) return;
  $("#editor-message").textContent = "";
  btn.disabled = true;
  try {
    await saveConfiguration(e);
  } catch (err) {
    const message = err instanceof Error ? err.message : String(err);
    if (editor.open) $("#editor-message").textContent = message;
    else showToast(message, true);
  } finally {
    btn.disabled = false;
  }
};
$("#new-model").onclick = () => openEditor();
$("#cancel-editor").onclick = $("#close-editor").onclick = () => editor.close();
editor.onclose = () => {
  // The close event is queued and can arrive after a new profile has opened.
  if (editor.open) return;
  key.value = "";
  clearDiscovery();
};
$("#model-list").addEventListener(
  "click",
  guarded((e: MouseEvent) => modelAction(e)),
);
$("#model-search").oninput = renderModels;
for (const b of document.querySelectorAll<HTMLElement>("#model-filters button"))
  b.onclick = () => selectFilter(b.dataset.kind as typeof kind);
field("model-type").onchange = () => prepare();
mode.onchange = () => {
  const original = state.catalog.models.find((m) => m.name === state.selectedModel);
  const name = alias.value;
  prepare(
    original && isLocal(providerNamed(original.provider)) === (mode.value === "local") ? original : undefined,
  );
  alias.value = name;
};
protocol.onchange = () => chooseProtocol();
providerName.oninput = () => {
  key.value = "";
  connectionChanged();
};
providerName.onchange = () => {
  const p = providerNamed(providerName.value.trim());
  if (p?.model_type === selectedType() && isLocal(p) === (mode.value === "local")) {
    protocol.value = p.api;
    chooseProtocol(
      p,
      state.catalog.models.find((m) => m.name === state.selectedModel && m.provider === p.name),
    );
  }
};
base.oninput = () => {
  key.value = "";
  connectionChanged();
};
key.oninput = clearDiscovery;
$("#discover-models").onclick = discover;
void checkService();
void loadCatalog().catch((err) => ($("#model-list").textContent = err.message));
type EmbeddingProvider =
  | { mode: "local"; directory: string; device: "cpu" | "gpu"; gpu_id: number }
  | { mode: "api"; endpoint: string; model: string };
interface EmbeddingView {
  provider: EmbeddingProvider;
  default_directory: string;
  api_key_configured: boolean;
  saved_api?: Extract<EmbeddingProvider, { mode: "api" }> | null;
  revision: number;
  ready: boolean;
  probe_ms?: number;
}

function setupEmbedding(): void {
  const form = $<HTMLFormElement>("#embedding-form");
  const fields = $<HTMLFieldSetElement>("#embedding-fields");
  const mode = $<HTMLSelectElement>("#embedding-mode");
  const device = $<HTMLSelectElement>("#embedding-device");
  const gpu = $<HTMLInputElement>("#embedding-gpu");
  const directory = $<HTMLInputElement>("#embedding-directory");
  const endpoint = $<HTMLInputElement>("#embedding-endpoint");
  const model = $<HTMLInputElement>("#embedding-model");
  const key = $<HTMLInputElement>("#embedding-key");
  const clear = $<HTMLInputElement>("#embedding-clear");
  const result = $("#embedding-result");
  const reload = $<HTMLButtonElement>("#embedding-reload");
  const path = "/v1/embedding-configuration";
  let current: EmbeddingView | undefined;

  function renderMode(): void {
    for (const field of form.querySelectorAll<HTMLElement>("[data-embedding-mode]")) {
      field.hidden = field.dataset.embeddingMode !== mode.value;
      field
        .querySelectorAll<HTMLInputElement | HTMLSelectElement>("input,select")
        .forEach((input) => (input.disabled = Boolean(field.hidden)));
    }
    gpu.disabled = mode.value !== "local" || device.value !== "gpu";
    $("#embedding-gpu-field").hidden = gpu.disabled;
    const reuse =
      mode.value === "api" &&
      current?.api_key_configured &&
      current.saved_api?.endpoint === endpoint.value.trim();
    $("#embedding-clear-field").hidden = !reuse;
    if (!reuse) clear.checked = false;
    if (clear.checked) key.value = "";
    key.disabled = mode.value !== "api" || clear.checked;
    key.placeholder = reuse ? "已保存，留空保留现有密钥" : "可选";
  }
  function display(view: EmbeddingView): void {
    current = view;
    const p = view.provider;
    mode.value = p.mode;
    directory.value = p.mode === "local" ? p.directory : view.default_directory;
    device.value = p.mode === "local" ? p.device : "cpu";
    gpu.value = String(p.mode === "local" ? p.gpu_id : 0);
    model.value = view.saved_api?.model ?? "";
    endpoint.value = view.saved_api?.endpoint ?? "";
    key.value = "";
    clear.checked = false;
    const localName =
      p.mode === "local" && p.directory === view.default_directory
        ? "BGE-large-zh-v1.5"
        : directory.value.split("/").filter(Boolean).pop();
    $("#embedding-current").textContent =
      p.mode === "api"
        ? p.model + " · API"
        : !p.directory
          ? "未配置"
          : localName + " · " + (p.device === "gpu" ? "GPU " + p.gpu_id : "CPU");
    renderMode();
  }
  async function perform(action: "load" | "test" | "save"): Promise<void> {
    if (reload.disabled || (action !== "load" && (!current || !form.reportValidity()))) return;
    const provider: EmbeddingProvider =
      mode.value === "local"
        ? {
            mode: "local",
            directory: directory.value.trim(),
            device: device.value === "gpu" ? "gpu" : "cpu",
            gpu_id: device.value === "gpu" ? Number(gpu.value) : 0,
          }
        : { mode: "api", endpoint: endpoint.value.trim(), model: model.value.trim() };
    const body = {
      expected_revision: current?.revision,
      provider,
      api_key: provider.mode === "api" ? key.value.trim() || undefined : undefined,
      clear_key: provider.mode === "api" && clear.checked,
    };
    fields.disabled = reload.disabled = true;
    result.dataset.state = "";
    $("#embedding-time").textContent = "";
    result.textContent = action === "load" ? "读取配置中" : "正在验证向量模型…";
    try {
      const view =
        action === "load"
          ? await api<EmbeddingView>(path)
          : await api<EmbeddingView>(path + (action === "test" ? "/test" : ""), {
              method: action === "test" ? "POST" : "PUT",
              body,
            });
      if (action !== "test") display(view);
      result.textContent =
        action === "load"
          ? view.ready
            ? "当前配置已加载"
            : "当前模型尚未就绪，请测试连接"
          : action === "test"
            ? "测试通过，未更改当前配置"
            : "已验证并保存，新请求将使用此配置";
      result.dataset.state = action === "load" && !view.ready ? "" : "ok";
      if (view.probe_ms !== undefined) $("#embedding-time").textContent = "1024 D · " + view.probe_ms + " ms";
    } catch (e) {
      result.dataset.state = "error";
      result.textContent = e instanceof Error ? e.message : String(e);
      if (!current) $("#embedding-current").textContent = "配置读取失败";
    } finally {
      fields.disabled = !current;
      reload.disabled = false;
    }
  }
  form.addEventListener("input", () => {
    result.dataset.state = "";
    result.textContent = "尚未保存";
    $("#embedding-time").textContent = "";
  });
  mode.addEventListener("change", renderMode);
  device.addEventListener("change", renderMode);
  endpoint.addEventListener("input", () => {
    key.value = "";
    renderMode();
  });
  clear.addEventListener("change", renderMode);
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    void perform("save");
  });
  $("#embedding-test").addEventListener("click", () => void perform("test"));
  reload.addEventListener("click", () => void perform("load"));
  void perform("load");
}
if (document.querySelector("#embedding-panel")) setupEmbedding();
