// Interactive TUI Simulator tabs
document.querySelectorAll('.tui-tab').forEach((tab) => {
  tab.addEventListener('click', () => {
    const target = tab.getAttribute('data-sim');
    document.querySelectorAll('.tui-tab').forEach((t) => {
      t.classList.remove('is-active');
      t.setAttribute('aria-selected', 'false');
    });
    document.querySelectorAll('.sim-panel').forEach((p) => {
      p.classList.remove('is-active');
    });
    tab.classList.add('is-active');
    tab.setAttribute('aria-selected', 'true');
    const panel = document.querySelector(`[data-sim-panel="${target}"]`);
    if (panel) panel.classList.add('is-active');
  });
});

// Model switcher inside TUI simulator with live streaming effect
let streamTimer = null;
document.querySelectorAll('.model-chip').forEach((chip) => {
  chip.addEventListener('click', () => {
    document.querySelectorAll('.model-chip').forEach((c) => c.classList.remove('is-active'));
    chip.classList.add('is-active');
    const modelTag = document.getElementById('sim-model-tag');
    const aiText = document.getElementById('sim-ai-text');
    const fullText = chip.getAttribute('data-reply') || '';
    if (modelTag) modelTag.textContent = chip.getAttribute('data-model') || '';
    if (!aiText) return;
    clearInterval(streamTimer);
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      aiText.textContent = fullText;
      return;
    }
    aiText.textContent = '';
    aiText.classList.add('is-streaming');
    let i = 0;
    streamTimer = setInterval(() => {
      i += 3;
      aiText.textContent = fullText.slice(0, i);
      if (i >= fullText.length) {
        clearInterval(streamTimer);
        aiText.classList.remove('is-streaming');
      }
    }, 16);
  });
});

// Cursor-tracked subtle spotlight glow on feature & step cards
document.querySelectorAll('.card, .step-card, .cmd-card').forEach((card) => {
  card.addEventListener('mousemove', (ev) => {
    const rect = card.getBoundingClientRect();
    card.style.setProperty('--mx', `${ev.clientX - rect.left}px`);
    card.style.setProperty('--my', `${ev.clientY - rect.top}px`);
  });
});

// Navbar elevation on scroll
const navbar = document.querySelector('.navbar');
if (navbar) {
  const onScroll = () => navbar.classList.toggle('is-scrolled', window.scrollY > 12);
  window.addEventListener('scroll', onScroll, { passive: true });
  onScroll();
}

// Interactive Diff Accept / Reject in F3 /review simulator
const acceptBtn = document.getElementById('sim-accept-btn');
const rejectBtn = document.getElementById('sim-reject-btn');
const reviewStatus = document.getElementById('sim-review-status');

if (acceptBtn && rejectBtn && reviewStatus) {
  acceptBtn.addEventListener('click', () => {
    acceptBtn.classList.add('is-selected');
    rejectBtn.classList.remove('is-selected');
    reviewStatus.innerHTML =
      'Status: <strong>[TERIMA]</strong> — Siap diterapkan atomik via NamedTempFile (SHA-256 diverifikasi, bisa di-<code>/undo</code>).';
  });

  rejectBtn.addEventListener('click', () => {
    rejectBtn.classList.add('is-selected');
    acceptBtn.classList.remove('is-selected');
    reviewStatus.innerHTML =
      'Status: <strong>[TOLAK]</strong> — File di disk tetap utuh tanpa perubahan apa pun.';
  });
}

// Command reference tabs (CLI vs TUI)
document.querySelectorAll('.cmd-tab').forEach((tab) => {
  tab.addEventListener('click', () => {
    const target = tab.getAttribute('data-cmd-tab');
    document.querySelectorAll('.cmd-tab').forEach((t) => t.classList.remove('is-active'));
    document.querySelectorAll('.cmd-panel').forEach((p) => p.classList.remove('is-active'));
    tab.classList.add('is-active');
    const panel = document.querySelector(`[data-cmd-panel="${target}"]`);
    if (panel) panel.classList.add('is-active');
  });
});

// Copy-to-clipboard buttons
document.querySelectorAll('.copy-btn').forEach((btn) => {
  btn.addEventListener('click', async () => {
    const id = btn.getAttribute('data-copy-target');
    const el = id ? document.getElementById(id) : null;
    if (!el) return;
    const text = el.textContent ? el.textContent.trim() : '';
    if (!btn.dataset.origLabel) {
      btn.dataset.origLabel = btn.textContent || 'Salin';
    }
    const origLabel = btn.dataset.origLabel;
    try {
      await navigator.clipboard.writeText(text);
      btn.textContent = 'Tersalin!';
    } catch {
      btn.textContent = 'Gagal';
    }
    clearTimeout(Number(btn.dataset.copyTimer || 0));
    btn.dataset.copyTimer = String(
      setTimeout(() => {
        btn.textContent = origLabel;
      }, 1400)
    );
  });
});

// Scroll reveal
const observer = new IntersectionObserver(
  (entries) => {
    for (const entry of entries) {
      if (entry.isIntersecting) {
        entry.target.classList.add('is-visible');
        observer.unobserve(entry.target);
      }
    }
  },
  { threshold: 0.12 }
);

document.querySelectorAll('.reveal').forEach((el) => observer.observe(el));
