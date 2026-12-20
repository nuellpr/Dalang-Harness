// Theme bootstrap — dimuat sinkron di <head> agar tidak ada flash tema (CSP-safe, tanpa inline script).
(function () {
  'use strict';
  var KEY = 'dalang-theme';
  var root = document.documentElement;

  function saved() {
    try {
      var v = localStorage.getItem(KEY);
      return v === 'light' || v === 'dark' ? v : null;
    } catch (e) {
      return null;
    }
  }

  function preferred() {
    var s = saved();
    if (s) return s;
    if (window.matchMedia && window.matchMedia('(prefers-color-scheme: light)').matches) {
      return 'light';
    }
    return 'dark';
  }

  function apply(mode) {
    var next = mode === 'light' ? 'light' : 'dark';
    root.setAttribute('data-theme', next);
    root.style.colorScheme = next;
  }

  apply(preferred());

  window.DalangTheme = {
    key: KEY,
    get: function () {
      return root.getAttribute('data-theme') === 'light' ? 'light' : 'dark';
    },
    set: function (mode) {
      var next = mode === 'light' ? 'light' : 'dark';
      apply(next);
      try {
        localStorage.setItem(KEY, next);
      } catch (e) {
        /* storage diblokir: tetap ganti tema untuk sesi ini */
      }
      try {
        window.dispatchEvent(new CustomEvent('dalang:theme-changed', { detail: next }));
      } catch (e) {
        /* CustomEvent tidak didukung */
      }
    },
    toggle: function () {
      this.set(this.get() === 'dark' ? 'light' : 'dark');
    },
  };

  // Ikuti perubahan preferensi OS selama pengguna belum memilih manual.
  if (window.matchMedia) {
    var mq = window.matchMedia('(prefers-color-scheme: light)');
    var onChange = function (ev) {
      if (!saved()) {
        apply(ev.matches ? 'light' : 'dark');
        try {
          window.dispatchEvent(new CustomEvent('dalang:theme-changed', { detail: window.DalangTheme.get() }));
        } catch (e) {
          /* CustomEvent tidak didukung */
        }
      }
    };
    if (typeof mq.addEventListener === 'function') {
      mq.addEventListener('change', onChange);
    } else if (typeof mq.addListener === 'function') {
      mq.addListener(onChange);
    }
  }
})();
