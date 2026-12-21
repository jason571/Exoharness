"use strict";
(() => {
  // src/models.ts
  var state = {
    catalog: { providers: [], models: [], default_model: null, default_models: {} },
    selectedModel: null
  };
  var $ = (selector) => {
    const node = document.querySelector(selector);
    if (!node) throw new Error(`Missing UI element: ${selector}`);
    return node;
  };
  async function api(path, options = {}) {
    const headers = new Headers(options.headers);
    let body;
    if (options.body !== void 0) {
      headers.set("content-type", "application/json");
      body = JSON.stringify(options.body);
    }
    const response = await window.ExoAuth.fetch(path, {
      ...options,
      headers,
      body
    });
    const text = await response.text();
    let payload = null;
    if (text) {
      try {
        payload = JSON.parse(text);
      } catch {
        payload = text;
      }
    }
    if (!response.ok) {
      const message = typeof payload === "object" && payload && "error" in payload ? payload.error?.message : null;
      throw new Error(message || `${response.status} ${response.statusText}`);
    }
    return payload;
  }
  async function checkService() {
    try {
      await api("/health");
      $("#service-dot").classList.add("online");
      $("#service-label").textContent = "\u670D\u52A1\u5728\u7EBF";
    } catch {
      $("#service-dot").classList.add("offline");
      $("#service-label").textContent = "\u670D\u52A1\u4E0D\u53EF\u7528";
    }
  }
  function element(tag, className = "", text) {
    const node = document.createElement(tag);
    if (className) node.className = className;
    if (text !== void 0) node.textContent = text;
    return node;
  }
  function selectedType() {
    return $("#model-type").value;
  }
  function typeLabel(modelType) {
    return { llm: "LLM", tts: "TTS", asr: "ASR" }[modelType];
  }
  function providerNamed(name) {
    return state.catalog.providers.find((provider) => provider.name === name) || null;
  }
  function defaultNameFor(modelType) {
    return state.catalog.default_models?.[modelType] || (modelType === "llm" ? state.catalog.default_model : null) || null;
  }
  function effectiveModelEnabled(model) {
    return model.enabled && providerNamed(model.provider)?.enabled === true;
  }
  function actionButton(text, action, name, style = "ghost") {
    const button = element("button", `button ${style}`, text);
    button.type = "button";
    button.dataset.action = action;
    button.dataset.name = name;
    return button;
  }
  function configureOutputTokenField() {
    const applicable = selectedType() === "llm" && $("#provider-api").value === "openai_compatible";
    $("#provider-output-token-field").toggleAttribute("hidden", !applicable);
    $("#provider-output-token-parameter").disabled = !applicable;
  }
  function configureTtsProtocolFields(applyDefaults = false) {
    if (selectedType() !== "tts") return;
    const api2 = $("#provider-api").value;
    const speech = api2 === "openai_speech";
    $("#sample-rate-field").hidden = speech;
    for (const opt of Array.from($("#tts-audio-format").options))
      opt.hidden = speech && !["wav", "mp3"].includes(opt.value);
    const aliyunHttp = api2 === "aliyun_qwen_tts_http";
    const aliyunRealtime = api2 === "aliyun_qwen_audio_tts_websocket";
    $("#tts-language-field").toggleAttribute("hidden", !aliyunHttp);
    $("#tts-stream-fields").toggleAttribute("hidden", !(aliyunRealtime || speech));
    $("#tts-language-type").disabled = !aliyunHttp;
    $("#tts-audio-format").disabled = !(aliyunRealtime || speech);
    if (speech) {
      $("#tts-speaker-label").textContent = "\u97F3\u8272 ID";
      $("#tts-speaker-help").textContent = "\u586B\u5199\u8BED\u97F3\u670D\u52A1\u63D0\u4F9B\u7684\u97F3\u8272 ID";
      field("tts-speaker").value = mode.value === "local" ? "0" : "alloy";
      field("tts-profile-id").value = "voice-default";
      field("tts-audio-format").value = mode.value === "local" ? "wav" : "mp3";
      field("tts-sample-rate").disabled = true;
      return;
    }
    $("#tts-sample-rate").disabled = !aliyunRealtime;
    $("#tts-speaker-label").textContent = aliyunHttp || aliyunRealtime ? "\u97F3\u8272\uFF08voice\uFF09" : "\u97F3\u8272\uFF08Speaker\uFF09";
    $("#tts-speaker-help").textContent = aliyunHttp ? "\u4F8B\u5982 Cherry\uFF1B\u5C06\u4F5C\u4E3A input.voice \u53D1\u9001" : aliyunRealtime ? "\u4F8B\u5982 longanhuan_v3.6\uFF1B\u5C06\u4F5C\u4E3A parameters.voice \u53D1\u9001" : "\u706B\u5C71\u5F15\u64CE\u97F3\u8272\u6807\u8BC6";
    $("#connection-section-copy").textContent = aliyunHttp ? "\u8FDE\u63A5\u963F\u91CC\u4E91\u5343\u95EE TTS \u975E\u5B9E\u65F6 HTTP\uFF1B\u6574\u6BB5\u6587\u672C\u63D0\u4EA4\u540E\u4E0B\u8F7D\u5E76\u6301\u4E45\u5316\u6700\u7EC8\u97F3\u9891\u3002" : aliyunRealtime ? "\u8FDE\u63A5\u963F\u91CC\u4E91 Qwen-Audio TTS WebSocket\uFF1B\u5B9E\u65F6\u63A5\u6536\u4E8C\u8FDB\u5236\u97F3\u9891\u3002" : "\u8FDE\u63A5\u706B\u5C71\u5F15\u64CE TTS SSE \u670D\u52A1\uFF1BAPI Key \u4EC5\u5199\u5165\u672C\u673A\u5BC6\u94A5\u5B58\u50A8\u3002";
    $("#model-section-copy").textContent = aliyunHttp ? "\u6A21\u578B\u3001\u97F3\u8272\u4E0E\u8BED\u8A00\u5747\u53EF\u914D\u7F6E\uFF1Blanguage_type \u4F1A\u968F\u6BCF\u6B21\u5408\u6210\u53D1\u9001\u3002" : aliyunRealtime ? "\u6A21\u578B\u3001\u97F3\u8272\u3001\u683C\u5F0F\u4E0E\u91C7\u6837\u7387\u5747\u53EF\u914D\u7F6E\uFF1B\u97F3\u9891\u901A\u8FC7 WebSocket \u5B9E\u65F6\u63A5\u6536\u3002" : "Resource ID \u9009\u62E9\u8BED\u97F3\u6A21\u578B\uFF0CProfile ID \u6807\u8BC6\u58F0\u97F3\u89D2\u8272\uFF0CSpeaker \u6307\u5B9A\u5B9E\u9645\u97F3\u8272\u3002";
    $("#model-id-label").textContent = aliyunHttp || aliyunRealtime ? "\u6A21\u578B\u540D\u79F0" : "Resource ID";
    $("#model-id-help").textContent = aliyunHttp ? "\u4F8B\u5982 qwen3-tts-flash" : aliyunRealtime ? "\u4F8B\u5982 qwen-audio-3.0-tts-flash" : "\u4F8B\u5982 seed-tts-2.0";
    $("#provider-base-url-help").textContent = aliyunHttp ? "\u963F\u91CC\u4E91\u767E\u70BC\u591A\u6A21\u6001\u751F\u6210\u975E\u5B9E\u65F6 HTTP \u5730\u5740" : aliyunRealtime ? "\u963F\u91CC\u4E91\u767E\u70BC\u5B9E\u65F6\u8BED\u97F3\u5408\u6210 WebSocket \u5730\u5740\uFF08wss://\uFF09" : "\u706B\u5C71\u5F15\u64CE V3 Server-Sent Events \u5355\u5411\u6D41\u5F0F\u5730\u5740";
    if (!applyDefaults) return;
    if (aliyunHttp) {
      $("#provider-base-url").value = "https://dashscope.aliyuncs.com/api/v1/services/aigc/multimodal-generation/generation";
      $("#model-display-name").value = "qwen3-tts-flash";
      $("#tts-profile-id").value = "aliyun-qwen3-voice";
      $("#tts-speaker").value = "Cherry";
      $("#tts-language-type").value = "English";
    } else if (aliyunRealtime) {
      $("#provider-base-url").value = "wss://dashscope.aliyuncs.com/api-ws/v1/inference";
      $("#model-display-name").value = "qwen-audio-3.0-tts-flash";
      $("#tts-profile-id").value = "aliyun-qwen-audio-voice";
      $("#tts-speaker").value = "longanhuan_v3.6";
      $("#tts-audio-format").value = "mp3";
      $("#tts-sample-rate").value = "22050";
    } else {
      $("#provider-base-url").value = "https://openspeech.bytedance.com/api/v3/tts/unidirectional/sse";
      $("#model-display-name").value = "seed-tts-2.0";
      $("#tts-profile-id").value = "persona-nova";
      $("#tts-speaker").value = "zh_female_vv_uranus_bigtts";
    }
  }
  var types = ["llm", "asr", "tts"];
  var paths = {
    llm: "M5 18l-2 3V6a3 3 0 0 1 3-3h12a3 3 0 0 1 3 3v9a3 3 0 0 1-3 3H5ZM8 9h8M8 13h5",
    asr: "M3 10v4m4-9v14m5-17v20m5-15v10m4-7v4",
    tts: "M3 9h4l5-5v16l-5-5H3ZM16 8q4 4 0 8m3-11q6 7 0 14"
  };
  var titles = { llm: "\u5927\u8BED\u8A00\u6A21\u578B", asr: "\u8BED\u97F3\u8BC6\u522B", tts: "\u8BED\u97F3\u5408\u6210" };
  var protocols = { llm: "openai_compatible", asr: "openai_transcription", tts: "openai_speech" };
  var preset = "http://127.0.0.1:8820/v1";
  var editor = $("#model-editor");
  var form = $("#model-config-form");
  var field = (name) => $("#" + name);
  var mode = $("#model-mode");
  var protocol = $("#provider-api");
  var providerName = field("provider-name");
  var base = field("provider-base-url");
  var key = field("provider-api-key");
  var alias = field("model-name");
  var modelId = field("model-display-name");
  var kind = "all";
  var serial = 0;
  function localBase(url) {
    return /^https?:\/\/(127\.0\.0\.1|localhost|\[::1\]):[1-9]\d{0,4}\/v1\/?$/.test(url);
  }
  function isLocal(p) {
    return !!p && protocols[p.model_type] === p.api && localBase(p.base_url);
  }
  function selectFilter(filter) {
    kind = filter;
    field("model-search").value = "";
    renderModels();
  }
  function modelSummary(model, label) {
    return model.model_type === "llm" && providerNamed(model.provider)?.api === "openai_compatible" ? [label, model.thinking || "none", model.image_input && "Image", model.video_input && "Video"].filter(Boolean).join(" \xB7 ") : label;
  }
  function renderModels() {
    const summary = $("#default-model-summary"), list = $("#model-list");
    summary.replaceChildren();
    list.replaceChildren();
    for (const t of types) {
      const active = state.catalog.models.find((m) => m.name === defaultNameFor(t) && effectiveModelEnabled(m));
      const card = element("button", "mc-card");
      card.dataset.kind = t;
      card.setAttribute("aria-pressed", String(t === kind));
      const top = element("span", "mc-top"), icon = document.createElementNS("http://www.w3.org/2000/svg", "svg"), path = document.createElementNS(icon.namespaceURI, "path");
      icon.setAttribute("viewBox", "0 0 24 24");
      icon.setAttribute("aria-hidden", "true");
      path.setAttribute("d", paths[t]);
      icon.append(path);
      top.append(
        icon,
        element("b", "", typeLabel(t)),
        element("span", "", titles[t]),
        element("small", "", String(state.catalog.models.filter((m) => m.model_type === t).length))
      );
      card.append(
        top,
        element("strong", "", active?.model_id || "\u5C1A\u672A\u542F\u7528"),
        element("span", "mc-sub", active ? modelSummary(active, active.name) : "\u6DFB\u52A0\u6216\u5207\u6362\u6A21\u578B")
      );
      card.onclick = () => selectFilter(t);
      summary.append(card);
    }
    for (const btn of document.querySelectorAll("#model-filters button"))
      btn.setAttribute("aria-pressed", String(btn.dataset.kind === kind));
    const query = field("model-search").value.toLowerCase().trim();
    const rows = state.catalog.models.filter(
      (m) => (kind === "all" || m.model_type === kind) && [m.name, m.model_id, m.display_name, m.provider, m.model_type].some(
        (v) => v?.toLowerCase().includes(query)
      )
    );
    for (const m of rows) {
      const p = providerNamed(m.provider), local = isLocal(p), active = m.name === defaultNameFor(m.model_type) && effectiveModelEnabled(m);
      const row = element("div", "mc-row model-item");
      row.dataset.name = m.name;
      row.dataset.kind = m.model_type;
      const name = element("div", "mc-name"), desc = element("div", "mc-stack"), source = element("div", "mc-stack");
      desc.append(element("b", "", m.name), element("span", "mc-sub", modelSummary(m, m.model_id)));
      desc.title = m.name + " \xB7 " + m.model_id;
      name.append(element("span", "mc-tag", typeLabel(m.model_type)), desc);
      source.append(element("span", "", local ? "\u672C\u5730\u90E8\u7F72" : "API \u8C03\u7528"), element("span", "mc-sub", m.provider));
      source.title = p?.base_url || "";
      const actions = element("div", "mc-actions");
      const test = actionButton("\u6D4B\u8BD5", "model-test", m.name);
      if (!local && !effectiveModelEnabled(m)) {
        test.disabled = true;
        test.title = "\u8BF7\u5148\u542F\u7528\u8FDC\u7A0B\u6A21\u578B";
      }
      const use = actionButton("\u5207\u6362", "model-use", m.name);
      use.disabled = active;
      const remove = actionButton("\u5220\u9664", "model-delete", m.name);
      remove.disabled = active;
      if (active) remove.title = "\u8BF7\u5148\u5207\u6362\u5230\u5176\u4ED6\u914D\u7F6E";
      actions.append(test, use, actionButton("\u7F16\u8F91", "model-edit", m.name), remove);
      row.append(
        name,
        source,
        element("span", "mc-status" + (active ? " is-active" : ""), active ? "\u4F7F\u7528\u4E2D" : "\u5907\u7528"),
        actions
      );
      list.append(row);
    }
    if (!rows.length) list.append(element("div", "mc-empty", query ? "\u6CA1\u6709\u5339\u914D\u7684\u6A21\u578B" : "\u6682\u65E0\u914D\u7F6E"));
    $("#model-count").textContent = rows.length + " / " + state.catalog.models.length;
  }
  async function loadCatalog() {
    state.catalog = await api("/v1/model-catalog?versioned=true");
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
    return p && p.model_type === selectedType() && p.base_url === base.value.trim() && p.api === protocol.value ? p : null;
  }
  function connectionChanged() {
    clearDiscovery();
    const saved = matchingProvider()?.api_key_configured;
    const needsRotation = !saved && providerNamed(providerName.value.trim())?.api_key_configured;
    key.required = !!needsRotation || !saved && mode.value !== "local";
    key.placeholder = saved ? "\u7559\u7A7A\u4FDD\u7559\u5DF2\u4FDD\u5B58\u7684\u5BC6\u94A5" : key.required ? "\u8BF7\u8F93\u5165 API Key" : "\u53EF\u9009";
    $("#provider-api-key-help").textContent = saved ? "\u5BC6\u94A5\u5DF2\u4FDD\u5B58\uFF0C\u4E0D\u4F1A\u56DE\u663E" : needsRotation ? "\u63A5\u53E3\u5DF2\u53D8\u66F4\uFF0C\u8BF7\u4F7F\u7528\u65B0\u63A5\u53E3\u540D\u79F0\u6216\u91CD\u65B0\u586B\u5199\u5BC6\u94A5" : "\u8BA4\u8BC1\u7531\u6A21\u578B\u670D\u52A1\u51B3\u5B9A";
  }
  function prepare(model) {
    const t = selectedType(), local = mode.value === "local";
    const providers = state.catalog.providers.filter((p2) => p2.model_type === t && isLocal(p2) === local);
    const p = model ? providerNamed(model.provider) : local ? providers.find((p2) => p2.base_url === preset && p2.enabled) : void 0;
    $("#provider-names").replaceChildren(...providers.map((x) => new Option(x.name, x.name)));
    for (const o of Array.from(protocol.options))
      o.hidden = o.dataset.modelType !== t || local && o.value !== protocols[t];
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
      root.querySelectorAll("input,select").forEach((el) => el.disabled = !!root.hidden);
    }
    field("tts-profile-id").required = field("tts-speaker").required = t === "tts";
    field("model-context").value = String(model?.context_window ?? (local ? 32768 : 128e3));
    field("model-max-tokens").value = String(model?.max_tokens ?? 16384);
    field("model-temperature").value = String(model ? model.temperature ?? "" : 0.7);
    field("model-top-p").value = String(model ? model.top_p ?? "" : 0.9);
    field("model-top-k").value = String(model ? model.top_k ?? "" : 40);
    field("asr-duration").value = String(model?.max_recording_seconds ?? (local ? 30 : 120));
    field("model-enabled").checked = model?.enabled ?? false;
    $("#model-enabled-copy").textContent = "\u4FDD\u5B58\u540E\u8BBE\u4E3A\u5F53\u524D\u4F7F\u7528\u7684\u6A21\u578B";
    alias.value = model?.name || "";
    chooseProtocol(p, model);
  }
  function chooseProtocol(p, m) {
    const t = selectedType(), local = mode.value === "local";
    key.value = "";
    modelId.value = "";
    base.value = local ? preset : protocol.value === "anthropic" ? "https://api.anthropic.com/v1" : "https://api.openai.com/v1";
    field("provider-output-token-parameter").value = p?.output_token_parameter || "";
    $("#provider-base-url-help").textContent = local ? "\u586B\u5199\u670D\u52A1\u5668\u672C\u673A\u5730\u5740\uFF0C\u5305\u542B\u7AEF\u53E3\u548C /v1" : "\u586B\u5199\u670D\u52A1\u7684 API \u6839\u5730\u5740";
    $("#connection-section-copy").textContent = local ? "\u4F7F\u7528\u670D\u52A1\u5668\u4E0A\u5DF2\u542F\u52A8\u7684 OpenAI \u517C\u5BB9\u670D\u52A1" : "\u8FDE\u63A5\u6A21\u578B\u670D\u52A1";
    $("#model-section-copy").textContent = "\u540C\u7C7B\u6A21\u578B\u53EF\u4FDD\u5B58\u591A\u5957\u914D\u7F6E";
    $("#model-id-label").textContent = "\u6A21\u578B ID";
    $("#model-id-help").textContent = "\u586B\u5199\u670D\u52A1\u5B9E\u9645\u4F7F\u7528\u7684\u6A21\u578B\u6807\u8BC6";
    modelId.placeholder = t === "llm" ? "gpt-5.1" : t === "asr" ? "whisper-1" : "tts-1";
    const thinking = $("#model-thinking");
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
      const legacy = new Option("\u65E7\u914D\u7F6E\uFF0C\u8BF7\u91CD\u65B0\u9009\u62E9", "");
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
  function openEditor(m) {
    form.reset();
    state.selectedModel = m?.name || null;
    $("#editor-message").textContent = "";
    $("#model-form-title").textContent = m ? "\u7F16\u8F91\u6A21\u578B\u914D\u7F6E" : "\u6DFB\u52A0\u6A21\u578B\u914D\u7F6E";
    field("model-type").value = m?.model_type || (kind === "all" ? "llm" : kind);
    field("model-type").disabled = alias.readOnly = !!m;
    mode.value = m ? !isLocal(providerNamed(m.provider)) ? "api" : "local" : "local";
    prepare(m);
    editor.showModal();
    editor.scrollTop = 0;
  }
  async function discover() {
    clearDiscovery();
    const id = serial, t = selectedType(), button = field("discover-models"), status = $("#discovery-status");
    button.disabled = true;
    status.textContent = "\u6B63\u5728\u8BFB\u53D6\u2026";
    try {
      const result = await api("/v1/model-configuration/discover", {
        method: "POST",
        body: {
          base_url: base.value.trim(),
          provider: matchingProvider()?.name,
          api_key: key.value.trim() || null,
          voices: t === "tts"
        }
      });
      if (id !== serial) return;
      const found = result.models.filter((m) => !m.model_type || m.model_type === t);
      status.textContent = found.length ? "\u9009\u62E9\u4E0B\u65B9\u6A21\u578B\u586B\u5165\u914D\u7F6E" : "\u672A\u627E\u5230\u540C\u7C7B\u6A21\u578B\uFF0C\u53EF\u624B\u52A8\u586B\u5199";
      const pick = (v) => {
        modelId.value = v;
        if (!alias.value) alias.value = v;
        $("#voice-options-list").replaceChildren();
        $("#voice-options").replaceChildren();
        if (t === "tts" && (!result.voice_model || result.voice_model === v)) {
          for (const voice of result.voices) {
            const label = [voice.id, voice.name].filter(Boolean).join(" \xB7 ");
            $("#voice-options").append(new Option(label, voice.id));
            const b = element("button", "mc-choice", label);
            b.type = "button";
            b.onclick = () => field("tts-speaker").value = voice.id;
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
      if (id === serial) status.textContent = error instanceof Error ? error.message : "\u8BFB\u53D6\u5931\u8D25";
    } finally {
      if (id === serial) button.disabled = false;
    }
  }
  function optionalNumber(selector) {
    const value = $(selector).value.trim();
    return value ? Number(value) : null;
  }
  async function saveConfiguration(event) {
    event.preventDefault();
    const modelType = selectedType();
    const identifier = $("#model-name").value.trim();
    const modelId2 = $("#model-display-name").value.trim();
    const apiKey = $("#provider-api-key").value.trim();
    const providerName2 = $("#provider-name").value.trim();
    const provider = providerNamed(providerName2);
    if (!identifier || !modelId2 || !providerName2) throw new Error("\u8BF7\u586B\u5199\u63A5\u53E3\u540D\u79F0\u3001\u914D\u7F6E\u540D\u79F0\u548C\u6A21\u578B ID");
    if (provider && provider.model_type !== modelType) throw new Error("\u63A5\u53E3\u540D\u79F0\u5DF2\u88AB\u53E6\u4E00\u79CD\u6A21\u578B\u7C7B\u578B\u4F7F\u7528");
    const previous = state.catalog.models.find((m) => m.name === identifier);
    if (previous && state.selectedModel !== identifier) throw new Error("\u8BF7\u4F7F\u7528\u4E0D\u540C\u7684\u914D\u7F6E\u540D\u79F0");
    if (mode.value === "local" && !localBase(base.value.trim()))
      throw new Error("\u586B\u5199\u670D\u52A1\u5668\u672C\u673A\u5730\u5740\uFF0C\u5305\u542B\u7AEF\u53E3\u548C /v1");
    const shared = state.catalog.models.filter((m) => m.provider === providerName2 && m.name !== identifier);
    if (provider && shared.length && (!matchingProvider() || apiKey || (provider.output_token_parameter || "") !== field("provider-output-token-parameter").value || !provider.enabled)) {
      if (!window.confirm("\u4FEE\u6539\u5171\u4EAB\u63A5\u53E3\u4F1A\u5F71\u54CD\u4EE5\u4E0B\u914D\u7F6E\n" + shared.map((m) => m.name).join(", "))) return;
    }
    const enabled = $("#model-enabled").checked;
    await api("/v1/model-configuration", {
      method: "POST",
      body: {
        actor: "web-console",
        expected_revision: state.catalog.revision,
        api_key: apiKey || null,
        provider: {
          name: providerName2,
          model_type: modelType,
          api: $("#provider-api").value,
          output_token_parameter: modelType === "llm" && $("#provider-api").value === "openai_compatible" ? $("#provider-output-token-parameter").value || null : null,
          base_url: $("#provider-base-url").value.trim(),
          secret_env: provider?.secret_env ?? null,
          api_key_configured: provider?.api_key_configured || Boolean(apiKey),
          enabled: true
        },
        model: {
          name: identifier,
          model_id: modelId2,
          display_name: previous && previous.display_name !== previous.model_id ? previous.display_name : modelId2,
          ...modelType === "asr" ? { max_recording_seconds: Number(field("asr-duration").value) } : {},
          provider: providerName2,
          model_type: modelType,
          context_window: modelType === "llm" ? Number($("#model-context").value) : 1,
          max_tokens: modelType === "llm" ? Number($("#model-max-tokens").value) : 1,
          ...modelType === "llm" && protocol.value === "openai_compatible" ? {
            image_input: field("model-image-input").checked,
            video_input: field("model-video-input").checked,
            image_transport: field("model-image-transport").value === "multipart" ? "multipart" : "signed_url"
          } : {},
          thinking: modelType === "llm" ? $("#model-thinking").value : "none",
          temperature: modelType === "llm" ? optionalNumber("#model-temperature") : null,
          top_p: modelType === "llm" ? optionalNumber("#model-top-p") : null,
          top_k: modelType === "llm" ? optionalNumber("#model-top-k") : null,
          tts: modelType === "tts" ? {
            profile_id: $("#tts-profile-id").value.trim(),
            speaker: $("#tts-speaker").value.trim(),
            language_type: $("#provider-api").value === "aliyun_qwen_tts_http" ? $("#tts-language-type").value : null,
            audio_format: ["openai_speech", "aliyun_qwen_audio_tts_websocket"].includes(protocol.value) ? $("#tts-audio-format").value : null,
            sample_rate: $("#provider-api").value === "aliyun_qwen_audio_tts_websocket" ? Number($("#tts-sample-rate").value) : null
          } : null,
          enabled
        }
      }
    });
    editor.close();
    selectFilter(modelType);
    await loadCatalog();
    showToast(enabled ? "\u5DF2\u4FDD\u5B58\u5E76\u5207\u6362" : "\u914D\u7F6E\u5DF2\u4FDD\u5B58");
  }
  async function modelAction(event) {
    const target = event.target;
    const button = target.closest("button[data-action]");
    const item = target.closest(".model-item[data-name]");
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
      button.textContent = "\u6D4B\u8BD5\u4E2D\u2026";
      try {
        const result = await api(`/v1/models/${encodeURIComponent(model.name)}/test`, {
          method: "POST",
          body: { actor: "web-console", confirm: true, local: isLocal(providerNamed(model.provider)) }
        });
        showToast(
          model.model_type === "asr" ? "ASR \u8F6C\u5F55\u63A5\u53E3\u901A\u8FC7\uFF1B\u8BC6\u522B\u6548\u679C\u8BF7\u5230\u5BF9\u8BDD\u9875\u9762\u5F55\u97F3\u6D4B\u8BD5" : `${typeLabel(model.model_type || "llm")} \u6D4B\u8BD5\u901A\u8FC7\uFF1A${result.model.name} \xB7 ${result.model.provider}/${result.model.model_id}`
        );
      } finally {
        button.disabled = false;
        button.textContent = "\u6D4B\u8BD5";
      }
      return;
    }
    const remove = button.dataset.action === "model-delete";
    if (!window.confirm(
      (remove ? "\u5220\u9664\u914D\u7F6E" : "\u5207\u6362\u5F53\u524D\u6A21\u578B") + " \xB7 " + typeLabel(model.model_type) + " \xB7 " + name + "?"
    ))
      return;
    button.disabled = true;
    try {
      await api("/v1/models/" + encodeURIComponent(name) + (remove ? "" : "/default"), {
        method: remove ? "DELETE" : "PUT",
        body: { confirm: true, actor: "web-console", expected_revision: state.catalog.revision }
      });
      await loadCatalog();
      showToast(remove ? "\u914D\u7F6E\u5DF2\u5220\u9664" : "\u5DF2\u5207\u6362\u5F53\u524D\u6A21\u578B");
    } finally {
      button.disabled = false;
    }
  }
  var toastTimer = null;
  function showToast(message, error = false) {
    const toast = $("#toast");
    toast.textContent = message;
    toast.classList.toggle("error", error);
    toast.classList.add("visible");
    if (toastTimer !== null) window.clearTimeout(toastTimer);
    toastTimer = window.setTimeout(() => toast.classList.remove("visible"), 5e3);
  }
  function guarded(handler) {
    return async (event) => {
      try {
        await handler(event);
      } catch (error) {
        showToast(error instanceof Error ? error.message : String(error), true);
      }
    };
  }
  form.onsubmit = async (e) => {
    e.preventDefault();
    const btn = $(".save-configuration");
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
    if (editor.open) return;
    key.value = "";
    clearDiscovery();
  };
  $("#model-list").addEventListener(
    "click",
    guarded((e) => modelAction(e))
  );
  $("#model-search").oninput = renderModels;
  for (const b of document.querySelectorAll("#model-filters button"))
    b.onclick = () => selectFilter(b.dataset.kind);
  field("model-type").onchange = () => prepare();
  mode.onchange = () => {
    const original = state.catalog.models.find((m) => m.name === state.selectedModel);
    const name = alias.value;
    prepare(
      original && isLocal(providerNamed(original.provider)) === (mode.value === "local") ? original : void 0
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
        state.catalog.models.find((m) => m.name === state.selectedModel && m.provider === p.name)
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
  void loadCatalog().catch((err) => $("#model-list").textContent = err.message);
  function setupEmbedding() {
    const form2 = $("#embedding-form");
    const fields = $("#embedding-fields");
    const mode2 = $("#embedding-mode");
    const device = $("#embedding-device");
    const gpu = $("#embedding-gpu");
    const directory = $("#embedding-directory");
    const endpoint = $("#embedding-endpoint");
    const model = $("#embedding-model");
    const key2 = $("#embedding-key");
    const clear = $("#embedding-clear");
    const result = $("#embedding-result");
    const reload = $("#embedding-reload");
    const path = "/v1/embedding-configuration";
    let current;
    function renderMode() {
      for (const field2 of form2.querySelectorAll("[data-embedding-mode]")) {
        field2.hidden = field2.dataset.embeddingMode !== mode2.value;
        field2.querySelectorAll("input,select").forEach((input) => input.disabled = Boolean(field2.hidden));
      }
      gpu.disabled = mode2.value !== "local" || device.value !== "gpu";
      $("#embedding-gpu-field").hidden = gpu.disabled;
      const reuse = mode2.value === "api" && current?.api_key_configured && current.saved_api?.endpoint === endpoint.value.trim();
      $("#embedding-clear-field").hidden = !reuse;
      if (!reuse) clear.checked = false;
      if (clear.checked) key2.value = "";
      key2.disabled = mode2.value !== "api" || clear.checked;
      key2.placeholder = reuse ? "\u5DF2\u4FDD\u5B58\uFF0C\u7559\u7A7A\u4FDD\u7559\u73B0\u6709\u5BC6\u94A5" : "\u53EF\u9009";
    }
    function display(view) {
      current = view;
      const p = view.provider;
      mode2.value = p.mode;
      directory.value = p.mode === "local" ? p.directory : view.default_directory;
      device.value = p.mode === "local" ? p.device : "cpu";
      gpu.value = String(p.mode === "local" ? p.gpu_id : 0);
      model.value = view.saved_api?.model ?? "";
      endpoint.value = view.saved_api?.endpoint ?? "";
      key2.value = "";
      clear.checked = false;
      const localName = p.mode === "local" && p.directory === view.default_directory ? "BGE-large-zh-v1.5" : directory.value.split("/").filter(Boolean).pop();
      $("#embedding-current").textContent = p.mode === "api" ? p.model + " \xB7 API" : !p.directory ? "\u672A\u914D\u7F6E" : localName + " \xB7 " + (p.device === "gpu" ? "GPU " + p.gpu_id : "CPU");
      renderMode();
    }
    async function perform(action) {
      if (reload.disabled || action !== "load" && (!current || !form2.reportValidity())) return;
      const provider = mode2.value === "local" ? {
        mode: "local",
        directory: directory.value.trim(),
        device: device.value === "gpu" ? "gpu" : "cpu",
        gpu_id: device.value === "gpu" ? Number(gpu.value) : 0
      } : { mode: "api", endpoint: endpoint.value.trim(), model: model.value.trim() };
      const body = {
        expected_revision: current?.revision,
        provider,
        api_key: provider.mode === "api" ? key2.value.trim() || void 0 : void 0,
        clear_key: provider.mode === "api" && clear.checked
      };
      fields.disabled = reload.disabled = true;
      result.dataset.state = "";
      $("#embedding-time").textContent = "";
      result.textContent = action === "load" ? "\u8BFB\u53D6\u914D\u7F6E\u4E2D" : "\u6B63\u5728\u9A8C\u8BC1\u5411\u91CF\u6A21\u578B\u2026";
      try {
        const view = action === "load" ? await api(path) : await api(path + (action === "test" ? "/test" : ""), {
          method: action === "test" ? "POST" : "PUT",
          body
        });
        if (action !== "test") display(view);
        result.textContent = action === "load" ? view.ready ? "\u5F53\u524D\u914D\u7F6E\u5DF2\u52A0\u8F7D" : "\u5F53\u524D\u6A21\u578B\u5C1A\u672A\u5C31\u7EEA\uFF0C\u8BF7\u6D4B\u8BD5\u8FDE\u63A5" : action === "test" ? "\u6D4B\u8BD5\u901A\u8FC7\uFF0C\u672A\u66F4\u6539\u5F53\u524D\u914D\u7F6E" : "\u5DF2\u9A8C\u8BC1\u5E76\u4FDD\u5B58\uFF0C\u65B0\u8BF7\u6C42\u5C06\u4F7F\u7528\u6B64\u914D\u7F6E";
        result.dataset.state = action === "load" && !view.ready ? "" : "ok";
        if (view.probe_ms !== void 0) $("#embedding-time").textContent = "1024 D \xB7 " + view.probe_ms + " ms";
      } catch (e) {
        result.dataset.state = "error";
        result.textContent = e instanceof Error ? e.message : String(e);
        if (!current) $("#embedding-current").textContent = "\u914D\u7F6E\u8BFB\u53D6\u5931\u8D25";
      } finally {
        fields.disabled = !current;
        reload.disabled = false;
      }
    }
    form2.addEventListener("input", () => {
      result.dataset.state = "";
      result.textContent = "\u5C1A\u672A\u4FDD\u5B58";
      $("#embedding-time").textContent = "";
    });
    mode2.addEventListener("change", renderMode);
    device.addEventListener("change", renderMode);
    endpoint.addEventListener("input", () => {
      key2.value = "";
      renderMode();
    });
    clear.addEventListener("change", renderMode);
    form2.addEventListener("submit", (event) => {
      event.preventDefault();
      void perform("save");
    });
    $("#embedding-test").addEventListener("click", () => void perform("test"));
    reload.addEventListener("click", () => void perform("load"));
    void perform("load");
  }
  if (document.querySelector("#embedding-panel")) setupEmbedding();
})();
