// Dalang Plugin Directory UI (ChatGPT & Claude inspired)
(function () {
  const esc = (s) => window.DalangAuth.escapeHtml(s);

  const ui = {
    plugins: [],
    scope: 'all',
    kind: 'all',
    category: 'all',
    query: '',
    activePluginId: null,
  };

  const KIND_LABELS = {
    plugin: 'Plugin Suite',
    mcp: 'MCP Server',
    skill: 'Skill',
  };

  // Crisp inline SVG icons for every curated plugin, MCP server, and skill
  const PLUGIN_ICONS = {
    'github-workflow': `<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M12 2C6.48 2 2 6.58 2 12.26c0 4.54 2.87 8.39 6.84 9.75.5.09.68-.22.68-.49 0-.24-.01-.88-.01-1.72-2.78.62-3.37-1.37-3.37-1.37-.45-1.18-1.11-1.5-1.11-1.5-.91-.64.07-.63.07-.63 1 .07 1.53 1.06 1.53 1.06.89 1.56 2.34 1.11 2.91.85.09-.66.35-1.11.63-1.37-2.22-.26-4.56-1.14-4.56-5.08 0-1.12.39-2.04 1.03-2.76-.1-.26-.45-1.31.1-2.72 0 0 .84-.27 2.75 1.05A9.3 9.3 0 0 1 12 6.84c.85 0 1.71.12 2.51.35 1.91-1.32 2.75-1.05 2.75-1.05.55 1.41.2 2.46.1 2.72.64.72 1.03 1.64 1.03 2.76 0 3.95-2.34 4.82-4.57 5.07.36.32.68.94.68 1.9 0 1.37-.01 2.48-.01 2.82 0 .27.18.59.69.49A10.26 10.26 0 0 0 22 12.26C22 6.58 17.52 2 12 2z"/></svg>`,
    'google-workspace-suite': `<svg viewBox="0 0 24 24" fill="none" aria-hidden="true"><path d="M21.35 11.1H12v3.2h5.35c-.24 1.38-1.45 3.65-5.35 3.65-3.22 0-5.85-2.67-5.85-5.95S8.78 6.05 12 6.05c1.84 0 3.07.78 3.77 1.45l2.57-2.48C16.7 3.48 14.56 2.5 12 2.5 6.75 2.5 2.5 6.75 2.5 12s4.25 9.5 9.5 9.5c5.48 0 9.12-3.85 9.12-9.28 0-.62-.07-1.09-.15-1.12h.38z" fill="currentColor"/></svg>`,
    'nextjs-vercel-suite': `<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M12 3.5L22 20.5H2L12 3.5z"/></svg>`,
    'supabase-backend': `<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M13.6 2.7c.5-.65 1.54-.28 1.54.55v7.15h5.1c.76 0 1.18.88.7 1.48l-9.54 11.42c-.5.65-1.54.28-1.54-.55V15.6H4.76c-.76 0-1.18-.88-.7-1.48L13.6 2.7z"/></svg>`,
    'frontend-design-studio': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" aria-hidden="true"><rect x="6" y="3" width="6" height="6" rx="3"/><rect x="12" y="3" width="6" height="6" rx="3"/><rect x="6" y="9" width="6" height="6" rx="3"/><circle cx="15" cy="12" r="3"/><path d="M9 15h3v3a3 3 0 1 1-3-3z"/></svg>`,
    'product-pm-suite': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="16" rx="3"/><path d="M9 4v16M15 4v16M3 10h6M9 14h6"/></svg>`,
    'web-qa-suite': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="14" rx="2.5"/><path d="M3 8.5h18M9 13.5l2 2 4-4M8 21h8"/></svg>`,
    'cloudflare-stack': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M6.5 18h11a4 4 0 0 0 .8-7.92A5.5 5.5 0 0 0 7.5 8.5a4.5 4.5 0 0 0-1 8.9"/><path d="M12 13v5M9.5 15.5L12 13l2.5 2.5"/></svg>`,
    'security-hardening': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3l7 3v5c0 4.6-2.9 8.5-7 10-4.1-1.5-7-5.4-7-10V6l7-3z"/><rect x="9.5" y="11" width="5" height="4" rx="1"/><path d="M10.5 11V9.5a1.5 1.5 0 0 1 3 0V11"/></svg>`,
    'deep-research-pro': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7"/><path d="M20 20l-4.2-4.2"/><path d="M11 7.5v7M7.5 11h7"/></svg>`,
    'mcp-linear': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M5.6 14.5L9.5 18.4M4.6 10.7L13.3 19.4M7.2 7.2L16.8 16.8"/></svg>`,
    'mcp-atlassian': `<svg viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><path d="M7.6 11.4c-.3-.4-.9-.3-1.1.1L3.1 18.6c-.2.5.1 1 .7 1h5.3c.4 0 .7-.2.9-.6 1.1-2.3.5-5.6-2.4-7.6zm5.2-7.1c-.4-.6-1.3-.6-1.6.1-1.6 3.1-1.5 6.8.1 10l2.1 4.6c.2.4.5.6.9.6h5.3c.6 0 .9-.5.7-1L12.8 4.3z"/></svg>`,
    'mcp-notion': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M5 5.5L15.5 4l3.5 2.5V19l-10.5 1.2L5 17.5V5.5z"/><path d="M9 15.5V9.5l5 5.5V9"/></svg>`,
    'mcp-canva': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M15.4 9.2A4.4 4.4 0 1 0 15.2 15"/></svg>`,
    'mcp-context7': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4 5.5A2.5 2.5 0 0 1 6.5 3H20v16H6.5A2.5 2.5 0 0 0 4 21.5v-16z"/><path d="M8.5 8h7M8.5 12h5.5"/></svg>`,
    'mcp-postgres': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><ellipse cx="12" cy="6" rx="7" ry="3"/><path d="M5 6v6c0 1.66 3.13 3 7 3s7-1.34 7-3V6"/><path d="M5 12v6c0 1.66 3.13 3 7 3s7-1.34 7-3v-6"/></svg>`,
    'mcp-stripe': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="5" width="18" height="14" rx="3"/><path d="M3 10h18M8 15h4"/></svg>`,
    'mcp-obsidian': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true"><polygon points="12 2.5 19 8 16.5 20.5 9 21.5 5 13 12 2.5"/><path d="M12 2.5L9.5 12.5 16.5 20.5M9.5 12.5L5 13M9.5 12.5L19 8"/></svg>`,
    'skill-google-workspace-oauth': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="8.5" cy="14.5" r="4"/><path d="M11.4 11.6L19 4m0 0h-3.5M19 4v3.5M15.5 7.5l2 2"/></svg>`,
    'skill-rust-clean-code': `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="3.5"/><path d="M12 2.5v2.2M12 19.3v2.2M4.9 4.9l1.6 1.6M17.5 17.5l1.6 1.6M2.5 12h2.2M19.3 12h2.2M4.9 19.1l1.6-1.6M17.5 6.5l1.6-1.6"/><circle cx="12" cy="12" r="7.2" stroke-dasharray="3 2"/></svg>`,
  };

  const KIND_FALLBACK_ICONS = {
    plugin: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 2l8 4.5v9L12 20l-8-4.5v-9L12 2z"/><path d="M12 11l8-4.5M12 11v9M12 11L4 6.5"/></svg>`,
    mcp: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><rect x="3" y="4" width="18" height="6" rx="2"/><rect x="3" y="14" width="18" height="6" rx="2"/><circle cx="7" cy="7" r="1" fill="currentColor"/><circle cx="7" cy="17" r="1" fill="currentColor"/></svg>`,
    skill: `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M12 3l2.4 5.8L20.5 10l-4.7 4 1.5 6L12 16.8 6.7 20l1.5-6-4.7-4 6.1-1.2L12 3z"/></svg>`,
  };

  function renderPluginIconSvg(item) {
    return PLUGIN_ICONS[item.id] || KIND_FALLBACK_ICONS[item.kind] || KIND_FALLBACK_ICONS.plugin;
  }

  let toastTimer = null;
  function showToast(msg, isError = false) {
    const el = document.getElementById('toast');
    if (!el) return;
    el.textContent = msg;
    el.classList.toggle('is-error', isError);
    el.hidden = false;
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => {
      el.hidden = true;
    }, 3000);
  }

  function closeModal(id) {
    const el = document.getElementById(id);
    if (el) el.hidden = true;
    if (id === 'plugin-modal') ui.activePluginId = null;
  }

  async function apiJson(url, opts = {}) {
    const res = await fetch(url, {
      credentials: 'same-origin',
      headers: { 'Content-Type': 'application/json', ...(opts.headers || {}) },
      ...opts,
    });
    const data = await res.json().catch(() => ({}));
    if (!res.ok) {
      const err = new Error(data.error || `HTTP ${res.status}`);
      err.status = res.status;
      throw err;
    }
    return data;
  }

  async function loadPlugins() {
    try {
      const data = await apiJson('/api/plugins', { method: 'GET' });
      ui.plugins = data.plugins || [];
      renderCategoryChips();
      renderDirectory();
      if (ui.activePluginId) {
        const current = ui.plugins.find((p) => p.id === ui.activePluginId);
        if (current) openPluginModal(current);
        else closeModal('plugin-modal');
      }
    } catch (err) {
      document.getElementById('catalog-count').textContent = 'Gagal memuat direktori plugin.';
      showToast(err.message, true);
    }
  }

  function renderCategoryChips() {
    const wrap = document.getElementById('category-filters');
    if (!wrap) return;
    const cats = Array.from(new Set(ui.plugins.map((p) => p.category))).sort();
    wrap.innerHTML =
      `<button type="button" class="filter-chip ${ui.category === 'all' ? 'is-active' : ''}" data-cat="all">Semua Kategori</button>` +
      cats
        .map(
          (c) =>
            `<button type="button" class="filter-chip ${ui.category === c ? 'is-active' : ''}" data-cat="${esc(c)}">${esc(c)}</button>`
        )
        .join('');
    wrap.querySelectorAll('[data-cat]').forEach((btn) => {
      btn.addEventListener('click', () => {
        ui.category = btn.getAttribute('data-cat') || 'all';
        renderCategoryChips();
        renderDirectory();
      });
    });
  }

  function filteredPlugins() {
    const q = ui.query.trim().toLowerCase();
    return ui.plugins.filter((p) => {
      if (ui.scope === 'popular' && !p.popular) return false;
      if (ui.scope === 'oauth' && !p.oauth) return false;
      if (ui.scope === 'installed' && !p.installed) return false;
      if (ui.scope === 'personal' && !p.personal) return false;
      if (ui.kind !== 'all' && p.kind !== ui.kind) return false;
      if (ui.category !== 'all' && p.category !== ui.category) return false;
      if (q) {
        const hay = `${p.name} ${p.summary} ${p.description} ${p.category} ${p.author} ${p.kind} ${
          p.oauth ? p.oauth.provider_id + ' oauth' : ''
        }`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  }

  function renderDirectory() {
    const grid = document.getElementById('plugin-grid');
    const empty = document.getElementById('empty-state');
    const countEl = document.getElementById('catalog-count');
    const badgeEl = document.getElementById('installed-badge');
    const wsEl = document.getElementById('workspace-status');

    const installedCount = ui.plugins.filter((p) => p.installed).length;
    if (badgeEl) badgeEl.textContent = String(installedCount);

    const user = window.DalangAuth.getUser();
    if (wsEl) {
      wsEl.innerHTML = user
        ? `Workspace: <strong>${esc(user.email)}</strong> · ${installedCount} terpasang`
        : 'Masuk untuk menyimpan plugin & status OAuth ke akun Anda';
    }

    const list = filteredPlugins();
    countEl.textContent = `Menampilkan ${list.length} dari ${ui.plugins.length} ekstensi`;

    if (list.length === 0) {
      grid.innerHTML = '';
      empty.hidden = false;
      return;
    }
    empty.hidden = true;

    grid.innerHTML = list
      .map((p, idx) => {
        const statusBadge = p.installed
          ? p.oauth && p.oauth_connected
            ? '<span class="p-badge p-badge-green">OAuth ✓</span>'
            : p.enabled
              ? '<span class="p-badge p-badge-green">Terpasang</span>'
              : '<span class="p-badge p-badge-muted">Nonaktif</span>'
          : p.oauth
            ? '<span class="p-badge p-badge-gold">OAuth 2.0</span>'
            : p.personal
              ? '<span class="p-badge p-badge-muted">Pribadi</span>'
              : '';

        const actionLabel = p.installed
          ? p.oauth && !p.oauth_connected
            ? 'Hubungkan'
            : 'Kelola'
          : 'Pasang';
        const actionClass = p.installed ? 'btn-ghost' : 'btn-primary';
        const delayMs = Math.min(idx, 10) * 38;

        return `
          <article class="plugin-card plugin-card-enter" style="--stagger:${delayMs}ms" data-plugin-id="${esc(p.id)}" tabindex="0">
            <div class="plugin-card-head">
              <div class="plugin-icon" style="--icon-accent:${esc(p.accent || '#d27248')}">${renderPluginIconSvg(p)}</div>
              <div class="plugin-head-meta">
                <div class="plugin-title-row">
                  <h3>${esc(p.name)}</h3>
                  ${statusBadge}
                </div>
                <span class="plugin-author">${esc(p.author)}${p.official ? ' · Official' : ''}</span>
              </div>
            </div>
            <p class="plugin-summary">${esc(p.summary)}</p>
            <div class="plugin-card-foot">
              <div class="plugin-tags">
                <span class="p-tag">${esc(KIND_LABELS[p.kind] || p.kind)}</span>
                <span class="p-tag">${esc(p.category)}</span>
              </div>
              <button type="button" class="btn ${actionClass} btn-xs" data-quick-action="${esc(p.id)}">${actionLabel}</button>
            </div>
          </article>
        `;
      })
      .join('');

    grid.querySelectorAll('.plugin-card').forEach((card) => {
      const pid = card.getAttribute('data-plugin-id');
      card.addEventListener('mousemove', (ev) => {
        const rect = card.getBoundingClientRect();
        card.style.setProperty('--mx', `${ev.clientX - rect.left}px`);
        card.style.setProperty('--my', `${ev.clientY - rect.top}px`);
      });
      card.addEventListener('click', (ev) => {
        if (ev.target.closest('[data-quick-action]')) return;
        const item = ui.plugins.find((p) => p.id === pid);
        if (item) openPluginModal(item);
      });
      card.addEventListener('keydown', (ev) => {
        if (ev.key === 'Enter' || ev.key === ' ') {
          ev.preventDefault();
          const item = ui.plugins.find((p) => p.id === pid);
          if (item) openPluginModal(item);
        }
      });
    });

    grid.querySelectorAll('[data-quick-action]').forEach((btn) => {
      btn.addEventListener('click', (ev) => {
        ev.stopPropagation();
        const pid = btn.getAttribute('data-quick-action');
        const item = ui.plugins.find((p) => p.id === pid);
        if (!item) return;
        if (item.installed) {
          openPluginModal(item);
        } else {
          installPlugin(item);
        }
      });
    });
  }

  function requireAuth(actionFn) {
    if (window.DalangAuth.getUser()) {
      actionFn();
      return;
    }
    window.DalangAuth.openAuthModal('login', () => {
      loadPlugins().then(actionFn);
    });
  }

  async function installPlugin(item) {
    requireAuth(async () => {
      try {
        await apiJson('/api/plugins/install', {
          method: 'POST',
          body: JSON.stringify({ plugin_id: item.id }),
        });
        showToast(`"${item.name}" berhasil dipasang ke akun Anda.`);
        await loadPlugins();
        if (item.oauth) {
          const updated = ui.plugins.find((p) => p.id === item.id);
          if (updated) openPluginModal(updated);
        }
      } catch (err) {
        showToast(err.message, true);
      }
    });
  }

  async function togglePlugin(item, enabled) {
    requireAuth(async () => {
      try {
        await apiJson('/api/plugins/toggle', {
          method: 'POST',
          body: JSON.stringify({ plugin_id: item.id, enabled }),
        });
        showToast(`"${item.name}" ${enabled ? 'diaktifkan' : 'dinonaktifkan'}.`);
        await loadPlugins();
      } catch (err) {
        showToast(err.message, true);
      }
    });
  }

  async function connectOAuth(item, accountLabel) {
    requireAuth(async () => {
      try {
        await apiJson('/api/plugins/connect', {
          method: 'POST',
          body: JSON.stringify({ plugin_id: item.id, account_label: accountLabel }),
        });
        showToast(`OAuth "${item.name}" terhubung.`);
        await loadPlugins();
      } catch (err) {
        showToast(err.message, true);
      }
    });
  }

  async function disconnectOAuth(item) {
    requireAuth(async () => {
      try {
        await apiJson('/api/plugins/disconnect', {
          method: 'POST',
          body: JSON.stringify({ plugin_id: item.id }),
        });
        showToast(`Koneksi OAuth "${item.name}" diputuskan.`);
        await loadPlugins();
      } catch (err) {
        showToast(err.message, true);
      }
    });
  }

  async function uninstallPlugin(item) {
    requireAuth(async () => {
      try {
        await apiJson(`/api/plugins/${encodeURIComponent(item.id)}`, { method: 'DELETE' });
        showToast(`"${item.name}" dihapus dari akun Anda.`);
        closeModal('plugin-modal');
        await loadPlugins();
      } catch (err) {
        showToast(err.message, true);
      }
    });
  }

  function openPluginModal(item) {
    ui.activePluginId = item.id;
    const modal = document.getElementById('plugin-modal');
    const iconEl = document.getElementById('pm-icon');
    iconEl.innerHTML = renderPluginIconSvg(item);
    iconEl.style.setProperty('--icon-accent', item.accent || '#d27248');

    const badges = [
      `<span class="p-tag">${esc(KIND_LABELS[item.kind] || item.kind)}</span>`,
      `<span class="p-tag">${esc(item.category)}</span>`,
    ];
    if (item.official) badges.push('<span class="p-badge p-badge-gold">Official</span>');
    if (item.personal) badges.push('<span class="p-badge p-badge-muted">Pribadi</span>');
    if (item.oauth) {
      badges.push(
        item.oauth_connected
          ? '<span class="p-badge p-badge-green">OAuth Terhubung ✓</span>'
          : '<span class="p-badge p-badge-gold">OAuth 2.0 + PKCE</span>'
      );
    }
    document.getElementById('pm-badges').innerHTML = badges.join('');
    document.getElementById('pm-title').textContent = item.name;
    document.getElementById('pm-author').textContent = `Oleh ${item.author}`;
    document.getElementById('pm-desc').textContent = item.description || item.summary;
    document.getElementById('pm-transport').textContent = item.transport;
    document.getElementById('pm-auth').textContent = item.oauth
      ? `${item.oauth.flow} (${item.oauth.provider_id})`
      : 'Tanpa OAuth / Env Lokal';
    document.getElementById('pm-cli-hint').textContent = item.cli_hint;

    // Components
    const comps = [];
    (item.components?.mcps || []).forEach((m) => comps.push(`<span class="pm-chip">MCP: ${esc(m)}</span>`));
    (item.components?.skills || []).forEach((s) => comps.push(`<span class="pm-chip">Skill: ${esc(s)}</span>`));
    const compWrap = document.getElementById('pm-components-wrap');
    compWrap.hidden = comps.length === 0;
    document.getElementById('pm-components').innerHTML = comps.join('');

    // Scopes
    const scopesWrap = document.getElementById('pm-scopes-wrap');
    if (item.oauth && item.oauth.scopes?.length) {
      scopesWrap.hidden = false;
      document.getElementById('pm-scopes').innerHTML = item.oauth.scopes
        .map((sc) => `<span class="pm-chip pm-chip-mono">${esc(sc)}</span>`)
        .join('');
    } else {
      scopesWrap.hidden = true;
    }

    // OAuth connect box
    const oauthBox = document.getElementById('pm-oauth-box');
    if (item.oauth) {
      oauthBox.hidden = false;
      const accInput = document.getElementById('pm-oauth-account');
      const oauthBtn = document.getElementById('pm-oauth-btn');
      if (item.oauth_connected) {
        document.getElementById('pm-oauth-title').textContent = `OAuth Terhubung (${item.oauth.provider_id})`;
        document.getElementById('pm-oauth-sub').textContent = `Akun tertaut: ${item.connected_account || 'Aktif'}. Untuk token lokal CLI, tekan Ctrl+L di TUI Dalang.`;
        accInput.hidden = true;
        oauthBtn.textContent = 'Putuskan OAuth';
        oauthBtn.className = 'btn btn-danger btn-sm';
        oauthBtn.onclick = () => disconnectOAuth(item);
      } else {
        document.getElementById('pm-oauth-title').textContent = `Hubungkan Akun ${item.oauth.provider_id}`;
        document.getElementById('pm-oauth-sub').textContent =
          'Aktifkan status koneksi OAuth di workspace web Anda (dan gunakan Ctrl+L di CLI Dalang untuk PKCE lokal).';
        accInput.hidden = false;
        accInput.value = window.DalangAuth.getUser()?.email || '';
        oauthBtn.textContent = 'Hubungkan OAuth';
        oauthBtn.className = 'btn btn-primary btn-sm';
        oauthBtn.onclick = () => connectOAuth(item, accInput.value.trim());
      }
    } else {
      oauthBox.hidden = true;
    }

    // Footer controls
    const toggleWrap = document.getElementById('pm-toggle-wrap');
    const toggleInput = document.getElementById('pm-enabled-toggle');
    const toggleLabel = document.getElementById('pm-toggle-label');
    const uninstallBtn = document.getElementById('pm-uninstall-btn');
    const installBtn = document.getElementById('pm-install-btn');

    if (item.installed) {
      toggleWrap.hidden = false;
      toggleInput.checked = Boolean(item.enabled);
      toggleLabel.textContent = item.enabled ? 'Aktif' : 'Nonaktif';
      toggleInput.onchange = () => togglePlugin(item, toggleInput.checked);
      uninstallBtn.hidden = false;
      uninstallBtn.onclick = () => uninstallPlugin(item);
      installBtn.hidden = true;
    } else {
      toggleWrap.hidden = true;
      uninstallBtn.hidden = true;
      installBtn.hidden = false;
      installBtn.textContent = item.oauth ? 'Pasang Plugin' : 'Pasang Plugin';
      installBtn.onclick = () => installPlugin(item);
    }

    document.getElementById('pm-copy-cli').onclick = async () => {
      try {
        await navigator.clipboard.writeText(item.cli_hint);
        showToast('Perintah CLI disalin.');
      } catch {
        showToast('Gagal menyalin.', true);
      }
    };

    modal.hidden = false;
  }

  // Wire scope tabs
  document.querySelectorAll('.dir-scope-tab').forEach((tab) => {
    tab.addEventListener('click', () => {
      ui.scope = tab.getAttribute('data-scope') || 'all';
      document.querySelectorAll('.dir-scope-tab').forEach((t) => t.classList.remove('is-active'));
      tab.classList.add('is-active');
      renderDirectory();
    });
  });

  // Wire type filters
  document.querySelectorAll('#type-filters [data-kind]').forEach((chip) => {
    chip.addEventListener('click', () => {
      ui.kind = chip.getAttribute('data-kind') || 'all';
      document.querySelectorAll('#type-filters [data-kind]').forEach((c) => c.classList.remove('is-active'));
      chip.classList.add('is-active');
      renderDirectory();
    });
  });

  // Wire search + '/' shortcut
  const searchInput = document.getElementById('plugin-search');
  if (searchInput) {
    searchInput.addEventListener('input', () => {
      ui.query = searchInput.value;
      renderDirectory();
    });
  }
  document.addEventListener('keydown', (ev) => {
    if (
      ev.key === '/' &&
      document.activeElement?.tagName !== 'INPUT' &&
      document.activeElement?.tagName !== 'TEXTAREA' &&
      document.activeElement?.tagName !== 'SELECT'
    ) {
      ev.preventDefault();
      searchInput?.focus();
    }
    if (ev.key === 'Escape') {
      closeModal('plugin-modal');
      closeModal('custom-modal');
      closeModal('export-modal');
    }
  });

  // Reset filters
  document.getElementById('btn-reset-filters')?.addEventListener('click', () => {
    ui.scope = 'all';
    ui.kind = 'all';
    ui.category = 'all';
    ui.query = '';
    if (searchInput) searchInput.value = '';
    document.querySelectorAll('.dir-scope-tab').forEach((t) => t.classList.toggle('is-active', t.getAttribute('data-scope') === 'all'));
    document.querySelectorAll('#type-filters [data-kind]').forEach((c) => c.classList.toggle('is-active', c.getAttribute('data-kind') === 'all'));
    renderCategoryChips();
    renderDirectory();
  });

  // Close modal buttons & backdrop clicks
  document.querySelectorAll('[data-close-modal]').forEach((btn) => {
    btn.addEventListener('click', () => closeModal(btn.getAttribute('data-close-modal')));
  });
  ['plugin-modal', 'custom-modal', 'export-modal'].forEach((id) => {
    const el = document.getElementById(id);
    if (el) {
      el.addEventListener('click', (ev) => {
        if (ev.target === el) closeModal(id);
      });
    }
  });

  // Custom plugin creation
  document.getElementById('btn-new-custom')?.addEventListener('click', () => {
    requireAuth(() => {
      document.getElementById('cp-error').hidden = true;
      document.getElementById('custom-modal').hidden = false;
      document.getElementById('cp-name').focus();
    });
  });

  document.getElementById('custom-plugin-form')?.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    const errEl = document.getElementById('cp-error');
    const submitBtn = document.getElementById('cp-submit');
    errEl.hidden = true;
    submitBtn.disabled = true;

    const payload = {
      name: document.getElementById('cp-name').value.trim(),
      kind: document.getElementById('cp-kind').value,
      category: document.getElementById('cp-category').value,
      transport: document.getElementById('cp-transport').value,
      oauth_provider: document.getElementById('cp-oauth').value.trim(),
      endpoint: document.getElementById('cp-endpoint').value.trim(),
      summary: document.getElementById('cp-summary').value.trim(),
    };

    try {
      await apiJson('/api/plugins/custom', {
        method: 'POST',
        body: JSON.stringify(payload),
      });
      ev.target.reset();
      closeModal('custom-modal');
      showToast(`Plugin pribadi "${payload.name}" ditambahkan & dipasang.`);
      await loadPlugins();
    } catch (err) {
      errEl.textContent = err.message;
      errEl.hidden = false;
    } finally {
      submitBtn.disabled = false;
    }
  });

  // Export config
  document.getElementById('btn-export-plugins')?.addEventListener('click', () => {
    requireAuth(async () => {
      try {
        const data = await apiJson('/api/plugins/export', { method: 'GET' });
        document.getElementById('export-json').textContent = JSON.stringify(data, null, 2);
        document.getElementById('export-modal').hidden = false;
      } catch (err) {
        showToast(err.message, true);
      }
    });
  });

  document.getElementById('btn-copy-export')?.addEventListener('click', async () => {
    const txt = document.getElementById('export-json').textContent || '';
    try {
      await navigator.clipboard.writeText(txt);
      showToast('Konfigurasi JSON disalin ke clipboard.');
    } catch {
      showToast('Gagal menyalin JSON.', true);
    }
  });

  document.getElementById('btn-gen-cli-token')?.addEventListener('click', async () => {
    try {
      const data = await apiJson('/api/auth/cli-token', { method: 'POST', body: '{}' });
      const cmd = `${data.login_command} && ${data.sync_command}`;
      document.getElementById('cli-token-cmd').textContent = cmd;
      document.getElementById('cli-token-wrap').hidden = false;
      showToast('Token CLI siap disalin (berlaku 30 hari).');
    } catch (err) {
      showToast(err.message, true);
    }
  });

  document.getElementById('btn-copy-cli-token')?.addEventListener('click', async () => {
    const txt = document.getElementById('cli-token-cmd').textContent || '';
    try {
      await navigator.clipboard.writeText(txt);
      showToast('Perintah sinkronisasi CLI disalin.');
    } catch {
      showToast('Gagal menyalin perintah CLI.', true);
    }
  });

  // Reload catalog whenever user logs in or logs out
  window.addEventListener('dalang:auth-changed', () => {
    loadPlugins();
  });

  loadPlugins();
})();
