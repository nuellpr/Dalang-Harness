// Interaksi global situs Dalang Harness: tema, nav mobile, command palette, tab instalasi,
// badge bintang GitHub, FAQ accordion, TOC dokumentasi, dan filter tabel.
// Semua kode eksternal (CSP: script-src 'self') — tanpa inline handler.
(function () {
  'use strict';

  var $ = function (sel, root) { return (root || document).querySelector(sel); };
  var $$ = function (sel, root) { return Array.prototype.slice.call((root || document).querySelectorAll(sel)); };

  var REPO_API = 'https://api.github.com/repos/nuellpr/Dalang-Harness';
  var STARS_CACHE_KEY = 'dalang-gh-stars';
  var STARS_TTL_MS = 10 * 60 * 1000;

  function escapeHtml(str) {
    return String(str == null ? '' : str)
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  /* ------------------------------------------------------------------ */
  /* Toast                                                               */
  /* ------------------------------------------------------------------ */
  var toastTimer = null;
  function showToast(message) {
    var el = document.getElementById('site-toast');
    if (!el) {
      el = document.createElement('div');
      el.id = 'site-toast';
      el.className = 'toast';
      el.setAttribute('role', 'status');
      el.setAttribute('aria-live', 'polite');
      el.hidden = true;
      document.body.appendChild(el);
    }
    el.textContent = message;
    el.hidden = false;
    el.classList.add('is-visible');
    clearTimeout(toastTimer);
    toastTimer = setTimeout(function () {
      el.classList.remove('is-visible');
      el.hidden = true;
    }, 2000);
  }

  function copyText(text) {
    if (navigator.clipboard && navigator.clipboard.writeText) {
      return navigator.clipboard.writeText(text).then(
        function () { return true; },
        function () { return legacyCopy(text); }
      );
    }
    return Promise.resolve(legacyCopy(text));
  }

  function legacyCopy(text) {
    try {
      var ta = document.createElement('textarea');
      ta.value = text;
      ta.setAttribute('readonly', '');
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.appendChild(ta);
      ta.select();
      var ok = document.execCommand('copy');
      document.body.removeChild(ta);
      return ok;
    } catch (e) {
      return false;
    }
  }

  /* ------------------------------------------------------------------ */
  /* Tema terang / gelap                                                 */
  /* ------------------------------------------------------------------ */
  function syncThemeButtons() {
    var isLight = window.DalangTheme && window.DalangTheme.get() === 'light';
    $$('[data-theme-toggle]').forEach(function (btn) {
      btn.setAttribute('aria-pressed', String(isLight));
      btn.setAttribute('aria-label', isLight ? 'Aktifkan mode gelap' : 'Aktifkan mode terang');
      btn.setAttribute('title', isLight ? 'Mode gelap' : 'Mode terang');
    });
  }

  $$('[data-theme-toggle]').forEach(function (btn) {
    btn.addEventListener('click', function () {
      if (window.DalangTheme) window.DalangTheme.toggle();
    });
  });
  window.addEventListener('dalang:theme-changed', syncThemeButtons);
  syncThemeButtons();

  /* ------------------------------------------------------------------ */
  /* Navigasi mobile                                                     */
  /* ------------------------------------------------------------------ */
  var navToggle = $('[data-nav-toggle]');
  var mobileNav = document.getElementById('mobile-nav');

  function setMobileNav(open) {
    if (!mobileNav || !navToggle) return;
    mobileNav.classList.toggle('is-open', open);
    document.body.classList.toggle('nav-open', open);
    navToggle.setAttribute('aria-expanded', String(open));
    mobileNav.setAttribute('aria-hidden', String(!open));
  }

  if (navToggle && mobileNav) {
    navToggle.addEventListener('click', function () {
      setMobileNav(!mobileNav.classList.contains('is-open'));
    });
    $$('a', mobileNav).forEach(function (a) {
      a.addEventListener('click', function () { setMobileNav(false); });
    });
    document.addEventListener('keydown', function (ev) {
      if (ev.key === 'Escape' && mobileNav.classList.contains('is-open')) setMobileNav(false);
    });
    window.addEventListener('resize', function () {
      if (window.innerWidth > 960) setMobileNav(false);
    });
  }

  /* ------------------------------------------------------------------ */
  /* Scroll progress, navbar elevation, back-to-top                      */
  /* ------------------------------------------------------------------ */
  var navbar = $('.navbar');
  var progress = document.getElementById('scroll-progress');
  var backTop = document.getElementById('back-to-top');
  var ticking = false;

  function onScroll() {
    if (ticking) return;
    ticking = true;
    window.requestAnimationFrame(function () {
      var y = window.scrollY || window.pageYOffset || 0;
      var doc = document.documentElement;
      var max = Math.max(1, doc.scrollHeight - window.innerHeight);
      if (progress) progress.style.transform = 'scaleX(' + Math.min(1, Math.max(0, y / max)) + ')';
      if (navbar) navbar.classList.toggle('is-scrolled', y > 8);
      if (backTop) backTop.classList.toggle('is-visible', y > 560);
      ticking = false;
    });
  }
  window.addEventListener('scroll', onScroll, { passive: true });
  window.addEventListener('resize', onScroll, { passive: true });
  onScroll();

  if (backTop) {
    backTop.addEventListener('click', function () {
      window.scrollTo({ top: 0, behavior: 'smooth' });
    });
  }

  /* ------------------------------------------------------------------ */
  /* Tab instalasi per-OS                                                */
  /* ------------------------------------------------------------------ */
  $$('[data-install-box]').forEach(function (box) {
    var tabs = $$('[data-install-tab]', box);
    var panes = $$('[data-install-pane]', box);
    tabs.forEach(function (tab) {
      tab.addEventListener('click', function () {
        var target = tab.getAttribute('data-install-tab');
        tabs.forEach(function (t) {
          var active = t === tab;
          t.classList.toggle('is-active', active);
          t.setAttribute('aria-selected', String(active));
        });
        panes.forEach(function (pane) {
          pane.classList.toggle('is-active', pane.getAttribute('data-install-pane') === target);
        });
      });
    });
  });

  /* ------------------------------------------------------------------ */
  /* Badge bintang GitHub (cache sesi, gagal = tetap tersembunyi)        */
  /* ------------------------------------------------------------------ */
  function formatCompact(n) {
    try {
      return new Intl.NumberFormat('id-ID', { notation: 'compact', maximumFractionDigits: 1 }).format(n);
    } catch (e) {
      return String(n);
    }
  }

  function applyStars(count) {
    if (!count || count < 1) return; // repo tanpa bintang: jangan tampilkan badge "0"
    $$('[data-gh-stars]').forEach(function (el) {
      el.textContent = formatCompact(count);
    });
    $$('[data-gh-stars-wrap]').forEach(function (el) {
      el.hidden = false;
    });
  }

  (function loadStars() {
    var wraps = $$('[data-gh-stars-wrap]');
    if (!wraps.length) return;
    try {
      var cached = JSON.parse(sessionStorage.getItem(STARS_CACHE_KEY) || 'null');
      if (cached && typeof cached.count === 'number' && Date.now() - cached.at < STARS_TTL_MS) {
        applyStars(cached.count);
        return;
      }
    } catch (e) {
      /* cache rusak: ambil ulang */
    }
    if (typeof fetch !== 'function') return;
    fetch(REPO_API, { headers: { Accept: 'application/vnd.github+json' } })
      .then(function (res) {
        if (!res.ok) throw new Error('HTTP ' + res.status);
        return res.json();
      })
      .then(function (data) {
        if (data && typeof data.stargazers_count === 'number') {
          applyStars(data.stargazers_count);
          try {
            sessionStorage.setItem(STARS_CACHE_KEY, JSON.stringify({ count: data.stargazers_count, at: Date.now() }));
          } catch (e) {
            /* abaikan */
          }
        }
      })
      .catch(function () {
        /* offline / rate limit: badge bintang disembunyikan */
      });
  })();

  /* ------------------------------------------------------------------ */
  /* FAQ accordion (hanya satu terbuka per grup)                         */
  /* ------------------------------------------------------------------ */
  $$('.faq-list').forEach(function (list) {
    list.addEventListener(
      'toggle',
      function (ev) {
        var target = ev.target;
        if (!target || target.tagName !== 'DETAILS' || !target.open) return;
        $$('details[open]', list).forEach(function (d) {
          if (d !== target) d.open = false;
        });
      },
      true
    );
  });

  /* ------------------------------------------------------------------ */
  /* Command palette (Ctrl/Cmd+K)                                        */
  /* ------------------------------------------------------------------ */
  var paletteCommands = [
    { group: 'Halaman', title: 'Beranda', hint: 'Landing, fitur, dan ringkasan', keywords: 'home index utama', href: '/' },
    { group: 'Halaman', title: 'Plugins & MCP Directory', hint: 'Pasang plugin, MCP, dan skill', keywords: 'market marketplace mcp skill direktori', href: '/plugins' },
    { group: 'Halaman', title: 'Dokumentasi', hint: 'Instalasi, CLI flags, konfigurasi', keywords: 'docs panduan guide manual', href: '/docs' },
    { group: 'Bagian', title: 'Fitur & arsitektur', hint: 'Beranda → #fitur', href: '/#fitur' },
    { group: 'Bagian', title: 'Perbandingan', hint: 'Beranda → #bandingkan', href: '/#bandingkan' },
    { group: 'Bagian', title: 'Keamanan', hint: 'Beranda → #keamanan', href: '/#keamanan' },
    { group: 'Bagian', title: 'Referensi perintah', hint: 'Beranda → #perintah', href: '/#perintah' },
    { group: 'Bagian', title: 'FAQ', hint: 'Beranda → #faq', href: '/#faq' },
    { group: 'Bagian', title: 'Riwayat rilis', hint: 'Beranda → #riwayat', href: '/#riwayat' },
    { group: 'Bagian', title: 'Mulai cepat', hint: 'Beranda → #mulai', href: '/#mulai' },
    {
      group: 'Aksi',
      title: 'Ganti tema terang / gelap',
      hint: 'Toggle tampilan',
      keywords: 'theme dark light mode',
      action: function () {
        if (window.DalangTheme) window.DalangTheme.toggle();
      },
    },
    {
      group: 'Aksi',
      title: 'Salin perintah instalasi (Windows)',
      hint: 'PowerShell one-liner',
      keywords: 'install copy powershell windows',
      action: function () {
        copyText('irm https://raw.githubusercontent.com/nuellpr/Dalang-Harness/main/install.ps1 | iex').then(function (ok) {
          showToast(ok ? 'Perintah instalasi Windows disalin.' : 'Gagal menyalin perintah.');
        });
      },
    },
    {
      group: 'Aksi',
      title: 'Salin perintah instalasi (Linux & macOS)',
      hint: 'install.sh one-liner',
      keywords: 'install copy curl linux macos bash',
      action: function () {
        copyText('curl -fsSL https://raw.githubusercontent.com/nuellpr/Dalang-Harness/main/install.sh | sh').then(function (ok) {
          showToast(ok ? 'Perintah instalasi Linux/macOS disalin.' : 'Gagal menyalin perintah.');
        });
      },
    },
    {
      group: 'Aksi',
      title: 'Buka repositori GitHub',
      hint: 'github.com/nuellpr/Dalang-Harness',
      keywords: 'github source code repo',
      href: 'https://github.com/nuellpr/Dalang-Harness',
      external: true,
    },
    {
      group: 'Aksi',
      title: 'Masuk / Daftar akun',
      hint: 'Sinkronkan plugin ke CLI',
      keywords: 'login register auth sign in',
      action: function () {
        var trigger = document.querySelector('[data-open-auth="login"]');
        if (trigger) trigger.click();
      },
    },
    {
      group: 'CLI',
      title: 'dalang',
      hint: 'Buka TUI interaktif di folder proyek',
      keywords: 'tui interactive',
      action: function () {
        copyText('dalang').then(function (ok) { showToast(ok ? '`dalang` disalin.' : 'Gagal menyalin.'); });
      },
    },
    {
      group: 'CLI',
      title: 'dalang --plan "audit keamanan endpoint auth"',
      hint: 'Mode PLAN read-only',
      keywords: 'plan read only audit',
      action: function () {
        copyText('dalang --plan "audit keamanan endpoint auth"').then(function (ok) {
          showToast(ok ? 'Perintah mode PLAN disalin.' : 'Gagal menyalin.');
        });
      },
    },
    {
      group: 'CLI',
      title: 'dalang -p -m openai:gpt-4o-mini "ringkas README"',
      hint: 'Mode non-interaktif untuk pipeline',
      keywords: 'print pipe script',
      action: function () {
        copyText('dalang -p -m openai:gpt-4o-mini "ringkas README"').then(function (ok) {
          showToast(ok ? 'Perintah print mode disalin.' : 'Gagal menyalin.');
        });
      },
    },
    {
      group: 'CLI',
      title: 'dalang --login-web && dalang --sync-plugins',
      hint: 'Sinkronkan plugin dari akun web',
      keywords: 'sync login web plugins',
      action: function () {
        copyText('dalang --login-web && dalang --sync-plugins').then(function (ok) {
          showToast(ok ? 'Perintah sinkronisasi disalin.' : 'Gagal menyalin.');
        });
      },
    },
  ];

  var palette = null;
  var paletteInput = null;
  var paletteList = null;
  var paletteItems = [];
  var paletteActive = 0;

  function ensurePalette() {
    if (palette) return palette;
    palette = document.createElement('div');
    palette.id = 'palette';
    palette.className = 'palette-backdrop';
    palette.hidden = true;
    palette.innerHTML =
      '<div class="palette" role="dialog" aria-modal="true" aria-label="Command palette">' +
      '  <div class="palette-search">' +
      '    <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="11" cy="11" r="7"></circle><path d="m20 20-3.2-3.2"></path></svg>' +
      '    <input id="palette-input" class="palette-input" type="text" placeholder="Cari halaman, perintah, atau aksi…" autocomplete="off" spellcheck="false" aria-controls="palette-list" aria-autocomplete="list" />' +
      '    <kbd>Esc</kbd>' +
      '  </div>' +
      '  <div class="palette-list" id="palette-list" role="listbox"></div>' +
      '  <div class="palette-foot">' +
      '    <span><kbd>↑</kbd><kbd>↓</kbd> navigasi</span>' +
      '    <span><kbd>↵</kbd> pilih</span>' +
      '    <span><kbd>Ctrl</kbd> + <kbd>K</kbd> buka / tutup</span>' +
      '  </div>' +
      '</div>';
    document.body.appendChild(palette);
    paletteInput = document.getElementById('palette-input');
    paletteList = document.getElementById('palette-list');

    palette.addEventListener('click', function (ev) {
      if (ev.target === palette) closePalette();
    });
    paletteInput.addEventListener('input', function () {
      renderPalette(paletteInput.value);
    });
    paletteInput.addEventListener('keydown', function (ev) {
      if (ev.key === 'ArrowDown') {
        ev.preventDefault();
        movePalette(1);
      } else if (ev.key === 'ArrowUp') {
        ev.preventDefault();
        movePalette(-1);
      } else if (ev.key === 'Enter') {
        ev.preventDefault();
        runPaletteItem(paletteActive);
      } else if (ev.key === 'Escape') {
        ev.preventDefault();
        closePalette();
      }
    });
    paletteList.addEventListener('click', function (ev) {
      var btn = ev.target.closest ? ev.target.closest('.palette-item') : null;
      if (!btn) return;
      runPaletteItem(Number(btn.getAttribute('data-index')));
    });
    paletteList.addEventListener('mousemove', function (ev) {
      var btn = ev.target.closest ? ev.target.closest('.palette-item') : null;
      if (!btn) return;
      var idx = Number(btn.getAttribute('data-index'));
      if (idx !== paletteActive) setPaletteActive(idx, false);
    });
    return palette;
  }

  function paletteMatches(query) {
    var q = query.trim().toLowerCase();
    if (!q) return paletteCommands.slice();
    var tokens = q.split(/\s+/);
    return paletteCommands.filter(function (cmd) {
      var haystack = (cmd.title + ' ' + (cmd.hint || '') + ' ' + (cmd.keywords || '') + ' ' + cmd.group).toLowerCase();
      return tokens.every(function (t) { return haystack.indexOf(t) !== -1; });
    });
  }

  function renderPalette(query) {
    var results = paletteMatches(query);
    paletteItems = results;
    paletteActive = 0;
    if (!results.length) {
      paletteList.innerHTML = '<div class="palette-empty">Tidak ada hasil untuk “' + escapeHtml(query) + '”.</div>';
      return;
    }
    var html = '';
    var lastGroup = '';
    results.forEach(function (cmd, idx) {
      if (cmd.group !== lastGroup) {
        if (lastGroup) html += '</div>';
        html += '<div class="palette-group"><div class="palette-group-label">' + escapeHtml(cmd.group) + '</div>';
        lastGroup = cmd.group;
      }
      html +=
        '<button type="button" class="palette-item' + (idx === 0 ? ' is-active' : '') + '" role="option" data-index="' + idx + '">' +
        '  <span class="palette-item-main"><span class="palette-item-title">' + escapeHtml(cmd.title) + '</span>' +
        (cmd.hint ? '<span class="palette-item-hint">' + escapeHtml(cmd.hint) + '</span>' : '') +
        '  </span>' +
        (cmd.external ? '<span class="palette-item-tag">↗</span>' : '') +
        '</button>';
    });
    html += '</div>';
    paletteList.innerHTML = html;
    var first = paletteList.querySelector('.palette-item');
    if (first && typeof first.scrollIntoView === 'function') first.scrollIntoView({ block: 'nearest' });
  }

  function setPaletteActive(idx, scroll) {
    var items = $$('.palette-item', paletteList);
    if (!items.length) return;
    paletteActive = (idx + items.length) % items.length;
    items.forEach(function (el, i) {
      el.classList.toggle('is-active', i === paletteActive);
      if (i === paletteActive && scroll !== false && typeof el.scrollIntoView === 'function') {
        el.scrollIntoView({ block: 'nearest' });
      }
    });
  }

  function movePalette(delta) {
    var items = $$('.palette-item', paletteList);
    if (!items.length) return;
    setPaletteActive(paletteActive + delta, true);
  }

  function runPaletteItem(idx) {
    var cmd = paletteItems[idx];
    if (!cmd) return;
    closePalette();
    if (cmd.action) {
      cmd.action();
      return;
    }
    if (!cmd.href) return;
    if (cmd.external) {
      window.open(cmd.href, '_blank', 'noopener');
      return;
    }
    var hashIdx = cmd.href.indexOf('#');
    if (hashIdx === 0) {
      // Link hash di halaman yang sama.
      var target = document.querySelector(cmd.href);
      if (target) {
        target.scrollIntoView({ behavior: 'smooth', block: 'start' });
        return;
      }
    }
    window.location.href = cmd.href;
  }

  function openPalette() {
    ensurePalette();
    palette.hidden = false;
    document.body.classList.add('palette-open');
    renderPalette('');
    paletteInput.value = '';
    paletteInput.focus();
  }

  function closePalette() {
    if (!palette || palette.hidden) return;
    palette.hidden = true;
    document.body.classList.remove('palette-open');
  }

  document.addEventListener('keydown', function (ev) {
    var isK = (ev.key || '').toLowerCase() === 'k';
    if (isK && (ev.ctrlKey || ev.metaKey)) {
      ev.preventDefault();
      if (palette && !palette.hidden) closePalette();
      else openPalette();
      return;
    }
    if (ev.key === 'Escape' && palette && !palette.hidden) closePalette();
  });

  $$('[data-open-palette]').forEach(function (btn) {
    btn.addEventListener('click', function () {
      openPalette();
    });
  });

  // "/" membuka palette di halaman tanpa search khusus (halaman plugins memakai "/" untuk search).
  if (!document.getElementById('plugin-search')) {
    document.addEventListener('keydown', function (ev) {
      if (ev.key !== '/' || ev.ctrlKey || ev.metaKey || ev.altKey) return;
      var tag = document.activeElement && document.activeElement.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || (document.activeElement && document.activeElement.isContentEditable)) return;
      ev.preventDefault();
      openPalette();
    });
  }

  /* ------------------------------------------------------------------ */
  /* Dokumentasi: scrollspy TOC + filter sidebar                         */
  /* ------------------------------------------------------------------ */
  var tocLinks = $$('.docs-sidebar a[href^="#"], .docs-toc a[href^="#"]');
  if (tocLinks.length && 'IntersectionObserver' in window) {
    var linkById = {};
    tocLinks.forEach(function (a) {
      var id = a.getAttribute('href').slice(1);
      if (!linkById[id]) linkById[id] = [];
      linkById[id].push(a);
    });
    var spy = new IntersectionObserver(
      function (entries) {
        entries.forEach(function (entry) {
          if (!entry.isIntersecting) return;
          var links = linkById[entry.target.id];
          if (!links) return;
          tocLinks.forEach(function (a) { a.classList.remove('is-active'); });
          links.forEach(function (a) { a.classList.add('is-active'); });
        });
      },
      { rootMargin: '-15% 0px -75% 0px', threshold: 0 }
    );
    Object.keys(linkById).forEach(function (id) {
      var el = document.getElementById(id);
      if (el) spy.observe(el);
    });
  }

  var docsSearch = document.getElementById('docs-search');
  if (docsSearch) {
    var groups = $$('.docs-group');
    docsSearch.addEventListener('input', function () {
      var q = docsSearch.value.trim().toLowerCase();
      groups.forEach(function (group) {
        var anyVisible = false;
        $$('a', group).forEach(function (a) {
          var match = !q || a.textContent.toLowerCase().indexOf(q) !== -1;
          a.hidden = !match;
          if (match) anyVisible = true;
        });
        group.hidden = !anyVisible;
      });
    });
  }

  /* ------------------------------------------------------------------ */
  /* Filter tabel generik: <input data-filter-table="#selector">         */
  /* ------------------------------------------------------------------ */
  $$('[data-filter-table]').forEach(function (input) {
    var table = document.querySelector(input.getAttribute('data-filter-table'));
    if (!table) return;
    var emptySel = input.getAttribute('data-filter-empty');
    input.addEventListener('input', function () {
      var q = input.value.trim().toLowerCase();
      var shown = 0;
      $$('tbody tr', table).forEach(function (tr) {
        var match = !q || tr.textContent.toLowerCase().indexOf(q) !== -1;
        tr.hidden = !match;
        if (match) shown += 1;
      });
      if (emptySel) {
        var empty = document.querySelector(emptySel);
        if (empty) empty.hidden = shown !== 0;
      }
    });
  });

  /* ------------------------------------------------------------------ */
  /* Tahun berjalan di footer                                            */
  /* ------------------------------------------------------------------ */
  $$('[data-year]').forEach(function (el) {
    el.textContent = String(new Date().getFullYear());
  });

  /* ------------------------------------------------------------------ */
  /* Tautan eksternal: amankan tab baru                                  */
  /* ------------------------------------------------------------------ */
  $$('a[href^="http://"], a[href^="https://"]').forEach(function (a) {
    var href = a.getAttribute('href') || '';
    if (href.indexOf(window.location.origin) === 0) return;
    if (!a.getAttribute('target')) a.setAttribute('target', '_blank');
    if (!a.getAttribute('rel')) a.setAttribute('rel', 'noopener noreferrer');
  });
})();
