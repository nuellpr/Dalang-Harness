/* Harness Desktop GUI — frontend */
(() => {
  "use strict";

  const $ = (sel, root = document) => root.querySelector(sel);
  const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));
  const esc = (s) =>
    String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

  // ---------- Icons / stages ----------
  const STAGES = {
    thinking: { label: "Berpikir", glyph: "✻", frames: ["✢", "✳", "✶", "✻", "✽", "✻", "✶", "✳"], color: "var(--gold)" },
    writing: { label: "Menulis", glyph: "✎", frames: ["✎", "✏", "✎", "✏"], color: "var(--gold)" },
    installing: { label: "Install", glyph: "⬇", frames: ["⬇▁", "⬇▂", "⬇▃", "⬇▄", "⬇▅", "⬇▆", "⬇▇", "⬇█"], color: "var(--terra)" },
    reading: { label: "Membaca", glyph: "◐", frames: ["◐", "◓", "◑", "◒"], color: "var(--cyan)" },
    read: { label: "Dibaca", glyph: "✓", frames: ["✓"], color: "var(--green)" },
    inspecting: { label: "Inspect", glyph: "◎", frames: ["◎", "◉", "◎", "○"], color: "var(--purple)" },
    searching: { label: "Mencari", glyph: "⌕", frames: ["⌕ ", "⌕·", "⌕•", "⌕·"], color: "var(--blue)" },
    running: { label: "Menjalankan", glyph: "▶", frames: ["▶ ", "▶▸", "▶▶", "▶▸"], color: "var(--gold)" },
    mcp: { label: "MCP", glyph: "◈", frames: ["◈ ", "◈·", "◈•", "◈·"], color: "var(--terra)" },
    done: { label: "Selesai", glyph: "✓", frames: ["✓"], color: "var(--green)" },
    failed: { label: "Gagal", glyph: "✗", frames: ["✗"], color: "var(--red)" },
  };
  const INSTALL_RE = /(install|npm i |npm add|pnpm add|pnpm i |yarn add|bun add|pip install|pip3 install|uv add|cargo add|cargo install|go install|go get |apt install|apt-get install|brew install|winget install|choco install|composer require|gem install)/i;
  function stageForTool(name, message = "") {
    if (!name) return "inspecting";
    if (name.startsWith("mcp__")) return "mcp";
    if (["read_file", "list_files", "git_status"].includes(name)) return "reading";
    if (name === "search_files") return "searching";
    if (name === "git_diff") return "inspecting";
    if (["edit_file", "write_file"].includes(name)) return "installing";
    if (name === "run_command") return INSTALL_RE.test(message) ? "installing" : "running";
    if (name === "stop_background_command") return "running";
    if (["check_background_command", "list_background_commands"].includes(name)) return "inspecting";
    if (name === "delegate_task") return "running";
    return "inspecting";
  }

  // ---------- State ----------
  const state = {
    boot: null,
    providers: [],
    tabs: [],
    activeTabId: null,
    view: "welcome",
    settingsSection: "general",
    settings: null,
    settingsPath: "",
    sidePanel: null,
    mcp: null,
    jobs: [],
    context: null,
    files: [],
    fileFilter: "",
    selectedFile: null,
    fileContent: null,
    running: false,
    live: { stage: "thinking", detail: "", steps: [], started: 0, timer: null, anim: null },
    prefs: { auto_accept: true, mode: "build", language: "id", layout: "tab", show_agents: true },
    modal: null,
    sessions: [],
    sessionQuery: "",
    settingsQuery: "",
    providerQuery: "",
    selectedProvider: null,
    modelPicker: { provider: null, models: [], query: "" },
    activeChatController: null,
    panelTimer: null,
    modelsCache: {},
    projects: { current: "", current_name: "", recent: [], home: "" },
    bootDone: false,
    bootMinDone: false,
  };

  function activeTab() {
    return state.tabs.find((t) => t.id === state.activeTabId) || null;
  }
  function ensureTab() {
    if (!activeTab()) newTab();
    return activeTab();
  }
  let tabSeq = 1;
  function newTab(opts = {}) {
    const tab = {
      id: "t" + tabSeq++,
      title: opts.title || "Sesi tanpa judul",
      sessionId: opts.sessionId || null,
      messages: opts.messages || [],
      model: opts.model || null,
      mode: opts.mode || null,
      effort: opts.effort || null,
      draft: "",
      lastProposals: opts.lastProposals || [],
    };
    state.tabs.push(tab);
    state.activeTabId = tab.id;
    state.view = tab.messages.length ? "chat" : "welcome";
    renderAll();
    return tab;
  }
  function closeTab(id) {
    const idx = state.tabs.findIndex((t) => t.id === id);
    if (idx < 0) return;
    if (state.tabs.length === 1) {
      state.tabs = [];
      newTab();
      return;
    }
    state.tabs.splice(idx, 1);
    if (state.activeTabId === id) {
      const next = state.tabs[Math.max(0, idx - 1)];
      state.activeTabId = next.id;
      state.view = next.messages.length ? "chat" : "welcome";
    }
    renderAll();
  }
  function currentModel(tab = activeTab()) {
    return (tab && tab.model) || (state.boot && state.boot.model) || state.prefs.default_model || "openai:gpt-4o-mini";
  }
  function currentMode(tab = activeTab()) {
    return (tab && tab.mode) || state.prefs.mode || "build";
  }
  function modelParts(modelId = currentModel()) {
    const id = modelId || "";
    const i = id.indexOf(":");
    if (i < 0) return { provider: id, model: "" };
    return { provider: id.slice(0, i), model: id.slice(i + 1) };
  }
  async function ensureModels(provider) {
    if (!provider) return [];
    if (state.modelsCache[provider]) return state.modelsCache[provider];
    try {
      const data = await api(`/api/models?provider=${encodeURIComponent(provider)}`);
      state.modelsCache[provider] = data.models || [];
    } catch {
      state.modelsCache[provider] = [];
    }
    return state.modelsCache[provider];
  }
  function modelInfo(provider, modelId) {
    const list = state.modelsCache[provider] || [];
    return list.find((m) => m.id === modelId) || null;
  }
  async function refreshEffortUI() {
    const { provider } = modelParts();
    await ensureModels(provider);
    syncComposerUI();
  }
  function effortPillText() {
    const { provider, model } = modelParts();
    const info = modelInfo(provider, model);
    const tab = activeTab();
    if (!info) return "effort ▾";
    if (!info.reasoning || !(info.effort_levels || []).length) return "fixed";
    if (tab && tab.effort) return tab.effort + " ▾";
    const def = info.default_effort ? ` (${info.default_effort})` : "";
    return `auto${def} ▾`;
  }

  // ---------- API ----------
  async function api(path, opts = {}) {
    const res = await fetch(path, opts);
    const text = await res.text();
    let data = null;
    try {
      data = text ? JSON.parse(text) : null;
    } catch {
      data = { ok: false, error: text || "Respons tidak valid" };
    }
    if (!res.ok) {
      throw new Error((data && (data.error || data.message)) || "HTTP " + res.status);
    }
    return data;
  }
  const postJson = (path, body) =>
    api(path, { method: "POST", headers: { "Content-Type": "application/json" }, body: JSON.stringify(body) });

  // ---------- Toast ----------
  let toastTimer = null;
  function toast(msg, kind = "") {
    const el = $("#toast");
    el.textContent = msg;
    el.className = "toast " + kind;
    el.classList.remove("hidden");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.add("hidden"), 3200);
  }

  // ---------- Markdown ----------
  function renderMarkdown(text) {
    const blocks = [];
    let src = esc(text || "");
    src = src.replace(/```(\w*)\n?([\s\S]*?)```/g, (_m, _lang, code) => {
      blocks.push(`<pre><code>${code.replace(/\n$/, "")}</code></pre>`);
      return `@@BLOCK${blocks.length - 1}@@`;
    });
    src = src.replace(/`([^`\n]+)`/g, "<code>$1</code>");
    src = src
      .replace(/^### (.*)$/gm, "<h3>$1</h3>")
      .replace(/^## (.*)$/gm, "<h2>$1</h2>")
      .replace(/^# (.*)$/gm, "<h1>$1</h1>");
    src = src.replace(/\*\*([^*]+)\*\*/g, "<strong>$1</strong>");
    src = src.replace(/^&gt; (.*)$/gm, "<blockquote>$1</blockquote>");
    src = src.replace(/^(?:- |\* )(.*)$/gm, "<li>$1</li>");
    src = src.replace(/(<li>[\s\S]*?<\/li>)(?!\s*<li>)/g, "<ul>$1</ul>");
    src = src.replace(/\[([^\]]+)\]\((https?:\/\/[^)]+)\)/g, '<a href="$2" target="_blank" rel="noopener">$1</a>');
    src = src
      .split(/\n{2,}/)
      .map((p) => {
        const t = p.trim();
        if (!t) return "";
        if (/^@@BLOCK\d+@@$/.test(t)) return t;
        if (/^<(h\d|ul|pre|blockquote|table)/.test(t)) return p;
        return `<p>${p.replace(/\n/g, "<br>")}</p>`;
      })
      .join("");
    src = src.replace(/@@BLOCK(\d+)@@/g, (_m, i) => blocks[+i] || "");
    return src;
  }

  // ---------- Boot splash ----------
  function ensureBootSplash() {
    if ($("#bootSplash")) return;
    const el = document.createElement("div");
    el.id = "bootSplash";
    el.className = "boot-splash";
    el.innerHTML = `
      <div class="bs-inner">
        <img src="/logo.png" alt="" class="bs-logo" />
        <div class="bs-word">HARNESS</div>
        <div class="bs-sub">✦ wayang · batik · ai coding harness ✦</div>
        <div class="bs-bar"><span></span></div>
        <div class="bs-hint">Menyalakan harness…</div>
      </div>`;
    document.body.appendChild(el);
  }
  function hideBootSplash() {
    const el = $("#bootSplash");
    if (!el) return;
    el.classList.add("done");
    setTimeout(() => el.remove(), 420);
  }

  // ---------- Rendering: tabs ----------
  function renderTabs() {
    const wrap = $("#tabs");
    wrap.innerHTML = "";
    for (const tab of state.tabs) {
      const el = document.createElement("div");
      el.className = "tab" + (tab.id === state.activeTabId ? " active" : "");
      el.innerHTML = `<span class="tab-ico">${tab.sessionId ? "◉" : "◎"}</span><span class="tab-title">${esc(tab.title)}</span><button class="tab-close" title="Tutup">×</button>`;
      el.addEventListener("click", (e) => {
        if (e.target.closest(".tab-close")) {
          closeTab(tab.id);
          return;
        }
        state.activeTabId = tab.id;
        state.view = tab.messages.length ? "chat" : "welcome";
        renderAll();
      });
      wrap.appendChild(el);
    }
    const add = document.createElement("button");
    add.className = "tab-add";
    add.title = "Sesi baru (Ctrl+T)";
    add.textContent = "＋";
    add.addEventListener("click", () => newTab());
    wrap.appendChild(add);
  }

  // ---------- Rendering: views ----------
  function renderView() {
    $("#welcomeView").classList.toggle("hidden", state.view !== "welcome");
    $("#chatView").classList.toggle("hidden", state.view !== "chat");
    $("#settingsView").classList.toggle("hidden", state.view !== "settings");
    if (state.view === "welcome") renderWelcome();
    if (state.view === "chat") renderChat();
    if (state.view === "settings") renderSettings();
  }

  function modelPillText() {
    const id = currentModel();
    const [provider, ...rest] = id.split(":");
    const model = rest.join(":");
    const prov = state.providers.find((p) => p.id === provider);
    return `<b>${esc(prov ? prov.name : provider)}</b> / ${esc(model)}`;
  }
  function syncComposerUI() {
    const mode = currentMode();
    const label = mode === "plan" ? "Plan" : "Build";
    for (const id of ["#welcomeModeBtn", "#chatModeBtn"]) {
      const b = $(id);
      if (!b) continue;
      b.textContent = label + " ▾";
      b.classList.toggle("plan", mode === "plan");
    }
    for (const id of ["#welcomeModelBtn", "#chatModelBtn"]) {
      const b = $(id);
      if (b) b.innerHTML = modelPillText() + " ▾";
    }
    const { provider, model } = modelParts();
    const info = modelInfo(provider, model);
    const effortText = effortPillText();
    for (const id of ["#welcomeEffortBtn", "#chatEffortBtn"]) {
      const b = $(id);
      if (!b) continue;
      b.textContent = effortText;
      b.classList.toggle("fixed", !!(info && (!info.reasoning || !(info.effort_levels || []).length)));
      b.title = info && info.reasoning ? "Reasoning effort: " + (info.effort_levels || []).join(" | ") : "Model ini fixed (tanpa reasoning effort)";
    }
    const tab = activeTab();
    const draft = tab ? tab.draft : "";
    for (const id of ["#welcomeInput", "#chatInput"]) {
      const ta = $(id);
      if (ta && ta.value !== draft && document.activeElement !== ta) ta.value = draft;
      if (ta) autoGrow(ta);
    }
    for (const id of ["#welcomeSendBtn", "#chatSendBtn"]) {
      const b = $(id);
      if (!b) continue;
      b.classList.toggle("running", state.running);
      b.textContent = state.running ? "■" : "↑";
      b.title = state.running ? "Hentikan (Esc)" : "Kirim (Enter)";
    }
  }
  function autoGrow(ta) {
    ta.style.height = "auto";
    ta.style.height = Math.min(ta.scrollHeight, 180) + "px";
  }

  function renderWelcome() {
    if (state.boot) {
      $("#workspaceName").textContent = state.boot.workspace_name || "proyek";
      $("#workspacePath").textContent = state.boot.workspace || "";
    }
    syncComposerUI();
  }

  // ---------- Rendering: chat ----------
  function renderChat() {
    const tab = ensureTab();
    $("#chatWorkspace").textContent = (state.boot && state.boot.workspace_name) || "proyek";
    $("#chatTitle").textContent = tab.title || "Sesi tanpa judul";
    $("#chatCtxPct").textContent = state.context ? `${Math.max(1, Math.round(state.context.pct_limit || 0))}%` : "0%";
    renderMessages();
    renderLiveSteps();
    renderLiveHeader();
    syncComposerUI();
    scrollChatToBottom();
  }
  function scrollChatToBottom() {
    const el = $("#chatScroll");
    if (el) el.scrollTop = el.scrollHeight;
  }
  function renderMessages() {
    const tab = ensureTab();
    const wrap = $("#messages");
    wrap.innerHTML = "";
    for (const msg of tab.messages) {
      const el = document.createElement("div");
      if (msg.role === "user") {
        el.className = "msg user";
        el.innerHTML = `<div class="bubble">${esc(msg.text)}</div>`;
      } else if (msg.role === "assistant") {
        el.className = "msg assistant";
        const timelineHtml =
          !msg.streaming && msg.steps && msg.steps.length
            ? renderTimeline(msg.steps, {
                totalMs: msg.timings && msg.timings.total_ms != null ? msg.timings.total_ms : msg.durationMs,
                model: msg.model || currentModel(),
              })
            : "";
        const proposals = (msg.proposals || [])
          .map(
            (p) =>
              `<div class="proposal-chip"><span>✓</span><span>${esc(p.relative_path)}</span><span style="color:var(--dim)">${esc(p.rationale || "perubahan file")}</span></div>`
          )
          .join("");
        const propsHtml = proposals ? `<div class="proposals">${proposals}</div>` : "";
        const errStyle = msg.error ? ' style="color:var(--red)"' : "";
        el.innerHTML = `<div class="role-line"><span>●</span><span>HARNESS</span><span class="model">${esc(msg.model || currentModel())}</span></div>${timelineHtml}<div class="content md"${errStyle}>${renderMarkdown(msg.text || (msg.streaming ? "…" : ""))}</div>${propsHtml}`;
      } else {
        el.className = "msg tool";
        el.textContent = msg.text;
      }
      wrap.appendChild(el);
    }
    // streaming assistant node handled via re-render on delta (throttled)
  }
  let renderPending = false;
  function scheduleMessagesRender() {
    if (renderPending) return;
    renderPending = true;
    requestAnimationFrame(() => {
      renderPending = false;
      if (state.view === "chat") {
        renderMessages();
        scrollChatToBottom();
      }
    });
  }

  // ---------- Rendering: live activity timeline ----------
  const STAGE_FOR_KIND = {
    read: "reading",
    list: "reading",
    search: "searching",
    edit: "installing",
    write: "installing",
    command: "running",
    background: "running",
    agent: "running",
    git: "inspecting",
    mcp: "mcp",
    thinking: "thinking",
    tool: "inspecting",
  };
  let stepSeq = 0;
  function stageForDetails(details, fallbackName, message) {
    if (details && details.kind && STAGE_FOR_KIND[details.kind]) return STAGE_FOR_KIND[details.kind];
    return stageForTool(fallbackName, message);
  }
  function makeStep(partial) {
    return Object.assign(
      {
        id: "s" + ++stepSeq,
        stage: "inspecting",
        kind: "tool",
        title: "",
        subtitle: "",
        status: "run",
        details: {},
        startedAt: Date.now(),
        durationMs: null,
      },
      partial
    );
  }
  function pushStep(step) {
    state.live.steps.push(step);
    if (state.live.steps.length > 120) state.live.steps.shift();
    renderLiveSteps();
    renderLiveHeader();
  }
  function markThinkingDone() {
    let changed = false;
    for (let i = state.live.steps.length - 1; i >= 0; i--) {
      const st = state.live.steps[i];
      if (st.stage === "thinking" && st.status === "run") {
        st.status = "ok";
        changed = true;
        break;
      }
    }
    if (changed) renderLiveSteps();
  }
  function markAllStepsDone(asError = false) {
    let changed = false;
    for (const st of state.live.steps) {
      if (st.status === "run") {
        st.status = asError ? "err" : "ok";
        if (st.durationMs == null) st.durationMs = Date.now() - st.startedAt;
        changed = true;
      }
    }
    if (changed) renderLiveSteps();
  }
  function applyToolEnd(details, message) {
    const d = details || {};
    let step = null;
    for (let i = state.live.steps.length - 1; i >= 0; i--) {
      const st = state.live.steps[i];
      if (st.status === "run" && st.kind !== "thinking" && (!d.tool || (st.details && st.details.tool === d.tool))) {
        step = st;
        break;
      }
    }
    if (!step) {
      for (let i = state.live.steps.length - 1; i >= 0; i--) {
        const st = state.live.steps[i];
        if (st.status === "run" && st.kind !== "thinking") {
          step = st;
          break;
        }
      }
    }
    if (step) {
      step.status = d.ok === false ? "err" : "ok";
      step.durationMs = d.duration_ms != null ? d.duration_ms : Date.now() - step.startedAt;
      step.details = Object.assign({}, step.details || {}, d);
      if (d.title) step.title = d.title;
      if (d.summary) step.subtitle = d.summary;
      if (d.kind) {
        step.kind = d.kind;
        step.stage = STAGE_FOR_KIND[d.kind] || step.stage;
      }
      renderLiveSteps();
    } else {
      pushStep(
        makeStep({
          stage: stageForDetails(d, "", message),
          kind: d.kind || "tool",
          title: d.title || message,
          subtitle: d.summary || "",
          status: d.ok === false ? "err" : "ok",
          details: d,
          durationMs: d.duration_ms != null ? d.duration_ms : null,
        })
      );
    }
  }
  function renderDiffHtml(diff) {
    const lines = String(diff || "")
      .split("\n")
      .map((line) => {
        let cls = "";
        if (line.startsWith("+++") || line.startsWith("---")) cls = "diff-meta";
        else if (line.startsWith("@@")) cls = "diff-hunk";
        else if (line.startsWith("+")) cls = "diff-add";
        else if (line.startsWith("-")) cls = "diff-del";
        return `<span class="${cls}">${esc(line)}</span>`;
      })
      .join("\n");
    return `<pre class="act-diff">${lines}</pre>`;
  }
  function stepFrame(stage, tick = 0) {
    const st = STAGES[stage] || STAGES.inspecting;
    return st.frames[tick % st.frames.length];
  }
  function renderStepHtml(step, live, tick = 0) {
    const st = STAGES[step.stage] || STAGES.inspecting;
    const d = step.details || {};
    const isThinking = step.kind === "thinking" || step.stage === "thinking";
    const running = step.status === "run";
    const icon = running ? stepFrame(step.stage, live ? tick : 0) : step.status === "err" ? "✗" : st.glyph;
    const iconColor = step.status === "err" ? "var(--red)" : st.color;
    if (isThinking) {
      return `<div class="act-step thinking ${step.status}" data-stage="${esc(step.stage)}"><span class="act-ico" style="color:${iconColor}">${esc(icon)}</span><span class="act-title muted">${esc(step.title || "Berpikir")}</span>${step.subtitle ? `<span class="act-sub">${esc(step.subtitle)}</span>` : ""}</div>`;
    }
    const statusCls = step.status === "ok" ? "ok" : step.status === "err" ? "err" : "run";
    const kind = d.kind || step.kind || "tool";
    let titleHtml = `<span class="act-title">${esc(step.title || d.title || "")}</span>`;
    if ((kind === "edit" || kind === "write") && (d.added != null || d.removed != null)) {
      titleHtml += `<span class="diff-stat"><span class="add">+${d.added ?? 0}</span> <span class="del">-${d.removed ?? 0}</span></span>`;
    }
    const sub = step.subtitle || d.summary || "";
    const subHtml = sub ? `<span class="act-sub">${esc(sub)}</span>` : "";
    let body = "";
    if (d.error) body += `<div class="act-err">${esc(d.error)}</div>`;
    if (d.diff) body += renderDiffHtml(d.diff);
    if (d.command) body += `<div class="act-kv"><span class="k">Perintah</span><code>${esc(d.command)}</code></div>`;
    if (d.path && kind !== "edit" && kind !== "write") body += `<div class="act-kv"><span class="k">Path</span><code>${esc(d.path)}</code></div>`;
    if (d.query) body += `<div class="act-kv"><span class="k">Query</span><code>${esc(d.query)}</code></div>`;
    if (d.job_id && kind === "background") body += `<div class="act-kv"><span class="k">Job</span><code>${esc(d.job_id)}</code></div>`;
    if (d.output_preview && !(kind === "edit" || kind === "write")) {
      body += `<pre class="act-out">${esc(d.output_preview)}</pre>`;
    }
    if (step.durationMs != null) {
      body += `<div class="act-meta">durasi ${(step.durationMs / 1000).toFixed(2)}s${d.exit_code ? " · exit code " + esc(d.exit_code) : ""}</div>`;
    }
    if (!body) {
      return `<div class="act-step ${statusCls}" data-stage="${esc(step.stage)}"><span class="act-ico" style="color:${iconColor}">${esc(icon)}</span>${titleHtml}${subHtml}</div>`;
    }
    const openAttr = (kind === "edit" || kind === "write") && d.diff && !running ? " open" : "";
    return `<details class="act-step expandable ${statusCls}" data-stage="${esc(step.stage)}"${openAttr}><summary><span class="act-ico" style="color:${iconColor}">${esc(icon)}</span>${titleHtml}${subHtml}<span class="act-chev">›</span></summary><div class="act-body">${body}</div></details>`;
  }
  function renderTimeline(steps, opts = {}) {
    if (!steps || !steps.length) return "";
    const live = !!opts.live;
    const tick = Math.floor(Date.now() / 120);
    const list = steps.map((s) => renderStepHtml(s, live, tick)).join("");
    if (live) return `<div class="act-list">${list}</div>`;
    const ms = opts.totalMs;
    const timeLabel = ms != null ? (ms / 1000).toFixed(1) + "s" : "";
    return `<details class="act-group" open><summary><span class="act-group-ico">✓</span><span class="act-group-title">Selesai</span>${timeLabel ? `<span class="act-group-time">${timeLabel}</span>` : ""}${opts.model ? `<span class="act-group-model">${esc(opts.model)}</span>` : ""}<span class="act-chev">›</span></summary><div class="act-list">${list}</div></details>`;
  }
  function renderLiveSteps() {
    const stepsEl = $("#liveSteps");
    if (!stepsEl) return;
    stepsEl.innerHTML = renderTimeline(state.live.steps, { live: true });
  }
  function setLiveStage(stage, detail) {
    state.live.stage = stage;
    if (detail !== undefined) state.live.detail = detail;
    renderLiveHeader();
  }
  function renderLiveHeader() {
    const box = $("#liveActivity");
    if (!box) return;
    if (!state.running) {
      box.classList.add("hidden");
      return;
    }
    box.classList.remove("hidden");
    const st = STAGES[state.live.stage] || STAGES.thinking;
    const tick = Math.floor(Date.now() / 120);
    const frame = st.frames[tick % st.frames.length];
    const icon = $("#liveIcon");
    if (icon) {
      icon.textContent = frame;
      icon.style.color = st.color;
    }
    const label = $("#liveLabel");
    if (label) label.textContent = st.label;
    const detail = $("#liveDetail");
    if (detail) detail.textContent = state.live.detail || "";
    const elapsed = $("#liveElapsed");
    if (elapsed) elapsed.textContent = ((Date.now() - state.live.started) / 1000).toFixed(1) + "s";
    // Animate running step icons without rebuilding the step DOM (preserves expanded details).
    $$("#liveSteps .act-step.run").forEach((el) => {
      const stage = el.dataset.stage || "inspecting";
      const ic = el.querySelector(".act-ico");
      if (ic) ic.textContent = stepFrame(stage, tick);
    });
  }
  function startLiveTimers() {
    stopLiveTimers();
    state.live.anim = setInterval(() => renderLiveHeader(), 120);
  }
  function stopLiveTimers() {
    if (state.live.anim) clearInterval(state.live.anim);
    if (state.live.timer) clearInterval(state.live.timer);
    state.live.anim = null;
    state.live.timer = null;
  }

  // ---------- Chat send ----------
  async function sendPrompt(rawText) {
    const text = (rawText ?? "").trim();
    if (!text || state.running) return;
    const tab = ensureTab();
    tab.messages.push({ role: "user", text });
    tab.draft = "";
    if (tab.title === "Sesi tanpa judul") tab.title = text.length > 38 ? text.slice(0, 38) + "…" : text;
    state.view = "chat";
    state.running = true;
    state.live = { stage: "thinking", detail: "menyiapkan permintaan…", steps: [], started: Date.now(), timer: null, anim: null };
    renderAll();
    startLiveTimers();
    const model = currentModel(tab);
    const mode = currentMode(tab);
    const body = {
      prompt: text,
      model,
      mode,
      auto_accept: !!state.prefs.auto_accept,
      session_id: tab.sessionId || null,
      effort: tab.effort || null,
    };
    let assistant = null;
    let sawFinal = false;
    let stoppedByUser = false;
    const ctrl = new AbortController();
    state.activeChatController = ctrl;
    try {
      const resp = await fetch("/api/chat", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify(body),
        signal: ctrl.signal,
      });
      if (!resp.ok || !resp.body) {
        const txt = await resp.text().catch(() => "");
        let msg = "HTTP " + resp.status;
        try {
          const j = JSON.parse(txt);
          msg = j.error || j.message || msg;
        } catch {}
        throw new Error(msg);
      }
      const reader = resp.body.getReader();
      const decoder = new TextDecoder();
      let buf = "";
      while (true) {
        const { done, value } = await reader.read();
        if (done) break;
        buf += decoder.decode(value, { stream: true });
        let idx;
        while ((idx = buf.indexOf("\n")) >= 0) {
          const line = buf.slice(0, idx).trim();
          buf = buf.slice(idx + 1);
          if (!line) continue;
          let ev;
          try {
            ev = JSON.parse(line);
          } catch {
            continue;
          }
          if (ev.type === "delta") {
            if (!assistant) {
              assistant = { role: "assistant", text: "", model, steps: state.live.steps, streaming: true };
              tab.messages.push(assistant);
            }
            assistant.text += ev.text || "";
            setLiveStage("writing", `${model} · ${assistant.text.length} karakter`);
            scheduleMessagesRender();
          } else if (ev.type === "progress") {
            const phase = ev.phase || "";
            const message = ev.message || "";
            const details = ev.details || null;
            if (phase === "request") {
              markThinkingDone();
              pushStep(
                makeStep({
                  stage: "thinking",
                  kind: "thinking",
                  title: "Berpikir",
                  subtitle: message,
                  status: "run",
                  details: { model, step: ev.step, max_steps: ev.max_steps },
                })
              );
              setLiveStage("thinking", message);
            } else if (phase === "response") {
              markThinkingDone();
              setLiveStage("read", message);
            } else if (phase === "tool_start") {
              markThinkingDone();
              const d = details || {};
              const name = d.tool || (message.match(/Menjalankan\s+(\S+)/) || [])[1] || "";
              const stage = stageForDetails(d, name, message);
              const title = d.title || message;
              pushStep(
                makeStep({
                  stage,
                  kind: d.kind || "tool",
                  title,
                  subtitle: "",
                  status: "run",
                  details: d,
                })
              );
              setLiveStage(stage, title);
            } else if (phase === "tool_end") {
              applyToolEnd(details || {}, message);
              setLiveStage("read", message);
            } else if (phase === "subagent_start" || phase === "subagent_end") {
              if (phase === "subagent_start") {
                markThinkingDone();
                pushStep(
                  makeStep({
                    stage: "running",
                    kind: "agent",
                    title: message || "Subagent",
                    status: "run",
                    details: {},
                  })
                );
                setLiveStage("running", message);
              } else {
                applyToolEnd({ ok: true, kind: "agent", title: message, summary: "" }, message);
                setLiveStage("read", message);
              }
            } else if (phase === "done") {
              markAllStepsDone(false);
              setLiveStage("done", message);
            } else if (phase === "error") {
              markAllStepsDone(true);
              pushStep(
                makeStep({
                  stage: "failed",
                  kind: "tool",
                  title: message || "Gagal",
                  status: "err",
                  details: { error: message },
                })
              );
              setLiveStage("failed", message);
            }
          } else if (ev.type === "final") {
            sawFinal = true;
            if (!assistant) {
              assistant = { role: "assistant", text: ev.text || "", model: ev.model || model, steps: state.live.steps };
              tab.messages.push(assistant);
            } else {
              if (ev.text) assistant.text = ev.text;
              assistant.streaming = false;
              assistant.model = ev.model || assistant.model;
            }
            assistant.steps = JSON.parse(JSON.stringify(state.live.steps));
            assistant.usage = ev.usage || null;
            assistant.timings = ev.timings || null;
            if (Array.isArray(ev.proposals) && ev.proposals.length) {
              assistant.proposals = ev.proposals;
              tab.lastProposals = ev.proposals;
            }
            if (ev.session_id) tab.sessionId = ev.session_id;
            scheduleMessagesRender();
          } else if (ev.type === "stopped") {
            stoppedByUser = true;
            sawFinal = true;
            if (assistant) {
              assistant.streaming = false;
              assistant.text = (assistant.text || "") + "\n\n_(permintaan dihentikan oleh pengguna)_";
              assistant.steps = JSON.parse(JSON.stringify(state.live.steps));
            } else {
              tab.messages.push({ role: "assistant", text: "_Permintaan dihentikan oleh pengguna._", model });
            }
            scheduleMessagesRender();
          } else if (ev.type === "error") {
            if (assistant && assistant.streaming) {
              assistant.streaming = false;
              assistant.steps = JSON.parse(JSON.stringify(state.live.steps));
            }
            tab.messages.push({ role: "assistant", text: "⚠ " + (ev.message || "Terjadi kesalahan."), error: true, model });
            scheduleMessagesRender();
          } else if (ev.type === "log") {
            if (state.running) {
              pushStep(
                makeStep({
                  stage: "failed",
                  kind: "tool",
                  title: ev.text || "Peringatan",
                  status: "err",
                  details: { error: ev.text || "" },
                })
              );
            }
          }
        }
      }
      if (!sawFinal && state.running && !stoppedByUser) {
        if (assistant && assistant.streaming) assistant.streaming = false;
        tab.messages.push({ role: "assistant", text: "⚠ Permintaan selesai tanpa hasil akhir. Periksa provider/API key di Pengaturan → Penyedia.", error: true, model });
      }
    } catch (err) {
      if (err && err.name === "AbortError") {
        stoppedByUser = true;
        if (assistant) {
          assistant.streaming = false;
          assistant.text = (assistant.text || "") + "\n\n_(permintaan dihentikan oleh pengguna)_";
          assistant.steps = JSON.parse(JSON.stringify(state.live.steps));
        } else {
          tab.messages.push({ role: "assistant", text: "_Permintaan dihentikan oleh pengguna._", model });
        }
      } else {
        if (assistant && assistant.streaming) assistant.streaming = false;
        tab.messages.push({ role: "assistant", text: "⚠ " + (err.message || "Gagal mengirim permintaan."), error: true, model });
      }
    } finally {
      state.running = false;
      state.activeChatController = null;
      stopLiveTimers();
      renderAll();
      refreshContext();
      if (state.sidePanel === "review" || state.sidePanel === "context") renderSidePanel();
    }
  }

  async function stopRunning() {
    try {
      await postJson("/api/chat/stop", {});
    } catch {}
    if (state.activeChatController) {
      try {
        state.activeChatController.abort();
      } catch {}
    }
  }

  // ---------- Side panel ----------
  function openPanel(name) {
    if (!name) return closePanel();
    state.sidePanel = name;
    $("#sidePanel").classList.remove("hidden");
    $$("#panelTabs button[data-panel]").forEach((b) => b.classList.toggle("active", b.dataset.panel === name));
    stopPanelTimer();
    renderSidePanel();
    if (name === "terminal") {
      refreshJobs();
      state.panelTimer = setInterval(refreshJobs, 1200);
    }
    if (name === "mcp") refreshMcp();
    if (name === "context") refreshContext().then(renderSidePanel);
    if (name === "files") refreshFiles();
  }
  function closePanel() {
    state.sidePanel = null;
    $("#sidePanel").classList.add("hidden");
    stopPanelTimer();
    $$("#panelTabs button[data-panel]").forEach((b) => b.classList.remove("active"));
  }
  function stopPanelTimer() {
    if (state.panelTimer) clearInterval(state.panelTimer);
    state.panelTimer = null;
  }

  async function refreshContext() {
    try {
      const tab = activeTab();
      const model = currentModel();
      const mode = currentMode();
      const sid = tab && tab.sessionId ? `&session_id=${tab.sessionId}` : "";
      state.context = await api(`/api/context?model=${encodeURIComponent(model)}&mode=${encodeURIComponent(mode)}${sid}`);
      const el = $("#chatCtxPct");
      if (el) el.textContent = `${Math.max(1, Math.round(state.context.pct_limit || 0))}%`;
    } catch {}
  }
  async function refreshMcp() {
    try {
      state.mcp = await api("/api/mcp");
      if (state.sidePanel === "mcp") renderSidePanel();
      updateExtBadges();
    } catch (e) {
      toast("Gagal memuat MCP: " + e.message, "err");
    }
  }
  async function refreshJobs() {
    try {
      const data = await api("/api/jobs");
      state.jobs = data.jobs || [];
      if (state.sidePanel === "terminal") renderSidePanel();
    } catch {}
  }
  async function refreshFiles() {
    try {
      const data = await api("/api/files");
      state.files = data.files || [];
      if (state.sidePanel === "files") renderSidePanel();
    } catch (e) {
      toast("Gagal memuat daftar file: " + e.message, "err");
    }
  }

  const CTX_COLORS = {
    system: "var(--muted)",
    agents: "var(--green)",
    skills: "var(--gold)",
    mcp: "var(--blue)",
    tools: "var(--purple)",
    session: "var(--cyan)",
  };
  const CTX_ICONS = { system: "⚙", agents: "▤", skills: "✧", mcp: "◈", tools: "▣", session: "◔" };

  function renderSidePanel() {
    if (!state.sidePanel) return;
    const body = $("#panelBody");
    if (state.sidePanel === "context") {
      const c = state.context;
      if (!c) {
        body.innerHTML = `<div class="panel-sub">Memuat konteks…</div>`;
        return;
      }
      const items = c.items || [];
      const top = [...items].sort((a, b) => b.tokens - a.tokens).slice(0, 3);
      const bar = items
        .filter((i) => i.chars > 0)
        .map((i) => `<span style="width:${Math.max(1, (i.tokens / Math.max(1, c.total_tokens)) * 100)}%;background:${CTX_COLORS[i.key] || "var(--muted)"}"></span>`)
        .join("");
      const cards = top
        .map((i, idx) => `<div class="ctx-card c${idx + 1}"><div class="cc-label">${esc(i.label)}</div><div class="cc-val">~${Math.round(i.pct_total)}%</div><div class="cc-sub">~${i.tokens.toLocaleString()} token</div></div>`)
        .join("");
      const rows = items
        .map((i) => {
          const w = Math.min(100, i.pct_total || 0);
          return `<div class="ctx-row"><span class="cr-ico">${CTX_ICONS[i.key] || "•"}</span><span class="cr-label">${esc(i.label)}</span><span class="cr-bar"><span style="width:${Math.max(1, w)}%;background:${CTX_COLORS[i.key] || "var(--muted)"}"></span></span><span class="cr-tok">${i.tokens.toLocaleString()}</span><span class="cr-pct">${Math.round(i.pct_total || 0)}%</span></div>`;
        })
        .join("");
      body.innerHTML = `
        <div class="panel-head"><h3>Konteks</h3><button class="mini-btn" id="ctxRefreshBtn">↻ Muat ulang</button></div>
        <div class="ctx-hero">
          <div class="ctx-top"><span class="ctx-pct">~${c.pct_limit.toFixed(1)}%</span><span class="ctx-tokens">~${(c.total_tokens / 1000).toFixed(1)}k / ${(c.limit_tokens / 1000).toFixed(0)}k token</span></div>
          <div class="ctx-bar">${bar || '<span style="width:2%;background:var(--gold)"></span>'}</div>
          <div class="ctx-legend"><span><i style="background:var(--gold)"></i>${esc(c.model)}</span><span>mode: ${esc(c.mode)}</span><span>${c.message_count || 0} pesan</span></div>
        </div>
        <div class="panel-sub" style="margin-bottom:7px">Konteks digunakan</div>
        <div class="ctx-cards">${cards}</div>
        <div class="panel-sub" style="margin:10px 0 4px">Rincian</div>
        ${rows}
        <div class="panel-sub" style="margin-top:12px;line-height:1.5">Estimasi token = karakter/4. Kategori dihitung dari system prompt, instruksi proyek, skill aktif, MCP aktif, katalog tool, dan riwayat sesi.</div>`;
      const btn = $("#ctxRefreshBtn");
      if (btn) btn.addEventListener("click", () => refreshContext().then(renderSidePanel));
    } else if (state.sidePanel === "mcp") {
      const m = state.mcp;
      if (!m) {
        body.innerHTML = `<div class="panel-sub">Memuat MCP…</div>`;
        return;
      }
      const servers = m.servers || [];
      const cards = servers
        .map((s) => {
          const tools = (s.tools || [])
            .map(
              (t) =>
                `<div class="mcp-tool" title="${esc(t.description || "")}"><span class="mt-name">${esc(t.name)}</span><span class="mt-native">→ ${esc(t.native_name)}</span><span style="margin-left:auto;color:var(--dim)">${t.parameter_count} param</span></div>`
            )
            .join("");
          const env = (s.required_env || [])
            .map((k) => (s.missing_env.includes(k) ? `${k} (belum)` : `${k} ✓`))
            .join(" · ");
          const oauth = s.oauth_provider ? `<div class="mcp-kv"><span class="k">OAuth</span><span class="v" style="color:${s.oauth_connected ? "var(--green)" : "var(--gold)"}">${esc(s.oauth_provider)} · ${s.oauth_connected ? "terhubung ✓" : "belum login"}</span></div>` : "";
          const toolsBlock = tools
            ? `<div class="mcp-tools">${tools}</div>`
            : `<div class="mcp-empty">Belum di-probe. Klik <b>Probe</b> untuk memuat daftar tool dari server ini.</div>`;
          return `<div class="mcp-card">
            <div class="mcp-head"><span class="mcp-dot ${s.enabled ? "on" : ""}"></span><span class="mcp-name">${esc(s.name)}</span><span class="mcp-id">${esc(s.id)}</span><span class="mcp-badge ${s.enabled ? "on" : ""}">${s.enabled ? "AKTIF" : "nonaktif"}</span></div>
            <div class="mcp-desc">${esc(s.description || "")}</div>
            <div class="mcp-kv"><span class="k">Transport</span><span class="v">${esc(s.transport_kind)} · ${esc(s.endpoint)}</span></div>
            <div class="mcp-kv"><span class="k">Sumber</span><span class="v">${esc(s.source)}</span></div>
            ${env ? `<div class="mcp-kv"><span class="k">Env</span><span class="v" style="color:${(s.missing_env || []).length ? "var(--gold)" : "var(--muted)"}">${esc(env)}</span></div>` : ""}
            ${oauth}
            <div class="mcp-kv"><span class="k">Konteks</span><span class="v">${s.context_chars} char · ${s.tool_count} tool</span></div>
            <div class="prov-actions"><button class="mini-btn" data-probe="${esc(s.id)}">⚡ Probe tools</button></div>
            ${toolsBlock}
          </div>`;
        })
        .join("");
      body.innerHTML = `
        <div class="panel-head"><h3>MCP Inspector</h3><div style="display:flex;gap:5px"><button class="mini-btn" id="mcpProbeAllBtn">⚡ Probe semua</button><button class="mini-btn" id="mcpRefreshBtn">↻</button></div></div>
        <div class="panel-sub" style="margin-bottom:10px">${m.active_servers}/${m.total_servers} server aktif · ${m.active_tools} tool · konteks ${m.context_chars} char</div>
        ${cards || '<div class="review-empty">Belum ada server MCP terpasang. Buka Pengaturan → Ekstensi atau /mcp di TUI.</div>'}`;
      $$("[data-probe]", body).forEach((b) => b.addEventListener("click", () => probeMcp(b.dataset.probe, b)));
      const all = $("#mcpProbeAllBtn");
      if (all) all.addEventListener("click", () => probeAllMcp());
      const rf = $("#mcpRefreshBtn");
      if (rf) rf.addEventListener("click", () => refreshMcp());
    } else if (state.sidePanel === "terminal") {
      const jobs = state.jobs || [];
      const cards = jobs
        .map((j) => {
          const cls = j.running ? "running" : j.status.startsWith("EXITED (0)") ? "ok" : "err";
          const tail = (j.output_tail || "").trim();
          const lines = tail ? tail.split("\n").slice(-14).join("\n") : "(belum ada output)";
          return `<div class="job-card">
            <div class="job-head"><span class="job-id">${esc(j.id)}</span><span class="job-status ${cls}">${esc(j.status)}</span><span class="job-meta" style="margin-left:auto">${j.elapsed_secs.toFixed(1)}s · pid ${j.pid ?? "-"} · ${j.total_bytes} B</span></div>
            <div class="job-cmd">$ ${esc(j.command)}</div>
            <div class="job-out">${esc(lines)}</div>
            ${j.running ? `<div class="prov-actions"><button class="mini-btn danger" data-stopjob="${esc(j.id)}">■ Hentikan</button></div>` : ""}
          </div>`;
        })
        .join("");
      body.innerHTML = `
        <div class="panel-head"><h3>Terminal / Background Jobs</h3><button class="mini-btn" id="jobsRefreshBtn">↻</button></div>
        <div class="panel-sub" style="margin-bottom:9px">Jalankan perintah di latar belakang (mis. <code>npm run dev</code>) — output & status terpantau di sini.</div>
        <div class="jobs-form"><input id="jobInput" placeholder="npm run dev" spellcheck="false" /><button class="mini-btn" id="jobStartBtn">▶ Jalankan</button></div>
        ${cards || '<div class="review-empty">Belum ada job. Ketik perintah di atas lalu Enter.</div>'}`;
      const input = $("#jobInput");
      const start = async () => {
        const cmd = (input.value || "").trim();
        if (!cmd) return;
        input.value = "";
        try {
          const res = await postJson("/api/jobs/start", { command: cmd });
          if (!res.ok) toast(res.error || res.message || "Gagal menjalankan", "err");
          else toast((res.message || "Job dimulai").split("\n")[0], "ok");
          await refreshJobs();
        } catch (e) {
          toast("Gagal menjalankan: " + e.message, "err");
        }
      };
      $("#jobStartBtn").addEventListener("click", start);
      input.addEventListener("keydown", (e) => {
        if (e.key === "Enter") {
          e.preventDefault();
          start();
        }
      });
      $("#jobsRefreshBtn").addEventListener("click", refreshJobs);
      $$("[data-stopjob]", body).forEach((b) =>
        b.addEventListener("click", async () => {
          const res = await postJson("/api/jobs/stop", { job_id: b.dataset.stopjob });
          toast(res.message || (res.ok ? "Dihentikan" : "Gagal"), res.ok ? "ok" : "err");
          refreshJobs();
        })
      );
    } else if (state.sidePanel === "files") {
      const q = state.fileFilter.toLowerCase();
      const files = state.files.filter((f) => f.toLowerCase().includes(q)).slice(0, 300);
      const items = files
        .map((f) => `<button class="file-item ${state.selectedFile === f ? "active" : ""}" data-file="${esc(f)}">▤ ${esc(f)}</button>`)
        .join("");
      const preview = state.fileContent
        ? `<div class="file-preview"><div class="file-preview-head"><span>${esc(state.fileContent.path)}</span><button class="mini-btn" id="insertAtBtn" style="margin-left:auto">＋ Sisipkan @file</button></div><pre>${esc(state.fileContent.content)}</pre></div>`
        : "";
      body.innerHTML = `
        <div class="panel-head"><h3>Berkas Proyek</h3><button class="mini-btn" id="filesRefreshBtn">↻</button></div>
        <input class="files-search" id="filesSearch" placeholder="Cari file…" value="${esc(state.fileFilter)}" />
        <div class="file-list">${items || '<div class="review-empty">Tidak ada file cocok.</div>'}</div>
        ${preview}`;
      const search = $("#filesSearch");
      search.addEventListener("input", () => {
        state.fileFilter = search.value;
        renderSidePanel();
        const again = $("#filesSearch");
        if (again) {
          again.focus();
          again.setSelectionRange(again.value.length, again.value.length);
        }
      });
      $$("[data-file]", body).forEach((b) =>
        b.addEventListener("click", async () => {
          state.selectedFile = b.dataset.file;
          try {
            const data = await api(`/api/file?path=${encodeURIComponent(b.dataset.file)}`);
            state.fileContent = { path: data.path, content: data.content };
          } catch (e) {
            toast("Gagal membaca file: " + e.message, "err");
            state.fileContent = null;
          }
          renderSidePanel();
        })
      );
      const ins = $("#insertAtBtn");
      if (ins)
        ins.addEventListener("click", () => {
          insertIntoComposer("@" + state.fileContent.path + " ");
        });
      $("#filesRefreshBtn").addEventListener("click", refreshFiles);
    } else if (state.sidePanel === "review") {
      const tab = activeTab();
      const proposals = [];
      for (const m of tab ? tab.messages : []) {
        if (m.role === "assistant" && Array.isArray(m.proposals)) proposals.push(...m.proposals);
      }
      const cards = proposals
        .map((p) => {
          const content = p.proposed_content || "";
          const clipped = content.length > 2400 ? content.slice(0, 2400) + "\n… (dipotong)" : content;
          return `<div class="review-card"><div class="review-path">✓ ${esc(p.relative_path)}</div><div class="review-rat">${esc(p.rationale || "")}</div><pre class="review-pre">${esc(clipped)}</pre></div>`;
        })
        .join("");
      body.innerHTML = `
        <div class="panel-head"><h3>Tinjauan Perubahan</h3><span class="panel-sub">${proposals.length} usulan</span></div>
        ${cards || '<div class="review-empty">Belum ada usulan perubahan pada sesi ini. Saat agen mengubah file (mode Build + Terima izin otomatis), perubahan diterapkan langsung dan usulannya tercatat di sini.</div>'}`;
    }
  }

  async function probeMcp(serverId, btn) {
    if (btn) {
      btn.disabled = true;
      btn.textContent = "⏳ Memprobe…";
    }
    try {
      const res = await postJson("/api/mcp/probe", { server_id: serverId });
      if (res.mcp) state.mcp = res.mcp;
      toast(res.message || (res.ok ? "Probe selesai" : "Probe gagal"), res.ok ? "ok" : "err");
    } catch (e) {
      toast("Probe gagal: " + e.message, "err");
    }
    renderSidePanel();
    updateExtBadges();
  }
  async function probeAllMcp() {
    const servers = (state.mcp && state.mcp.servers) || [];
    for (const s of servers) {
      if (!s.enabled) continue;
      toast(`Memprobe ${s.id}…`);
      try {
        const res = await postJson("/api/mcp/probe", { server_id: s.id });
        if (res.mcp) state.mcp = res.mcp;
        toast(res.message || "", res.ok ? "ok" : "err");
      } catch (e) {
        toast("Probe " + s.id + " gagal: " + e.message, "err");
      }
    }
    renderSidePanel();
    updateExtBadges();
  }

  // ---------- Modal: model picker / sessions / workspace ----------
  function openModal(html, onMount) {
    const modal = $("#modal");
    $("#modalCard").innerHTML = html;
    modal.classList.remove("hidden");
    const close = $("#modalCloseBtn");
    if (close) close.addEventListener("click", closeModal);
    if (onMount) onMount();
  }
  function closeModal() {
    state.modal = null;
    $("#modal").classList.add("hidden");
  }
  function openModelPicker() {
    state.modelPicker = { provider: null, models: [], query: "" };
    renderModelPicker();
  }
  function renderModelPicker() {
    const mp = state.modelPicker;
    if (!mp.provider) {
      const q = (mp.query || "").toLowerCase();
      const sorted = [...state.providers].sort((a, b) => Number(b.configured) - Number(a.configured));
      const list = sorted.filter((p) => !q || p.id.toLowerCase().includes(q) || p.name.toLowerCase().includes(q)).slice(0, 120);
      const rows = list
        .map(
          (p) =>
            `<button class="picker-item" data-pick-provider="${esc(p.id)}"><span class="pi-dot ${p.configured ? "on" : ""}"></span><span class="pi-name">${esc(p.name)} <span style="color:var(--dim);font-family:var(--mono);font-size:11px">${esc(p.id)}</span></span><span class="pi-sub">${p.models} model${p.configured ? " · ✓ key" : ""}</span></button>`
        )
        .join("");
      openModal(
        `<div class="modal-head"><h3>Pilih Model — pilih penyedia</h3><button class="modal-close" id="modalCloseBtn">×</button></div>
         <div class="modal-search"><input id="pickerSearch" placeholder="Cari penyedia (318+ provider)…" value="${esc(mp.query || "")}" /></div>
         <div class="modal-body"><div class="picker-group">Penyedia (${list.length} ditampilkan)</div>${rows || '<div class="review-empty">Tidak ada penyedia cocok.</div>'}</div>`,
        () => {
          const inp = $("#pickerSearch");
          inp.focus();
          inp.addEventListener("input", () => {
            mp.query = inp.value;
            renderModelPicker();
            const again = $("#pickerSearch");
            if (again) {
              again.focus();
              again.setSelectionRange(again.value.length, again.value.length);
            }
          });
          $$("[data-pick-provider]").forEach((b) =>
            b.addEventListener("click", async () => {
              mp.provider = b.dataset.pickProvider;
              mp.models = [];
              renderModelPicker();
              try {
                const data = await api(`/api/models?provider=${encodeURIComponent(mp.provider)}`);
                mp.models = data.models || [];
              } catch (e) {
                toast("Gagal memuat model: " + e.message, "err");
              }
              renderModelPicker();
            })
          );
        }
      );
      return;
    }
    const q = (mp.query || "").toLowerCase();
    const prov = state.providers.find((p) => p.id === mp.provider);
    const activeModel = currentModel();
    const models = mp.models.filter((m) => !q || m.id.toLowerCase().includes(q) || (m.name || "").toLowerCase().includes(q));
    const rows = models
      .map((m) => {
        const id = `${mp.provider}:${m.id}`;
        const eff = m.reasoning && (m.effort_levels || []).length ? " · effort " + m.effort_levels.join("|") : "";
        const meta = `${m.reasoning ? "reasoning" : "fixed"}${eff}${m.context ? " · " + Math.round(m.context / 1000) + "k ctx" : ""}${m.cost_in ? " · $" + (m.cost_in / 1e6).toFixed(2) + "/M" : ""}`;
        return `<button class="picker-item ${id === activeModel ? "active" : ""}" data-pick-model="${esc(id)}"><span class="pi-name">${esc(m.name || m.id)} <span style="color:var(--dim);font-family:var(--mono);font-size:11px">${esc(m.id)}</span></span><span class="pi-sub">${esc(meta)}</span>${id === activeModel ? '<span class="pi-check">✓</span>' : ""}</button>`;
      })
      .join("");
    openModal(
      `<div class="modal-head"><button class="mini-btn" id="pickerBackBtn">← Penyedia</button><h3 style="margin-left:6px">${esc(prov ? prov.name : mp.provider)} <span style="color:var(--dim);font-weight:400;font-size:12px">${esc(mp.provider)}</span></h3><button class="modal-close" id="modalCloseBtn">×</button></div>
       <div class="modal-search"><input id="pickerSearch" placeholder="Cari model…" value="${esc(mp.query || "")}" /></div>
       <div class="modal-body"><div class="picker-group">${models.length} model · ${prov && prov.configured ? "API key ✓" : "API key belum diatur (bisa diatur di Pengaturan → Penyedia)"}</div>${rows || '<div class="review-empty">Tidak ada model (probe/discovery dulu untuk provider kustom).</div>'}</div>`,
      () => {
        const inp = $("#pickerSearch");
        inp.focus();
        inp.addEventListener("input", () => {
          mp.query = inp.value;
          renderModelPicker();
          const again = $("#pickerSearch");
          if (again) {
            again.focus();
            again.setSelectionRange(again.value.length, again.value.length);
          }
        });
        $("#pickerBackBtn").addEventListener("click", () => {
          mp.provider = null;
          mp.models = [];
          mp.query = "";
          renderModelPicker();
        });
        $$("[data-pick-model]").forEach((b) =>
          b.addEventListener("click", () => {
            const tab = ensureTab();
            tab.model = b.dataset.pickModel;
            tab.effort = null;
            closeModal();
            renderAll();
            refreshEffortUI();
            refreshContext().then(() => {
              if (state.sidePanel === "context") renderSidePanel();
            });
            toast("Model aktif: " + tab.model, "ok");
          })
        );
      }
    );
  }

  async function openEffortPicker() {
    const { provider, model } = modelParts();
    const info = modelInfo(provider, model);
    const tab = ensureTab();
    if (!info) {
      await ensureModels(provider);
    }
    const fresh = modelInfo(provider, model);
    if (!fresh || !fresh.reasoning || !(fresh.effort_levels || []).length) {
      toast("Model ini tidak mendukung pilihan reasoning effort (fixed).", "err");
      return;
    }
    const levels = fresh.effort_levels || [];
    const cur = tab.effort || null;
    const autoRow = `<button class="picker-item ${!cur ? "active" : ""}" data-effort="auto"><span class="pi-name">Auto${fresh.default_effort ? ` (default: ${esc(fresh.default_effort)})` : ""}</span><span class="pi-sub">biarkan model memilih effort</span>${!cur ? '<span class="pi-check">✓</span>' : ""}</button>`;
    const rows = levels
      .map(
        (l) =>
          `<button class="picker-item ${cur === l ? "active" : ""}" data-effort="${esc(l)}"><span class="pi-name">${esc(l)}</span><span class="pi-sub">${l === fresh.default_effort ? "default" : ""}</span>${cur === l ? '<span class="pi-check">✓</span>' : ""}</button>`
      )
      .join("");
    openModal(
      `<div class="modal-head"><h3>Reasoning Effort — ${esc(provider)} / ${esc(model)}</h3><button class="modal-close" id="modalCloseBtn">×</button></div>
       <div class="modal-body"><div class="picker-group">Level yang didukung model: ${levels.map(esc).join(" · ")}</div>${autoRow}${rows}</div>`,
      () => {
        $$("[data-effort]").forEach((b) =>
          b.addEventListener("click", () => {
            tab.effort = b.dataset.effort === "auto" ? null : b.dataset.effort;
            closeModal();
            renderAll();
            refreshEffortUI();
            toast("Effort: " + (tab.effort || "auto"), "ok");
          })
        );
      }
    );
  }

  async function openProjectsModal() {
    try {
      state.projects = await api("/api/projects");
    } catch (e) {
      toast("Gagal memuat daftar project: " + e.message, "err");
      return;
    }
    renderProjectsModal();
  }
  function renderProjectsModal() {
    const p = state.projects || {};
    const recent = (p.recent || [])
      .map(
        (dir) =>
          `<button class="picker-item" data-open-project="${esc(dir)}"><span class="pi-name">▣ ${esc(dir.split(/[\\/]/).filter(Boolean).pop() || dir)}</span><span class="pi-sub">${esc(dir)}</span></button>`
      )
      .join("");
    const home = p.home || "";
    openModal(
      `<div class="modal-head"><h3>Tambah / Ganti Project</h3><button class="modal-close" id="modalCloseBtn">×</button></div>
       <div class="modal-body">
         <div class="picker-group">Project aktif</div>
         <div class="prov-detail" style="margin-top:0"><div style="font-weight:700">▣ ${esc(p.current_name || "proyek")}</div><div class="panel-sub" style="font-family:var(--mono);margin-top:3px">${esc(p.current || "")}</div></div>
         ${recent ? `<div class="picker-group" style="margin-top:10px">Project terbaru</div>${recent}` : ""}
         <div class="picker-group" style="margin-top:10px">Buka folder project lain</div>
         <div class="prov-actions"><input id="projectPathInput" placeholder="Path folder project (mis. D:/proyek atau ~/proyek)" autocomplete="off" /><button class="mini-btn" id="pickFolderBtn">▤ Pilih Folder…</button><button class="mini-btn" id="openProjectBtn">Buka</button></div>
         <div class="picker-group" style="margin-top:14px">Buat project baru</div>
         <div class="prov-actions" style="margin-bottom:6px"><input id="projectParentInput" placeholder="Folder induk" value="${esc(home)}" autocomplete="off" /><button class="mini-btn" id="pickParentBtn">▤ Pilih…</button></div>
         <div class="prov-actions"><input id="projectNameInput" placeholder="nama-project-baru" autocomplete="off" /><button class="mini-btn" id="createProjectBtn">＋ Buat &amp; Buka</button></div>
         <div class="panel-sub" style="margin-top:8px">Project baru dibuat sebagai folder kosong lalu langsung dibuka sebagai workspace aktif (sesi, konteks, MCP, dan berkas mengikuti folder tersebut).</div>
       </div>`,
      () => {
        const bindPick = (btnId, targetInput, openAfter) => {
          const btn = $(btnId);
          if (!btn) return;
          btn.addEventListener("click", async () => {
            btn.disabled = true;
            const old = btn.textContent;
            btn.textContent = "⏳…";
            try {
              const res = await postJson("/api/project/pick", {});
              if (res.ok && res.path) {
                if (openAfter) await switchProject(res.path);
                else if (targetInput) $(targetInput).value = res.path;
              } else if (!res.cancelled) {
                toast(res.error || "Tidak ada folder dipilih.", "err");
              }
            } catch (e) {
              toast("Gagal membuka dialog folder: " + e.message, "err");
            } finally {
              btn.disabled = false;
              btn.textContent = old;
            }
          });
        };
        bindPick("#pickFolderBtn", "#projectPathInput", true);
        bindPick("#pickParentBtn", "#projectParentInput", false);
        const openBtn = $("#openProjectBtn");
        if (openBtn)
          openBtn.addEventListener("click", async () => {
            const path = ($("#projectPathInput").value || "").trim();
            if (!path) return toast("Masukkan path folder project.", "err");
            await switchProject(path);
          });
        const nameInput = $("#projectNameInput");
        if (nameInput)
          nameInput.addEventListener("keydown", (e) => {
            if (e.key === "Enter") {
              e.preventDefault();
              $("#createProjectBtn").click();
            }
          });
        const createBtn = $("#createProjectBtn");
        if (createBtn)
          createBtn.addEventListener("click", async () => {
            const name = ($("#projectNameInput").value || "").trim();
            const parent = ($("#projectParentInput").value || "").trim();
            if (!name) return toast("Nama project wajib diisi.", "err");
            try {
              const res = await postJson("/api/project/create", { name, parent });
              await afterProjectSwitch(res);
            } catch (e) {
              toast("Gagal membuat project: " + e.message, "err");
            }
          });
        $$("[data-open-project]").forEach((b) =>
          b.addEventListener("click", () => switchProject(b.dataset.openProject))
        );
      }
    );
  }
  async function switchProject(path) {
    try {
      const res = await postJson("/api/project/open", { path });
      await afterProjectSwitch(res);
    } catch (e) {
      toast("Gagal membuka project: " + e.message, "err");
    }
  }
  async function afterProjectSwitch(res) {
    closeModal();
    closePanel();
    state.tabs = [];
    tabSeq++;
    newTab();
    state.view = "welcome";
    state.context = null;
    state.mcp = null;
    state.jobs = [];
    state.files = [];
    state.selectedFile = null;
    state.fileContent = null;
    state.modelsCache = {};
    await loadBootstrap();
    toast("Project dibuka: " + (res.workspace_name || res.workspace || ""), "ok");
    refreshEffortUI();
  }

  async function openSessionsModal() {
    try {
      const data = await api("/api/sessions");
      state.sessions = data.sessions || [];
    } catch (e) {
      toast("Gagal memuat sesi: " + e.message, "err");
      state.sessions = [];
    }
    renderSessionsModal();
  }
  function renderSessionsModal() {
    const q = (state.sessionQuery || "").toLowerCase();
    const list = state.sessions.filter((s) => !q || String(s.preview || "").toLowerCase().includes(q) || String(s.id).includes(q));
    const rows = list
      .map(
        (s) =>
          `<button class="picker-item" data-session="${s.id}"><span class="pi-name">◉ Sesi #${s.id} — ${esc(s.preview || "tanpa judul")}</span><span class="pi-sub">${esc(s.updated_at || "")} · ${s.message_count} pesan</span></button>`
      )
      .join("");
    openModal(
      `<div class="modal-head"><h3>Riwayat Sesi Proyek</h3><button class="modal-close" id="modalCloseBtn">×</button></div>
       <div class="modal-search"><input id="sessionSearch" placeholder="Cari sesi…" value="${esc(state.sessionQuery || "")}" /></div>
       <div class="modal-body"><div class="picker-group">${list.length} sesi tersimpan di proyek ini</div>${rows || '<div class="review-empty">Belum ada sesi tersimpan.</div>'}</div>`,
      () => {
        const inp = $("#sessionSearch");
        inp.focus();
        inp.addEventListener("input", () => {
          state.sessionQuery = inp.value;
          renderSessionsModal();
          const again = $("#sessionSearch");
          if (again) {
            again.focus();
            again.setSelectionRange(again.value.length, again.value.length);
          }
        });
        $$("[data-session]").forEach((b) =>
          b.addEventListener("click", async () => {
            try {
              const data = await api(`/api/sessions/${b.dataset.session}`);
              const msgs = (data.messages || [])
                .filter((m) => m.role === "user" || m.role === "assistant")
                .filter((m) => m.role !== "assistant" || (m.text || "").trim())
                .map((m) => ({
                  role: m.role,
                  text: m.text || "",
                  model: m.model || data.model,
                  proposals: m.proposals || [],
                }));
              const title = (msgs.find((m) => m.role === "user")?.text || `Sesi #${data.id}`).slice(0, 38);
              closeModal();
              const cur = activeTab();
              if (cur && cur.messages.length === 0) {
                cur.sessionId = data.id;
                cur.title = title;
                cur.model = data.model || cur.model;
                cur.messages = msgs;
                cur.lastProposals = msgs.flatMap((m) => m.proposals || []);
                state.view = "chat";
                renderAll();
              } else {
                newTab({ title, sessionId: data.id, messages: msgs, model: data.model, lastProposals: msgs.flatMap((m) => m.proposals || []) });
              }
            } catch (e) {
              toast("Gagal memuat sesi: " + e.message, "err");
            }
          })
        );
      }
    );
  }

  // ---------- Settings ----------
  function openSettings(section = "general") {
    state.settingsSection = SETTINGS_ALIASES[section] || section;
    state.view = "settings";
    renderAll();
  }
  // ---------- Unified settings helpers (OpenCode settings.v3 + rune.settings, WorkBuddy config.js + app-config) ----------
  const SETTINGS_ALIASES = { prefs: "general", shortcuts: "keybinds", project: "workspaces", workspace: "workspaces", skills: "extensions" };
  function S(path, fallback) {
    let cur = state.settings;
    for (const key of String(path).split(".")) {
      if (cur === null || cur === undefined) return fallback;
      cur = cur[key];
    }
    return cur === undefined ? fallback : cur;
  }
  function buildPatch(path, value) {
    const parts = String(path).split(".");
    const root = {};
    let cur = root;
    parts.forEach((p, i) => {
      if (i === parts.length - 1) cur[p] = value;
      else {
        cur[p] = {};
        cur = cur[p];
      }
    });
    return root;
  }
  async function patchSettings(patch) {
    try {
      const res = await postJson("/api/settings", patch);
      if (res.ok && res.settings) {
        state.settings = res.settings;
        if (res.preferences) {
          state.prefs = { ...state.prefs, ...res.preferences };
          if (state.boot) state.boot.preferences = state.prefs;
        }
        toast("Pengaturan disimpan.", "ok");
      } else {
        toast(res.error || "Gagal menyimpan pengaturan.", "err");
      }
    } catch (e) {
      toast("Gagal menyimpan pengaturan: " + e.message, "err");
    }
    renderAll();
  }
  function rowToggle(path, title, desc) {
    const on = !!S(path, false);
    return `<div class="setting-row"><div><div class="sr-title">${esc(title)}</div>${desc ? `<div class="sr-desc">${esc(desc)}</div>` : ""}</div><button class="toggle ${on ? "on" : ""}" data-settings-path="${esc(path)}" data-settings-kind="bool" title="${esc(title)}"></button></div>`;
  }
  function rowSelect(path, title, desc, options) {
    const cur = String(S(path, ""));
    return `<div class="setting-row"><div><div class="sr-title">${esc(title)}</div>${desc ? `<div class="sr-desc">${esc(desc)}</div>` : ""}</div><select data-settings-path="${esc(path)}" data-settings-kind="text">${options.map(([v, l]) => `<option value="${esc(v)}" ${cur === String(v) ? "selected" : ""}>${esc(l)}</option>`).join("")}</select></div>`;
  }
  function rowNumber(path, title, desc, min, max, step = 1) {
    const cur = S(path, "");
    return `<div class="setting-row"><div><div class="sr-title">${esc(title)}</div>${desc ? `<div class="sr-desc">${esc(desc)}</div>` : ""}</div><input class="setting-input" type="number" min="${min}" max="${max}" step="${step}" value="${esc(cur)}" data-settings-path="${esc(path)}" data-settings-kind="number" style="min-width:110px" /></div>`;
  }
  function rowText(path, title, desc, placeholder = "") {
    const cur = S(path, "");
    return `<div class="setting-row"><div><div class="sr-title">${esc(title)}</div>${desc ? `<div class="sr-desc">${esc(desc)}</div>` : ""}</div><input class="setting-input" value="${esc(cur)}" placeholder="${esc(placeholder)}" data-settings-path="${esc(path)}" data-settings-kind="text" /></div>`;
  }
  function rowList(path, title, desc, placeholder = "pisahkan dengan koma") {
    const cur = S(path, []);
    const text = Array.isArray(cur) ? cur.join(", ") : "";
    return `<div class="setting-row"><div><div class="sr-title">${esc(title)}</div>${desc ? `<div class="sr-desc">${esc(desc)}</div>` : ""}</div><input class="setting-input" value="${esc(text)}" placeholder="${esc(placeholder)}" data-settings-path="${esc(path)}" data-settings-kind="list" /></div>`;
  }
  function rowTextarea(path, title, desc, maxlength = 4000, placeholder = "") {
    const cur = S(path, "");
    return `<div class="setting-row" style="align-items:flex-start;flex-direction:column;gap:8px"><div><div class="sr-title">${esc(title)}</div>${desc ? `<div class="sr-desc">${esc(desc)}</div>` : ""}</div><textarea class="setting-input" style="width:100%;min-height:110px;font-family:var(--sans);line-height:1.5" maxlength="${maxlength}" placeholder="${esc(placeholder)}" data-settings-path="${esc(path)}" data-settings-kind="text">${esc(cur)}</textarea></div>`;
  }
  function rowJson(path, title, desc) {
    let cur = "";
    try {
      cur = JSON.stringify(S(path, {}), null, 2);
    } catch {}
    return `<div class="setting-row" style="align-items:flex-start;flex-direction:column;gap:8px"><div><div class="sr-title">${esc(title)}</div>${desc ? `<div class="sr-desc">${esc(desc)}</div>` : ""}</div><textarea class="setting-input" style="width:100%;min-height:90px;font-family:var(--mono);font-size:12px" data-settings-path="${esc(path)}" data-settings-kind="json">${esc(cur)}</textarea></div>`;
  }
  function bindSettingsControls(root) {
    $$("[data-settings-path]", root).forEach((el) => {
      const path = el.dataset.settingsPath;
      const kind = el.dataset.settingsKind || "text";
      const save = () => {
        let value;
        if (kind === "bool") value = !S(path, false);
        else if (kind === "number") {
          value = Number(el.value);
          if (!Number.isFinite(value)) {
            toast("Nilai angka tidak valid.", "err");
            return;
          }
        } else if (kind === "json") {
          try {
            value = JSON.parse(el.value);
          } catch {
            toast("JSON tidak valid.", "err");
            return;
          }
        } else if (kind === "list") {
          value = el.value.split(",").map((s) => s.trim()).filter(Boolean);
        } else value = el.value;
        patchSettings(buildPatch(path, value));
      };
      if (el.tagName === "BUTTON" && kind === "bool") el.addEventListener("click", save);
      else el.addEventListener("change", save);
    });
    $$("[data-open-panel]", root).forEach((btn) => btn.addEventListener("click", () => openPanel(btn.dataset.openPanel)));
    $$("[data-action-projects]", root).forEach((btn) => btn.addEventListener("click", () => openProjectsModal()));
    const copy = $("#copyConfigBtn", root);
    if (copy) copy.addEventListener("click", () => {
      if (navigator.clipboard) navigator.clipboard.writeText(JSON.stringify(state.settings, null, 2)).then(() => toast("Konfigurasi disalin.", "ok"));
    });
    const saveCfg = $("#saveConfigBtn", root);
    if (saveCfg) saveCfg.addEventListener("click", () => {
      try {
        const parsed = JSON.parse($("#configJson").value);
        patchSettings(parsed);
      } catch (e) {
        toast("JSON tidak valid: " + e.message, "err");
      }
    });
    const refreshCfg = $("#refreshConfigBtn", root);
    if (refreshCfg) refreshCfg.addEventListener("click", async () => {
      try {
        const r = await api("/api/settings");
        state.settings = r.settings;
        if (r.path) state.settingsPath = r.path;
        toast("Konfigurasi dimuat ulang.", "ok");
        renderSettings();
      } catch (e) {
        toast(e.message, "err");
      }
    });
  }

  function renderSettings() {
    const sec = SETTINGS_ALIASES[state.settingsSection] || state.settingsSection;
    $$("#settingsNav button").forEach((b) => b.classList.toggle("active", b.dataset.sec === sec));
    const c = $("#settingsContent");
    const q = (state.settingsQuery || "").toLowerCase();
    const match = (text) => !q || text.toLowerCase().includes(q);
    if (sec === "general") {
      const timelineCats = [
        ["shell", "Shell"],
        ["edit", "Pengeditan"],
        ["thinking", "Pemikiran"],
        ["subagents", "Subagen"],
        ["notices", "Pemberitahuan"],
        ["tools", "Alat lainnya"],
        ["commentary", "Komentar"],
      ];
      const timelineRows = timelineCats
        .map(([key, label]) => {
          const hasDetails = ["shell", "edit", "thinking"].includes(key);
          return `<div class="setting-row" style="padding:9px 0"><div><div class="sr-title">${label}</div><div class="sr-desc">Timeline detail · ${key}</div></div><div style="display:flex;gap:6px"><select data-settings-path="general.timelineDetail.${key}.placement" data-settings-kind="text" style="min-width:130px">${["grouped", "expanded", "collapsed"].map((v) => `<option value="${v}" ${S(`general.timelineDetail.${key}.placement`, "grouped") === v ? "selected" : ""}>${v}</option>`).join("")}</select>${hasDetails ? `<select data-settings-path="general.timelineDetail.${key}.details" data-settings-kind="text" style="min-width:120px">${["collapsed", "expanded"].map((v) => `<option value="${v}" ${S(`general.timelineDetail.${key}.details`, "collapsed") === v ? "selected" : ""}>${v}</option>`).join("")}</select>` : ""}</div></div>`;
        })
        .join("");
      c.innerHTML = `
        <h2>Umum</h2><div class="sub">Preferensi umum — struktur & nama opsi mengikuti OpenCode desktop <code>settings.v3.general</code> dan WorkBuddy <code>Umum</code>.</div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">Perilaku Harness (kompatibel dengan preferensi lama)</div>
          ${rowSelect("appearance.tabLayout", "Tata letak", "Tampilkan sesi sebagai tab atau daftar di bilah sisi (OpenCode: appearance.tabLayout).", [["horizontal", "Tab (horizontal)"], ["vertical", "Samping (vertical)"]])}
          ${rowSelect("language.locale", "Bahasa", "Ubah bahasa tampilan untuk Harness (OpenCode: language.locale, WorkBuddy: appConfig.locale).", [["id", "Bahasa Indonesia"], ["en", "English"]])}
          ${rowSelect("workspaces.startIn", "Sesi baru dimulai di", "Pilih tempat sesi baru dimulai (OpenCode: workspaces.startIn).", [["project", "Proyek saat ini"], ["default", "Direktori bawaan"], ["lastUsed", "Terakhir digunakan"], ["newWorktree", "Worktree baru"]])}
          ${rowSelect("workspaces.worktree", "Worktree", "Worktree default atau baru untuk sesi (OpenCode: workspaces.worktree).", [["default", "Worktree bawaan"], ["new", "Worktree baru"]])}
          ${rowToggle("permissions.autoApprove", "Terima izin otomatis", "Izinkan agen mengedit file dan menjalankan perintah aman tanpa bertanya (OpenCode: permissions.autoApprove). Perintah destruktif tetap diblokir shell guard.")}
          ${rowToggle("general.showCustomAgents", "Tampilkan agen", "Tampilkan panel aktivitas agen & langkah tool real-time (OpenCode: general.showCustomAgents).")}
        </div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">OpenCode · general</div>
          ${rowToggle("general.autoSave", "Simpan otomatis", "OpenCode general.autoSave (default: true).")}
          ${rowToggle("general.showFileTree", "Tampilkan pohon berkas", "OpenCode general.showFileTree (default: true).")}
          ${rowToggle("general.releaseNotes", "Catatan rilis", "OpenCode general.releaseNotes (default: true).")}
          ${rowToggle("general.showNavigation", "Tampilkan navigasi", "OpenCode general.showNavigation (default: false).")}
          ${rowToggle("general.showSearch", "Tampilkan pencarian", "OpenCode general.showSearch (default: true).")}
          ${rowToggle("general.showTerminal", "Tampilkan terminal", "OpenCode general.showTerminal (default: false).")}
          ${rowToggle("general.showTurnDiffs", "Tampilkan diff per giliran", "OpenCode general.showTurnDiffs (default: true).")}
          ${rowToggle("general.foldUserMessages", "Lipat pesan pengguna", "OpenCode general.foldUserMessages (default: true).")}
          ${rowToggle("general.wrapCodeBlocks", "Bungkus blok kode", "OpenCode general.wrapCodeBlocks (default: true).")}
          ${rowToggle("general.sharedSidePanel", "Panel samping bersama", "OpenCode general.sharedSidePanel (default: true).")}
          ${rowToggle("general.mobileDiffWrap", "Bungkus diff seluler", "OpenCode general.mobileDiffWrap (default: true).")}
          ${rowSelect("general.backgroundActivity", "Aktivitas latar belakang", "OpenCode general.backgroundActivity (default: left).", [["left", "Kiri"], ["right", "Kanan"], ["hidden", "Tersembunyi"]])}
          ${rowSelect("general.timelineWidth", "Lebar timeline", "OpenCode general.timelineWidth (default: comfortable).", [["comfortable", "Nyaman"], ["compact", "Ringkas"], ["wide", "Lebar"]])}
          ${rowSelect("general.sidebarOrganize", "Susunan sidebar", "OpenCode general.sidebarOrganize (default: list).", [["list", "Daftar"], ["tabs", "Tab"]])}
          ${rowSelect("general.mobileTitlebarPosition", "Posisi titlebar seluler", "OpenCode general.mobileTitlebarPosition (default: top).", [["top", "Atas"], ["bottom", "Bawah"]])}
          ${rowSelect("general.followUpBehavior", "Perilaku tindak lanjut", "OpenCode general.followUpBehavior (default: steer).", [["steer", "Arahkan"], ["queue", "Antrekan"]])}
          ${rowSelect("general.questionSubmitKey", "Tombol kirim pertanyaan", "OpenCode general.questionSubmitKey (default: enter).", [["enter", "Enter"], ["ctrl+enter", "Ctrl+Enter"], ["alt+enter", "Alt+Enter"]])}
        </div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">OpenCode · general.timelineDetail</div>
          ${timelineRows}
        </div>`;
    } else if (sec === "appearance") {
      c.innerHTML = `
        <h2>Tampilan</h2><div class="sub">Struktur mengikuti OpenCode desktop <code>settings.v3.appearance</code> + <code>rune.settings</code> dan WorkBuddy preferensi <code>theme</code>/<code>fontSize</code>.</div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">OpenCode · appearance</div>
          ${rowNumber("appearance.fontSize", "Font UI (ukuran)", "OpenCode appearance.fontSize (default: 14; WorkBuddy: 12–24).", 12, 24)}
          ${rowText("appearance.mono", "Font kode", "OpenCode appearance.mono (default kosong = font sistem).")}
          ${rowText("appearance.sans", "Font antarmuka", "OpenCode appearance.sans (default kosong = font sistem).")}
          ${rowText("appearance.terminal", "Font terminal", "OpenCode appearance.terminal (default kosong = font sistem).")}
          ${rowSelect("appearance.tabLayout", "Tata letak tab", "OpenCode appearance.tabLayout (default: horizontal).", [["horizontal", "Horizontal"], ["vertical", "Vertikal"]])}
          ${rowToggle("appearance.sidebarOpen", "Panel samping terbuka", "OpenCode appearance.sidebarOpen (default: true).")}
          ${rowSelect("appearance.reduceMotion", "Kurangi animasi", "OpenCode appearance.reduceMotion (default: system).", [["system", "Ikuti sistem"], ["always", "Selalu"], ["never", "Tidak pernah"]])}
        </div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">OpenCode · rune.settings</div>
          ${rowSelect("rune.appearance", "Skema warna", "OpenCode rune.settings.appearance (default: system).", [["system", "Otomatis (Bawaan)"], ["light", "Terang"], ["dark", "Gelap"]])}
          ${rowSelect("rune.theme", "Tema", "OpenCode rune.settings.theme (default: opencode; state teramati: amoled).", [["opencode", "OpenCode"], ["amoled", "AMOLED"], ["tokyonight", "Tokyonight"], ["dracula", "Dracula"], ["nord", "Nord"], ["github", "GitHub"], ["gruvbox", "Gruvbox"], ["catppuccin", "Catppuccin"], ["solarized", "Solarized"]])}
          ${rowSelect("rune.terminalPlacement", "Penempatan terminal", "OpenCode rune.settings.terminalPlacement (default: side).", [["side", "Samping"], ["bottom", "Bawah"]])}
          ${rowToggle("rune.spellcheck", "Pemeriksa ejaan", "OpenCode rune.settings.spellcheck (default: true).")}
          ${rowList("rune.spellcheckLanguages", "Bahasa pemeriksa ejaan", "OpenCode rune.settings.spellcheckLanguages (default: []).")}
          ${rowSelect("rune.fileLinks", "Tautan berkas", "OpenCode rune.settings.fileLinks (default: side-panel).", [["side-panel", "Panel samping"], ["editor", "Editor"], ["browser", "Peramban"]])}
          ${rowToggle("rune.keepScreenActive", "Layar tetap aktif", "OpenCode rune.settings.keepScreenActive (default: false).")}
          ${rowSelect("rune.textRenderer", "Perender teks", "OpenCode rune.settings.textRenderer (default: default).", [["default", "Default"], ["smooth", "Halus"]])}
          ${rowSelect("rune.renderer", "Perender", "OpenCode rune.settings.renderer (default: auto).", [["auto", "Otomatis"], ["gpu", "GPU"], ["cpu", "CPU"]])}
          ${rowNumber("rune.terminalFont", "Ukuran font terminal", "OpenCode rune.settings.terminalFont (default: 3).", 1, 10)}
          ${rowToggle("rune.scrollToBottomOnSubmit", "Gulir ke bawah saat kirim", "OpenCode rune.settings.scrollToBottomOnSubmit (default: true).")}
          ${rowToggle("rune.pinchZoom", "Cubit untuk zoom", "OpenCode rune.settings.pinchZoom (default: true).")}
          ${rowToggle("rune.closeToTray", "Tutup ke baki sistem", "OpenCode rune.settings.closeToTray (default: false).")}
          ${rowToggle("rune.keepServiceRunning", "Tetap berjalan di latar belakang", "OpenCode rune.settings.keepServiceRunning (default: true).")}
        </div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">WorkBuddy · preferensi tampilan</div>
          ${rowSelect("workbuddy.preferences.theme", "Tema (WorkBuddy)", "WorkBuddy preferences.theme (default: auto).", [["auto", "Otomatis"], ["light", "Terang"], ["dark", "Gelap"]])}
          ${rowNumber("workbuddy.preferences.fontSize", "Ukuran font (WorkBuddy)", "WorkBuddy preferences.fontSize (default: 14; min 12, maks 24) — tersinkron dengan appearance.fontSize.", 12, 24)}
          ${rowNumber("workbuddy.preferences.fontSizeLevel", "Level ukuran font", "WorkBuddy preferences.fontSizeLevel (default: 2; min 1, maks 6).", 1, 6)}
        </div>`;
    } else if (sec === "notifications") {
      c.innerHTML = `
        <h2>Notifikasi &amp; Suara</h2><div class="sub">Mengikuti OpenCode desktop <code>settings.v3.notifications</code> dan <code>settings.v3.sounds</code>.</div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">Notifikasi</div>
          ${rowToggle("notifications.agent", "Agen", "Notifikasi saat agen selesai atau memerlukan perhatian (default: true).")}
          ${rowToggle("notifications.permissions", "Izin", "Notifikasi saat izin diperlukan (default: true).")}
          ${rowToggle("notifications.questions", "Pertanyaan", "Notifikasi saat agen mengajukan pertanyaan (default: true).")}
          ${rowToggle("notifications.errors", "Kesalahan", "Notifikasi saat terjadi kesalahan (default: true).")}
          ${rowToggle("notifications.previews", "Pratinjau", "Notifikasi pratinjau (default: true).")}
        </div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">Efek suara</div>
          ${rowToggle("sounds.agentEnabled", "Suara agen", "Mainkan suara saat agen selesai atau memerlukan perhatian (default: true).")}
          ${rowText("sounds.agent", "Suara agen", "OpenCode sounds.agent (default: yup-04).")}
          ${rowToggle("sounds.permissionsEnabled", "Suara izin", "Mainkan suara saat izin diperlukan (default: true).")}
          ${rowText("sounds.permissions", "Suara izin", "OpenCode sounds.permissions (default: bip-bop-03).")}
          ${rowToggle("sounds.questionsEnabled", "Suara pertanyaan", "Mainkan suara saat agen mengajukan pertanyaan (default: true).")}
          ${rowText("sounds.questions", "Suara pertanyaan", "OpenCode sounds.questions (default: staplebops-05).")}
          ${rowToggle("sounds.errorsEnabled", "Suara kesalahan", "Mainkan suara saat terjadi kesalahan (default: false).")}
          ${rowText("sounds.errors", "Suara kesalahan", "OpenCode sounds.errors (default: nope-03).")}
          ${rowToggle("sounds.interfaceEnabled", "Suara antarmuka", "Mainkan suara halus saat logo teks muncul (default: true).")}
        </div>`;
    } else if (sec === "navigation") {
      c.innerHTML = `
        <h2>Navigasi</h2><div class="sub">Mengikuti OpenCode desktop <code>settings.v3.navigation</code>.</div>
        <div class="settings-card">
          ${rowSelect("navigation.mode", "Navigasi", "Simpan sesi sebagai tab atau daftar (default: tabs).", [["tabs", "Tab"], ["list", "Daftar"]])}
          ${rowSelect("navigation.sidebarSort", "Urutkan sidebar", "OpenCode navigation.sidebarSort (default: recent).", [["recent", "Terbaru"], ["created", "Dibuat"], ["alpha", "Alfabetis"]])}
          ${rowSelect("navigation.groupBy", "Kelompokkan menurut", "OpenCode navigation.groupBy (default: none).", [["none", "Jangan kelompokkan"], ["project", "Proyek"], ["server", "Server"]])}
          ${rowSelect("navigation.manualGroupBy", "Grup manual", "OpenCode navigation.manualGroupBy (default: none).", [["none", "Tidak ada"], ["project", "Proyek"], ["server", "Server"]])}
          ${rowSelect("navigation.rowDetails", "Detail baris", "OpenCode navigation.rowDetails (default: compact).", [["compact", "Ringkas"], ["comfortable", "Nyaman"], ["detailed", "Terperinci"]])}
          ${rowSelect("navigation.hideAction", "Tindakan sembunyikan", "OpenCode navigation.hideAction (default: ask).", [["ask", "Tanya"], ["archive", "Arsipkan"], ["hide", "Sembunyikan"]])}
          ${rowList("navigation.rowActions", "Tindakan baris", "OpenCode navigation.rowActions (default: []).")}
          ${rowToggle("navigation.showProject", "Tampilkan proyek", "OpenCode navigation.showProject (default: false).")}
          ${rowToggle("navigation.showServer", "Tampilkan server", "OpenCode navigation.showServer (default: false).")}
          ${rowToggle("navigation.showTime", "Tampilkan waktu", "OpenCode navigation.showTime (default: false).")}
          ${rowToggle("navigation.showCount", "Tampilkan jumlah", "OpenCode navigation.showCount (default: true).")}
          ${rowToggle("navigation.subagents", "Tampilkan subagen", "OpenCode navigation.subagents (default: false).")}
        </div>`;
    } else if (sec === "permissions") {
      c.innerHTML = `
        <h2>Izin &amp; Keamanan</h2><div class="sub">OpenCode <code>settings.v3.permissions</code> + WorkBuddy <code>preferences.localTaskPermissionMode</code>, <code>sandboxSafetyEnabled</code>, dan izin browser/computer-use.</div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">OpenCode · permissions</div>
          ${rowToggle("permissions.autoApprove", "Terima izin otomatis", "Izinkan agen mengedit file dan menjalankan perintah aman tanpa bertanya (default: true). Perintah destruktif tetap diblokir shell guard.")}
          ${rowJson("permissions.autoApproveProjects", "Proyek dengan izin otomatis", "OpenCode permissions.autoApproveProjects (default: {}).")}
        </div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">WorkBuddy · keamanan</div>
          ${rowSelect("workbuddy.preferences.localTaskPermissionMode", "Mode izin tugas lokal", "WorkBuddy preferences.localTaskPermissionMode (default: default-sandbox).", [["default-sandbox", "Default sandbox"], ["full-access", "Akses penuh"]])}
          ${rowToggle("workbuddy.preferences.sandboxSafetyEnabled", "Keamanan sandbox", "WorkBuddy sandboxSafetyEnabled (default: true; tersinkron ke appConfig).")}
          ${rowToggle("workbuddy.appConfig.browserControlEnabled", "Kontrol peramban", "WorkBuddy appConfig.browserControlEnabled (default: false).")}
          ${rowToggle("workbuddy.appConfig.computerUseEnabled", "Computer use", "WorkBuddy appConfig.computerUseEnabled (default: false).")}
          ${rowList("workbuddy.appConfig.computerUseBlockedApps", "Aplikasi diblokir untuk computer use", "WorkBuddy appConfig.computerUseBlockedApps (default: []).")}
        </div>`;
    } else if (sec === "personalization") {
      c.innerHTML = `
        <h2>Personalisasi</h2><div class="sub">Mengikuti WorkBuddy <code>app-config.json → personalization</code>.</div>
        <div class="settings-card">
          ${rowSelect("workbuddy.appConfig.personalization.toneStyle", "Gaya balasan", "WorkBuddy personalization.toneStyle (default: default).", [["default", "Default"], ["professional", "Profesional"], ["friendly", "Ramah"], ["straightforward", "Sederhana"], ["creative", "Kreatif"], ["efficient", "Efisien"], ["sarcastic", "Sarkastik"], ["socratic", "Sokratik"]])}
          ${rowTextarea("workbuddy.appConfig.personalization.customPrompt", "Instruksi untuk Harness", "WorkBuddy personalization.customPrompt (default kosong).", 4000, "mis. Jawab sesingkat mungkin dan mulai dengan kesimpulan")}
          ${rowToggle("workbuddy.appConfig.personalization.loadingTips", "Sapaan saat memuat", "WorkBuddy personalization.loadingTips (default: true).")}
          ${rowToggle("workbuddy.appConfig.personalization.fileChanges", "Tampilkan proses modifikasi file", "WorkBuddy personalization.fileChanges (default: true).")}
          ${rowToggle("workbuddy.appConfig.personalization.homeTaskRecommend", "Saran tugas di beranda", "WorkBuddy personalization.homeTaskRecommend (default: true).")}
          ${rowToggle("workbuddy.appConfig.personalization.followUpRecommend", "Saran lanjutan", "WorkBuddy personalization.followUpRecommend (default: true).")}
        </div>`;
    } else if (sec === "memory") {
      c.innerHTML = `
        <h2>Memori</h2><div class="sub">Pengaturan memori WorkBuddy (<code>app-config</code>) dan berkas memori lokal Harness.</div>
        <div class="settings-card">
          ${rowToggle("workbuddy.appConfig.disableLocalSkillsMemory", "Nonaktifkan memori skill lokal", "WorkBuddy appConfig.disableLocalSkillsMemory (default: false).")}
          ${rowToggle("workbuddy.appConfig.personalization.loadingTips", "Sapaan saat memuat", "WorkBuddy personalization.loadingTips (default: true).")}
          <div class="setting-row"><div><div class="sr-title">Berkas memori proyek</div><div class="sr-desc">Harness menyimpan memori kerja di <code>.workbuddy-ai/memory/</code> (proyek) dan tidak diubah oleh pengaturan ini.</div></div><span class="badge-soft">lokal</span></div>
        </div>`;
    } else if (sec === "keybinds") {
      const rows = [
        ["Ctrl + T", "Sesi baru"],
        ["Ctrl + W", "Tutup sesi aktif"],
        ["Ctrl + ,", "Buka pengaturan"],
        ["Ctrl + B", "Panel berkas"],
        ["Ctrl + \\", "Tampilkan / sembunyikan panel samping"],
        ["Ctrl + K", "Cari sesi"],
        ["Ctrl + I", "Fokus ke input"],
        ["Alt + ↑ / Alt + ↓", "Sesi sebelumnya / berikutnya"],
        ["Enter", "Kirim pesan"],
        ["Shift + Enter", "Baris baru"],
        ["Esc", "Hentikan tugas / tutup modal / menu"],
      ];
      c.innerHTML = `<h2>Pintasan</h2><div class="sub">OpenCode <code>settings.v3.keybinds</code> + pintasan bawaan Harness.</div>
        <div class="settings-card"><div class="panel-sub" style="margin-bottom:8px">Pintasan Harness</div><table class="kv-table">${rows.map(([k, v]) => `<tr><td><kbd>${esc(k)}</kbd></td><td>${esc(v)}</td></tr>`).join("")}</table></div>
        <div class="settings-card">${rowJson("keybinds", "keybinds (OpenCode)", "OpenCode settings.v3.keybinds (default: {}).")}</div>`;
    } else if (sec === "providers") {
      const qq = (state.providerQuery || "").toLowerCase();
      const sorted = [...state.providers].sort((a, b) => Number(b.configured) - Number(a.configured) || a.name.localeCompare(b.name));
      const list = sorted.filter((p) => !qq || p.id.toLowerCase().includes(qq) || p.name.toLowerCase().includes(qq) || (p.api || "").toLowerCase().includes(qq)).slice(0, 150);
      const rows = list
        .map((p) => `<div class="prov-row" data-prov-row="${esc(p.id)}"><span class="pi-dot ${p.configured ? "on" : ""}" style="width:8px;height:8px;border-radius:50%;background:${p.configured ? "var(--green)" : "var(--dim)"};flex-shrink:0"></span><div style="min-width:0"><div class="p-name">${esc(p.name)} <span class="p-id">${esc(p.id)}</span></div></div><span class="p-api">${esc(p.api || "")}</span><span class="prov-status ${p.configured ? "on" : ""}">${p.configured ? "✓ key" : "belum"}</span></div>`)
        .join("");
      const sel = state.selectedProvider ? state.providers.find((p) => p.id === state.selectedProvider) : null;
      const detail = sel
        ? `<div class="prov-detail"><div style="font-weight:700;margin-bottom:4px">${esc(sel.name)} <span class="p-id">${esc(sel.id)}</span></div><div class="mcp-kv"><span class="k">Base URL</span><span class="v">${esc(sel.api)}</span></div><div class="mcp-kv"><span class="k">Protokol</span><span class="v">${esc(sel.protocol)}</span></div><div class="mcp-kv"><span class="k">Env key</span><span class="v">${esc((sel.env || []).join(" / "))}</span></div><div class="mcp-kv"><span class="k">Model</span><span class="v">${sel.models} model chat</span></div><div class="prov-actions"><input type="password" id="provKeyInput" placeholder="Tempel API key ${esc(sel.name)}…" autocomplete="off" /><button class="mini-btn" id="provSaveKey">Simpan API Key</button>${sel.configured ? '<button class="mini-btn danger" id="provLogout">Hapus</button>' : ""}</div><div class="panel-sub" style="margin-top:7px">Key disimpan di ~/.harness/.env (0600/atomic). Env var standar juga terbaca.</div></div>`
        : "";
      c.innerHTML = `
        <h2>Penyedia</h2><div class="sub">Kelola API key & base URL penyedia. Klik penyedia untuk memasang API key — cukup tempel key, base URL sudah bawaan.</div>
        <div class="settings-card"><input class="setting-input" id="provSearch" style="width:100%;margin-bottom:10px" placeholder="Cari penyedia (318+ provider)…" value="${esc(state.providerQuery || "")}" /><div class="prov-list">${rows || '<div class="review-empty">Tidak ada penyedia cocok.</div>'}</div>${detail}</div>`;
      const inp = $("#provSearch");
      inp.addEventListener("input", () => {
        state.providerQuery = inp.value;
        renderSettings();
        const again = $("#provSearch");
        if (again) {
          again.focus();
          again.setSelectionRange(again.value.length, again.value.length);
        }
      });
      $$("[data-prov-row]").forEach((r) =>
        r.addEventListener("click", () => {
          state.selectedProvider = r.dataset.provRow;
          renderSettings();
        })
      );
      const saveBtn = $("#provSaveKey");
      if (saveBtn)
        saveBtn.addEventListener("click", async () => {
          const key = ($("#provKeyInput").value || "").trim();
          if (!key) return toast("Tempel API key terlebih dahulu.", "err");
          try {
            const res = await postJson("/api/provider/key", { provider: sel.id, api_key: key });
            toast(`API key '${sel.id}' tersimpan (${res.env_key}).`, "ok");
            await loadBootstrap();
            renderSettings();
          } catch (e) {
            toast("Gagal menyimpan: " + e.message, "err");
          }
        });
      const lo = $("#provLogout");
      if (lo)
        lo.addEventListener("click", async () => {
          try {
            await postJson("/api/provider/logout", { provider: sel.id });
            toast(`API key '${sel.id}' dihapus.`, "ok");
            await loadBootstrap();
            renderSettings();
          } catch (e) {
            toast("Gagal menghapus: " + e.message, "err");
          }
        });
    } else if (sec === "models") {
      const configured = state.providers.filter((p) => p.configured);
      const active = currentModel();
      const curProv = active.split(":")[0];
      const prov = state.providers.find((p) => p.id === curProv);
      c.innerHTML = `
        <h2>Model</h2><div class="sub">Pilih model default dari penyedia yang sudah memiliki API key. Model aktif sekarang: <b style="color:var(--gold)">${esc(active)}</b>.</div>
        <div class="settings-card"><div class="panel-sub" style="margin-bottom:8px">Penyedia terkonfigurasi (${configured.length})</div>
          <div class="model-grid">${configured.map((p) => `<button class="model-card ${p.id === curProv ? "active" : ""}" data-model-prov="${esc(p.id)}"><div class="m-id">${esc(p.name)}</div><div class="m-name">${esc(p.id)} · ${p.models} model</div><div class="m-meta">${esc(p.api)}</div></button>`).join("") || '<div class="review-empty">Belum ada penyedia dengan API key.</div>'}</div>
        </div>
        <div class="settings-card"><div class="panel-sub" style="margin-bottom:8px">Model dari ${esc(prov ? prov.name : curProv)} — klik untuk menjadikan default</div><div id="settingsModels" class="model-grid"><div class="panel-sub">Memuat model…</div></div></div>`;
      $$("[data-model-prov]").forEach((b) =>
        b.addEventListener("click", () => {
          const tab = ensureTab();
          // temporarily preview models by switching provider only in modal picker; simpler: open picker at provider
          state.modelPicker = { provider: b.dataset.modelProv, models: [], query: "" };
          api(`/api/models?provider=${encodeURIComponent(b.dataset.modelProv)}`)
            .then((data) => {
              state.modelPicker.models = data.models || [];
              renderModelPicker();
            })
            .catch((e) => toast("Gagal memuat model: " + e.message, "err"));
        })
      );
      api(`/api/models?provider=${encodeURIComponent(curProv)}`)
        .then((data) => {
          const box = $("#settingsModels");
          if (!box) return;
          const models = data.models || [];
          box.innerHTML = models
            .map((m) => {
              const id = `${curProv}:${m.id}`;
              return `<button class="model-card ${id === active ? "active" : ""}" data-set-default="${esc(id)}"><div class="m-id">${esc(m.id)}</div><div class="m-name">${esc(m.name || m.id)}</div><div class="m-meta">${m.reasoning ? "reasoning" : "fixed"}${m.context ? " · " + Math.round(m.context / 1000) + "k ctx" : ""}</div></button>`;
            })
            .join("") || '<div class="review-empty">Tidak ada model.</div>';
          $$("[data-set-default]", box).forEach((b) =>
            b.addEventListener("click", async () => {
              try {
                await postJson("/api/model/default", { model: b.dataset.setDefault });
                const tab = ensureTab();
                tab.model = b.dataset.setDefault;
                state.boot.model = b.dataset.setDefault;
                toast("Model default: " + b.dataset.setDefault, "ok");
                renderAll();
                renderSettings();
              } catch (e) {
                toast("Gagal: " + e.message, "err");
              }
            })
          );
        })
        .catch(() => {});
    } else if (sec === "extensions") {
      const b = state.boot || {};
      const plugins = b.plugins || [];
      const skills = b.skills || [];
      c.innerHTML = `
        <h2>Ekstensi</h2><div class="sub">MCP, Plugin, dan Keahlian yang terpasang di Harness (OpenCode <code>Ekstensi</code> / WorkBuddy <code>Agen</code>).</div>
        <div class="settings-card">
          <div class="setting-row"><div><div class="sr-title">MCP Server</div><div class="sr-desc">${b.extensions ? b.extensions.mcp : 0} aktif dari ${b.mcp ? b.mcp.total_servers : 0} terpasang · ${b.mcp ? b.mcp.active_tools : 0} tool terdeteksi</div></div><button class="mini-btn" data-open-panel="mcp">◈ Buka MCP Inspector</button></div>
          <div class="setting-row"><div><div class="sr-title">Plugin</div><div class="sr-desc">${plugins.length} plugin terpasang</div></div><span class="badge-soft">${b.extensions ? b.extensions.plugins : 0} aktif</span></div>
          <div class="setting-row"><div><div class="sr-title">Keahlian</div><div class="sr-desc">${skills.length} skill terdeteksi</div></div><span class="badge-soft">${b.extensions ? b.extensions.skills : 0} aktif</span></div>
        </div>
        ${plugins.length ? `<div class="settings-card"><div class="panel-sub" style="margin-bottom:8px">Plugin terpasang</div>${plugins.map((p) => `<div class="prov-row" style="margin-bottom:6px"><div><div class="p-name">${esc(p.name)}</div><div class="p-id">${esc(p.id)}</div></div><span class="prov-status ${p.enabled ? "on" : ""}" style="margin-left:auto">${p.enabled ? "aktif" : "nonaktif"}</span></div>`).join("")}</div>` : ""}
        <div class="settings-card"><div class="panel-sub" style="margin-bottom:8px">Keahlian</div>${skills.map((s) => `<div class="prov-row" style="margin-bottom:6px"><div style="min-width:0"><div class="p-name">${esc(s.name)}</div><div class="p-id">${esc(s.id)} · ${esc(s.origin)}</div><div class="panel-sub" style="margin-top:3px">${esc((s.description || "").slice(0, 140))}</div></div><span class="prov-status ${s.enabled ? "on" : ""}" style="margin-left:auto">${s.enabled ? "aktif" : "nonaktif"}</span></div>`).join("") || '<div class="review-empty">Belum ada skill. Tambahkan lewat TUI /skills atau folder ~/.harness/skills.</div>'}</div>`;
    } else if (sec === "workspaces") {
      const b = state.boot || {};
      const lastUsed = S("workspaces.lastUsed", {});
      const lastUsedCount = lastUsed && typeof lastUsed === "object" ? Object.keys(lastUsed).length : 0;
      c.innerHTML = `
        <h2>Ruang Kerja</h2><div class="sub">OpenCode <code>settings.v3.workspaces</code> + informasi proyek aktif Harness.</div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">OpenCode · workspaces</div>
          ${rowSelect("workspaces.startIn", "Sesi baru dimulai di", "OpenCode workspaces.startIn (default: project).", [["project", "Proyek saat ini"], ["default", "Direktori bawaan"], ["lastUsed", "Terakhir digunakan"], ["newWorktree", "Worktree baru"]])}
          ${rowSelect("workspaces.worktree", "Worktree", "OpenCode workspaces.worktree (default: default).", [["default", "Worktree bawaan"], ["new", "Worktree baru"]])}
          <div class="setting-row"><div><div class="sr-title">workspaces.lastUsed</div><div class="sr-desc">OpenCode menyimpan worktree terakhir per proyek (default: {}).</div></div><span class="badge-soft">${lastUsedCount} entri</span></div>
        </div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">Proyek aktif</div>
          <table class="kv-table">
            <tr><td>Nama proyek</td><td>${esc(b.workspace_name || "")}</td></tr>
            <tr><td>Path</td><td style="font-family:var(--mono);font-size:12px">${esc(b.workspace || "")}</td></tr>
            <tr><td>Model aktif</td><td>${esc(currentModel())}</td></tr>
            <tr><td>Sesi tersimpan</td><td>${(b.sessions || []).length} sesi</td></tr>
            <tr><td>MCP aktif</td><td>${b.extensions ? b.extensions.mcp : 0} server</td></tr>
            <tr><td>Tab terbuka</td><td>${state.tabs.length} tab</td></tr>
          </table>
          <div class="prov-actions"><button class="mini-btn" data-action-projects="1">＋ Tambah / ganti project</button><button class="mini-btn" data-open-panel="files">▤ Buka panel berkas</button><button class="mini-btn" data-open-panel="terminal">▣ Buka terminal</button></div>
        </div>`;
    } else if (sec === "advanced") {
      c.innerHTML = `
        <h2>Canggih</h2><div class="sub">Pengaturan lanjutan OpenCode <code>rune.settings</code> dan WorkBuddy <code>app-config</code>.</div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">OpenCode · rune.settings</div>
          ${rowToggle("rune.disableLocalServer", "Nonaktifkan server lokal", "OpenCode rune.settings.disableLocalServer (default: false).")}
          ${rowToggle("rune.backgroundNoticeShown", "Pemberitahuan latar belakang ditampilkan", "OpenCode rune.settings.backgroundNoticeShown (default: true).")}
          ${rowToggle("rune.chatgptPlanWelcomeSeen", "Panduan paket ChatGPT dilihat", "OpenCode rune.settings.chatgptPlanWelcomeSeen (default: false).")}
          ${rowToggle("rune.developer.rewind", "Developer · rewind", "OpenCode rune.settings.developer.rewind (default: false).")}
          ${rowToggle("rune.terminal.optionAsMeta", "Terminal · option sebagai Meta", "OpenCode rune.settings.terminal.optionAsMeta (default: false).")}
          ${rowText("rune.terminal.leaderKey", "Terminal · leader key", "OpenCode rune.settings.terminal.leaderKey (default: null).")}
        </div>
        <div class="settings-card">
          <div class="panel-sub" style="margin-bottom:4px">WorkBuddy · app-config</div>
          ${rowToggle("workbuddy.appConfig.disableAgentTeams", "Nonaktifkan tim agen", "WorkBuddy appConfig.disableAgentTeams (default: true).")}
          ${rowNumber("workbuddy.appConfig.prewarmPoolSize", "Ukuran prewarm pool", "WorkBuddy appConfig.prewarmPoolSize (default: 1).", 0, 64)}
        </div>`;
    } else if (sec === "config") {
      const path = state.settingsPath || "~/.harness/settings.json";
      c.innerHTML = `
        <h2>Konfigurasi</h2><div class="sub">Hasil akhir konfigurasi efektif — struktur OpenCode desktop (<code>settings.v3</code> + <code>rune.settings</code> + <code>language</code>/<code>model</code>) dan WorkBuddy (<code>preferences</code> + <code>appConfig</code>).</div>
        <div class="settings-card">
          <div class="setting-row"><div><div class="sr-title">Berkas konfigurasi</div><div class="sr-desc" style="font-family:var(--mono);font-size:11.5px">${esc(path)}</div></div><div style="display:flex;gap:6px"><button class="mini-btn" id="refreshConfigBtn">↻ Muat ulang</button><button class="mini-btn" id="copyConfigBtn">Salin JSON</button><button class="mini-btn" id="saveConfigBtn">Simpan JSON</button></div></div>
          <textarea id="configJson" class="setting-input" spellcheck="false" style="width:100%;min-height:460px;font-family:var(--mono);font-size:11.5px;line-height:1.5;white-space:pre">${esc(JSON.stringify(state.settings || {}, null, 2))}</textarea>
        </div>`;
    } else if (sec === "about") {
      const b = state.boot || {};
      c.innerHTML = `
        <h2>Tentang Harness</h2><div class="sub">Satu Harness, semua model.</div>
        <div class="settings-card" style="display:flex;gap:16px;align-items:center"><img src="/logo.png" style="width:64px;height:64px;border-radius:16px;border:1px solid rgba(236,176,98,0.3)" /><div><div style="font-size:18px;font-weight:800;color:var(--gold);letter-spacing:0.08em">HARNESS <span style="color:var(--dim);font-size:12px;font-weight:400">v${esc(b.version || "")}</span></div><div class="panel-sub" style="margin-top:4px">AI coding harness native Rust — 318+ provider bawaan, MCP Inspector, background jobs, konteks transparan, dan antarmuka desktop batik/wayang.</div></div></div>
        <div class="settings-card"><table class="kv-table">
          <tr><td>Versi</td><td>v${esc(b.version || "")}</td></tr>
          <tr><td>Workspace</td><td style="font-family:var(--mono);font-size:12px">${esc(b.workspace || "")}</td></tr>
          <tr><td>Provider terkonfigurasi</td><td>${state.providers.filter((p) => p.configured).length} / ${state.providers.length}</td></tr>
          <tr><td>MCP</td><td>${b.mcp ? b.mcp.active_servers : 0} aktif · ${b.mcp ? b.mcp.context_chars : 0} char konteks</td></tr>
          <tr><td>Website</td><td><a href="https://dalangharness.web.id" target="_blank" rel="noopener" style="color:var(--blue)">dalangharness.web.id</a></td></tr>
        </table></div>`;
    } else {
      c.innerHTML = `<h2>${esc(sec)}</h2><div class="sub">Bagian ini belum memiliki pengaturan khusus.</div>`;
    }
    bindSettingsControls(c);
  }

  async function savePrefs(patch) {
    state.prefs = { ...state.prefs, ...patch };
    if (state.boot) state.boot.preferences = state.prefs;
    try {
      const res = await postJson("/api/preferences", patch);
      if (res.preferences) state.prefs = res.preferences;
    } catch (e) {
      toast("Gagal menyimpan preferensi: " + e.message, "err");
    }
    renderAll();
  }

  // ---------- Composer ----------
  function insertIntoComposer(text) {
    const tab = ensureTab();
    tab.draft = (tab.draft || "") + text;
    if (state.view === "settings") {
      state.view = tab.messages.length ? "chat" : "welcome";
      renderAll();
    }
    syncComposerUI();
    const ta = state.view === "chat" ? $("#chatInput") : $("#welcomeInput");
    if (ta) {
      ta.focus();
      ta.setSelectionRange(ta.value.length, ta.value.length);
    }
  }
  function setupComposer(inputId, sendId) {
    const ta = $(inputId);
    const btn = $(sendId);
    ta.addEventListener("input", () => {
      const tab = ensureTab();
      tab.draft = ta.value;
      autoGrow(ta);
      // keep the other textarea in sync
      const other = inputId === "#welcomeInput" ? $("#chatInput") : $("#welcomeInput");
      if (other && other.value !== ta.value) {
        other.value = ta.value;
        autoGrow(other);
      }
    });
    ta.addEventListener("keydown", (e) => {
      if (e.key === "Enter" && !e.shiftKey && !e.isComposing) {
        e.preventDefault();
        if (state.running) return;
        const text = ta.value;
        sendPrompt(text);
      }
    });
    btn.addEventListener("click", () => {
      if (state.running) {
        stopRunning();
        return;
      }
      sendPrompt(ta.value);
    });
  }

  // ---------- Bootstrap ----------
  async function loadBootstrap() {
    const data = await api("/api/bootstrap");
    state.boot = data;
    state.providers = data.providers || [];
    state.mcp = data.mcp || null;
    state.jobs = data.jobs || [];
    state.context = data.context || null;
    state.prefs = { ...state.prefs, ...(data.preferences || {}) };
    if (data.settings) state.settings = data.settings;
    if (data.settings_path) state.settingsPath = data.settings_path;
    state.sessions = data.sessions || [];
    const active = activeTab();
    if (active && !active.model) active.model = data.model;
    updateExtBadges();
    renderAll();
    refreshEffortUI();
  }
  function updateExtBadges() {
    const b = state.boot;
    if (!b) return;
    const ext = b.extensions || {};
    const m = state.mcp || b.mcp || {};
    const el1 = $("#extMcpCount");
    if (el1) el1.textContent = `${m.active_servers ?? ext.mcp ?? 0} aktif · ${m.active_tools ?? 0} tool`;
    const el2 = $("#extPlugCount");
    if (el2) el2.textContent = `${ext.plugins ?? 0} aktif`;
    const el3 = $("#extSkillCount");
    if (el3) el3.textContent = `${ext.skills ?? 0} aktif`;
  }

  // ---------- Render all ----------
  function renderAll() {
    renderTabs();
    renderView();
    syncComposerUI();
    updateExtBadges();
    if (state.sidePanel) renderSidePanel();
  }

  // ---------- Menus & events ----------
  function closeMenus() {
    $("#menuDropdown").classList.add("hidden");
    $("#extDropdown").classList.add("hidden");
  }
  function handleAction(action) {
    closeMenus();
    switch (action) {
      case "new-tab":
        newTab();
        break;
      case "close-tab":
        closeTab(state.activeTabId);
        break;
      case "prev-tab":
      case "next-tab": {
        if (!state.tabs.length) break;
        const idx = state.tabs.findIndex((t) => t.id === state.activeTabId);
        const dir = action === "prev-tab" ? -1 : 1;
        const next = state.tabs[(idx + dir + state.tabs.length) % state.tabs.length];
        state.activeTabId = next.id;
        state.view = next.messages.length ? "chat" : "welcome";
        renderAll();
        break;
      }
      case "focus-input":
        state.view = (activeTab() && activeTab().messages.length) ? "chat" : "welcome";
        renderAll();
        setTimeout(() => {
          const ta = state.view === "chat" ? $("#chatInput") : $("#welcomeInput");
          if (ta) ta.focus();
        }, 30);
        break;
      case "clear-input": {
        const tab = activeTab();
        if (tab) tab.draft = "";
        renderAll();
        break;
      }
      case "copy-last": {
        const tab = activeTab();
        const last = tab ? [...tab.messages].reverse().find((m) => m.role === "assistant") : null;
        if (last && navigator.clipboard) {
          navigator.clipboard.writeText(last.text || "").then(() => toast("Jawaban terakhir disalin.", "ok"));
        } else toast("Belum ada jawaban untuk disalin.");
        break;
      }
      case "settings":
        openSettings("prefs");
        break;
      case "settings-shortcuts":
        openSettings("shortcuts");
        break;
      case "settings-about":
        openSettings("about");
        break;
      case "settings-extensions":
        openSettings("extensions");
        break;
      case "settings-skills":
        openSettings("skills");
        break;
      case "panel-context":
        openPanel("context");
        break;
      case "panel-mcp":
        openPanel("mcp");
        break;
      case "panel-terminal":
        openPanel("terminal");
        break;
      case "panel-files":
        openPanel("files");
        break;
      case "panel-review":
        openPanel("review");
        break;
      case "toggle-side":
        openPanel(state.sidePanel ? null : "context");
        break;
      case "projects":
        openProjectsModal();
        break;
      case "open-workspace":
        openSettings("project");
        break;
      case "quit":
        window.close();
        toast("Tutup tab/jendela untuk keluar dari Harness GUI.");
        break;
    }
  }

  function bindEvents() {
    // Top bar
    $("#menuBtn").addEventListener("click", (e) => {
      e.stopPropagation();
      const m = $("#menuDropdown");
      const was = !m.classList.contains("hidden");
      closeMenus();
      if (!was) m.classList.remove("hidden");
    });
    $("#extBtn").addEventListener("click", (e) => {
      e.stopPropagation();
      const m = $("#extDropdown");
      const was = !m.classList.contains("hidden");
      closeMenus();
      if (!was) {
        m.classList.remove("hidden");
        updateExtBadges();
      }
    });
    $("#filesBtn").addEventListener("click", () => openPanel(state.sidePanel === "files" ? null : "files"));
    $("#searchBtn").addEventListener("click", openSessionsModal);
    $("#historyBtn").addEventListener("click", openSessionsModal);
    $("#splitBtn").addEventListener("click", () => openPanel(state.sidePanel ? null : "context"));
    $("#ctxBtn").addEventListener("click", () => openPanel(state.sidePanel === "context" ? null : "context"));
    $("#settingsBtn").addEventListener("click", () => openSettings("prefs"));
    $("#panelCloseBtn").addEventListener("click", closePanel);
    $$("#panelTabs button[data-panel]").forEach((b) => b.addEventListener("click", () => openPanel(b.dataset.panel)));
    document.addEventListener("click", (e) => {
      if (!e.target.closest(".dropdown") && !e.target.closest("#menuBtn") && !e.target.closest("#extBtn")) closeMenus();
    });
    $$("#menuDropdown [data-action], #extDropdown [data-action]").forEach((b) =>
      b.addEventListener("click", (e) => {
        e.stopPropagation();
        handleAction(b.dataset.action);
      })
    );
    $$(".quick-chips .chip").forEach((chip) =>
      chip.addEventListener("click", () => {
        if (chip.dataset.action) handleAction(chip.dataset.action);
        else if (chip.dataset.prompt) sendPrompt(chip.dataset.prompt);
      })
    );
    // Composers
    setupComposer("#welcomeInput", "#welcomeSendBtn");
    setupComposer("#chatInput", "#chatSendBtn");
    const openPicker = (e) => {
      e.stopPropagation();
      openModelPicker();
    };
    $("#welcomeModelBtn").addEventListener("click", openPicker);
    $("#chatModelBtn").addEventListener("click", openPicker);
    const toggleMode = () => {
      const tab = ensureTab();
      tab.mode = currentMode() === "plan" ? "build" : "plan";
      renderAll();
      refreshContext().then(() => {
        if (state.sidePanel === "context") renderSidePanel();
      });
    };
    $("#welcomeModeBtn").addEventListener("click", toggleMode);
    $("#chatModeBtn").addEventListener("click", toggleMode);
    $("#welcomeAttachBtn").addEventListener("click", () => openPanel("files"));
    $("#chatAttachBtn").addEventListener("click", () => openPanel("files"));
    $("#workspaceChip").addEventListener("click", () => openProjectsModal());
    $("#welcomeEffortBtn").addEventListener("click", openEffortPicker);
    $("#chatEffortBtn").addEventListener("click", openEffortPicker);
    $("#chatPanelBtn").addEventListener("click", () => openPanel(state.sidePanel ? null : "context"));
    $("#chatCtxBtn").addEventListener("click", () => openPanel(state.sidePanel === "context" ? null : "context"));
    // Settings nav
    $$("#settingsNav button").forEach((b) =>
      b.addEventListener("click", () => {
        state.settingsSection = b.dataset.sec;
        renderSettings();
      })
    );
    $("#settingsBackBtn").addEventListener("click", () => {
      state.view = activeTab() && activeTab().messages.length ? "chat" : "welcome";
      renderAll();
    });
    $("#settingsSearch").addEventListener("input", (e) => {
      state.settingsQuery = e.target.value;
      renderSettings();
    });
    // Modal close on backdrop
    $("#modal").addEventListener("click", (e) => {
      if (e.target.id === "modal") closeModal();
    });
    // Keyboard shortcuts
    document.addEventListener("keydown", (e) => {
      const ctrl = e.ctrlKey || e.metaKey;
      if (e.key === "Escape") {
        if (!$("#modal").classList.contains("hidden")) {
          closeModal();
          return;
        }
        if (!$("#menuDropdown").classList.contains("hidden") || !$("#extDropdown").classList.contains("hidden")) {
          closeMenus();
          return;
        }
        if (state.running) {
          stopRunning();
          return;
        }
      }
      if (ctrl && e.key.toLowerCase() === "t") {
        e.preventDefault();
        newTab();
      } else if (ctrl && e.key.toLowerCase() === "w") {
        e.preventDefault();
        closeTab(state.activeTabId);
      } else if (ctrl && e.key === ",") {
        e.preventDefault();
        openSettings("prefs");
      } else if (ctrl && e.key.toLowerCase() === "b") {
        e.preventDefault();
        openPanel(state.sidePanel === "files" ? null : "files");
      } else if (ctrl && e.key === "\\") {
        e.preventDefault();
        openPanel(state.sidePanel ? null : "context");
      } else if (ctrl && e.key.toLowerCase() === "k") {
        e.preventDefault();
        openSessionsModal();
      } else if (ctrl && e.key.toLowerCase() === "i") {
        e.preventDefault();
        handleAction("focus-input");
      } else if (e.altKey && e.key === "ArrowUp") {
        e.preventDefault();
        handleAction("prev-tab");
      } else if (e.altKey && e.key === "ArrowDown") {
        e.preventDefault();
        handleAction("next-tab");
      }
    });
    // Heartbeat keeps the local server alive while the window is open
    setInterval(() => {
      fetch("/api/ping").catch(() => {});
    }, 4000);
    window.addEventListener("beforeunload", () => {
      try {
        navigator.sendBeacon("/api/chat/stop");
      } catch {}
    });
  }

  function applyHashRoute() {
    const h = (location.hash || "").replace(/^#/, "");
    if (!h) return;
    if (h.startsWith("settings")) {
      const sec = h.includes("/") ? h.split("/")[1] : "prefs";
      openSettings(sec || "prefs");
    } else if (h.startsWith("panel/")) {
      openPanel(h.split("/")[1]);
    } else if (h === "projects") {
      openProjectsModal();
    }
  }

  // ---------- Init ----------
  async function init() {
    ensureBootSplash();
    newTab();
    bindEvents();
    setTimeout(() => {
      state.bootMinDone = true;
      if (state.bootDone) hideBootSplash();
    }, 750);
    try {
      await loadBootstrap();
      state.bootDone = true;
      if (state.bootMinDone) hideBootSplash();
    } catch (e) {
      state.bootDone = true;
      hideBootSplash();
      toast("Gagal terhubung ke backend Harness: " + e.message, "err");
    }
    applyHashRoute();
    window.addEventListener("hashchange", () => {
      closeModal();
      closeMenus();
      applyHashRoute();
    });
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", init);
  else init();
})();
