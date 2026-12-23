// Shared authentication modal (Email+Password+OTP 5x/24h, Google OAuth, Terms/Privacy)
(function () {
  const state = {
    user: null,
    installedCount: 0,
    googleEnabled: true,
    mode: 'login', // 'login' | 'register'
    step: 'credentials', // 'credentials' | 'otp'
    challengeId: null,
    challengeEmail: '',
    challengePurpose: 'login',
    attemptsRemaining: 5,
    resendSeconds: 0,
    resendTimer: null,
    pendingAfterAuth: null,
  };

  const AUTH_ERROR_MESSAGES = {
    google_not_configured: 'Login Google belum aktif di server.',
    invalid_callback: 'Respons login Google tidak valid. Silakan coba lagi.',
    state_expired: 'Sesi login Google kedaluwarsa. Silakan ulangi.',
    google_exchange_failed:
      'Gagal menukar token Google. Pastikan Authorized Redirect URI di Google Cloud menyertakan https://dalangharness.web.id/api/auth/google/callback.',
    google_email_unverified: 'Email akun Google Anda belum terverifikasi.',
    access_denied: 'Login Google dibatalkan.',
    otp_locked: 'Akun terkunci sementara selama 24 jam karena 5 kali percobaan OTP gagal.',
    otp_cooldown: 'Kode OTP baru saja dikirim. Tunggu sebentar sebelum mencoba lagi.',
    otp_send_failed: 'Gagal mengirim kode OTP ke email Google Anda. Silakan coba lagi.',
  };

  function escapeHtml(str) {
    return String(str ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;')
      .replace(/'/g, '&#39;');
  }

  function initials(name) {
    const parts = String(name || 'U').trim().split(/\s+/).filter(Boolean);
    return (parts[0]?.[0] || 'U').toUpperCase() + (parts[1]?.[0] || '').toUpperCase();
  }

  function stopResendTimer() {
    if (state.resendTimer) {
      clearInterval(state.resendTimer);
      state.resendTimer = null;
    }
  }

  function startResendTimer(seconds) {
    stopResendTimer();
    state.resendSeconds = Math.max(0, Number(seconds) || 0);
    updateResendBtn();
    if (state.resendSeconds <= 0) return;
    state.resendTimer = setInterval(() => {
      state.resendSeconds -= 1;
      if (state.resendSeconds <= 0) {
        state.resendSeconds = 0;
        stopResendTimer();
      }
      updateResendBtn();
    }, 1000);
  }

  function updateResendBtn() {
    ['otp-resend-btn', 'reset-resend-btn'].forEach((id) => {
      const btn = document.getElementById(id);
      if (!btn) return;
      if (state.resendSeconds > 0) {
        btn.disabled = true;
        btn.textContent = `Kirim ulang (${state.resendSeconds}d)`;
      } else {
        btn.disabled = false;
        btn.textContent = 'Kirim ulang kode OTP';
      }
    });
  }

  function ensureAuthModal() {
    if (document.getElementById('auth-modal')) return;
    const el = document.createElement('div');
    el.id = 'auth-modal';
    el.className = 'modal-backdrop';
    el.hidden = true;
    el.setAttribute('role', 'dialog');
    el.setAttribute('aria-modal', 'true');
    el.setAttribute('aria-labelledby', 'auth-modal-title');
    el.innerHTML = `
      <div class="modal-card">
        <button type="button" class="modal-close" id="auth-close-btn" aria-label="Tutup">×</button>

        <!-- Step 1: Credentials & Google -->
        <div id="auth-step-credentials">
          <div class="auth-tabs" role="tablist">
            <button type="button" class="auth-tab is-active" data-auth-tab="login">Masuk</button>
            <button type="button" class="auth-tab" data-auth-tab="register">Daftar Akun</button>
          </div>
          <h2 id="auth-modal-title">Masuk ke Harness</h2>
          <p class="modal-sub" id="auth-modal-sub">Kelola plugin, koneksi OAuth, dan sinkronisasi workspace Harness Anda.</p>

          <a href="/api/auth/google/start?next=%2Fplugins" class="btn-google" id="auth-google-btn">
            <svg viewBox="0 0 24 24" width="18" height="18" aria-hidden="true">
              <path fill="#EA4335" d="M12 5.38c1.62 0 3.06.56 4.21 1.64l3.15-3.15C17.45 2.09 14.97 1 12 1 7.7 1 3.99 3.47 2.18 7.07l3.66 2.84c.87-2.6 3.3-4.53 6.16-4.53z"/>
              <path fill="#4285F4" d="M23.49 12.27c0-.79-.07-1.54-.19-2.27H12v4.51h6.47c-.29 1.48-1.14 2.73-2.4 3.58v3h3.86c2.26-2.09 3.56-5.17 3.56-8.82z"/>
              <path fill="#FBBC05" d="M5.84 14.09c-.22-.66-.35-1.36-.35-2.09s.13-1.43.35-2.09V7.07H2.18C1.43 8.55 1 10.22 1 12s.43 3.45 1.18 4.93l2.85-2.22.81-.62z"/>
              <path fill="#34A853" d="M12 23c2.97 0 5.46-.98 7.28-2.66l-3.86-3c-1.08.72-2.45 1.16-3.42 1.16-2.86 0-5.29-1.93-6.16-4.53H2.18v2.84C3.99 20.53 7.7 23 12 23z"/>
            </svg>
            <span>Lanjutkan dengan Google</span>
          </a>

          <div class="auth-divider" id="auth-google-divider"><span>atau dengan email &amp; OTP</span></div>

          <form id="auth-form" class="modal-form">
            <div class="field" id="auth-name-field" hidden>
              <label for="auth-name">Nama Lengkap</label>
              <input id="auth-name" class="field-input" type="text" autocomplete="name" placeholder="Nama Anda" maxlength="60" />
            </div>
            <div class="field">
              <label for="auth-email">Email</label>
              <input id="auth-email" class="field-input" type="email" autocomplete="email" required placeholder="nama@domain.com" />
            </div>
            <div class="field">
              <div class="field-label-row">
                <label for="auth-password">Kata Sandi</label>
                <button type="button" class="link-btn" id="auth-forgot-link">Lupa kata sandi?</button>
              </div>
              <input id="auth-password" class="field-input" type="password" autocomplete="current-password" required minlength="8" placeholder="Minimal 8 karakter" />
            </div>
            <label class="auth-consent" id="auth-consent-wrap" hidden>
              <input type="checkbox" id="auth-consent-check" />
              <span>Saya menyetujui <a href="/terms" target="_blank" rel="noopener">Ketentuan Layanan</a> &amp; <a href="/privacy" target="_blank" rel="noopener">Kebijakan Privasi</a>.</span>
            </label>
            <div class="form-error" id="auth-error" hidden></div>
            <button type="submit" class="btn btn-primary auth-submit" id="auth-submit-btn">Kirim Kode OTP</button>
          </form>

          <p class="auth-legal-note">
            Setiap masuk &amp; pendaftaran dilindungi kode OTP email. Lihat <a href="/terms">Ketentuan Layanan</a> dan <a href="/privacy">Kebijakan Privasi</a>.
          </p>
        </div>

        <!-- Step 2: 6-Digit Email OTP -->
        <div id="auth-step-otp" hidden>
          <span class="pill" style="margin-bottom:12px;"><span class="pill-dot"></span>Verifikasi Email OTP</span>
          <h2 id="otp-modal-title">Masukkan Kode 6 Digit</h2>
          <p class="modal-sub" id="otp-modal-sub">Kode OTP telah dikirim ke email Anda.</p>

          <form id="otp-form" class="modal-form">
            <div class="field">
              <label for="otp-code-input">Kode Verifikasi (6 angka)</label>
              <input
                id="otp-code-input"
                class="field-input otp-input"
                type="text"
                inputmode="numeric"
                pattern="[0-9]{6}"
                maxlength="6"
                autocomplete="one-time-code"
                required
                placeholder="000000"
              />
            </div>
            <div class="otp-meta">
              <span id="otp-attempts-label">Sisa percobaan: 5 / 5</span>
              <span class="otp-lock-hint">5× gagal = cooldown 24 jam</span>
            </div>
            <div class="form-error" id="otp-error" hidden></div>
            <button type="submit" class="btn btn-primary auth-submit" id="otp-submit-btn">Verifikasi &amp; Lanjutkan</button>
          </form>

          <div class="otp-actions">
            <button type="button" class="btn btn-ghost btn-xs" id="otp-back-btn">← Kembali</button>
            <button type="button" class="btn btn-ghost btn-xs" id="otp-resend-btn">Kirim ulang kode OTP</button>
          </div>
        </div>

        <!-- Step 3: Forgot Password (Email -> OTP + New Password) -->
        <div id="auth-step-forgot" hidden>
          <span class="pill" style="margin-bottom:12px;"><span class="pill-dot"></span>Reset Kata Sandi</span>
          <h2>Lupa Kata Sandi?</h2>
          <p class="modal-sub" id="forgot-sub">Masukkan email akun Anda untuk menerima kode OTP 6 digit reset kata sandi.</p>

          <form id="forgot-email-form" class="modal-form">
            <div class="field">
              <label for="forgot-email-input">Email Terdaftar</label>
              <input id="forgot-email-input" class="field-input" type="email" required placeholder="nama@domain.com" />
            </div>
            <div class="form-error" id="forgot-error" hidden></div>
            <button type="submit" class="btn btn-primary auth-submit" id="forgot-send-btn">Kirim Kode Reset OTP</button>
          </form>

          <form id="reset-confirm-form" class="modal-form" hidden>
            <div class="field">
              <label for="reset-otp-input">Kode OTP (6 angka)</label>
              <input id="reset-otp-input" class="field-input otp-input" type="text" inputmode="numeric" maxlength="6" required placeholder="000000" />
            </div>
            <div class="field">
              <label for="reset-new-pw">Kata Sandi Baru</label>
              <input id="reset-new-pw" class="field-input" type="password" autocomplete="new-password" required minlength="8" placeholder="Minimal 8 karakter" />
            </div>
            <div class="form-error" id="reset-error" hidden></div>
            <button type="submit" class="btn btn-primary auth-submit" id="reset-submit-btn">Simpan Kata Sandi Baru</button>
          </form>

          <div class="otp-actions">
            <button type="button" class="btn btn-ghost btn-xs" id="forgot-back-btn">← Kembali ke Masuk</button>
            <button type="button" class="btn btn-ghost btn-xs" id="reset-resend-btn" hidden>Kirim ulang kode OTP</button>
          </div>
        </div>
      </div>
    `;
    document.body.appendChild(el);

    document.getElementById('auth-close-btn').addEventListener('click', closeAuthModal);
    el.addEventListener('click', (ev) => {
      if (ev.target === el) closeAuthModal();
    });
    el.querySelectorAll('[data-auth-tab]').forEach((btn) => {
      btn.addEventListener('click', () => setMode(btn.getAttribute('data-auth-tab')));
    });
    document.getElementById('auth-form').addEventListener('submit', handleCredentialsSubmit);
    document.getElementById('otp-form').addEventListener('submit', handleOtpSubmit);
    document.getElementById('otp-back-btn').addEventListener('click', () => {
      stopResendTimer();
      showStep('credentials');
    });
    document.getElementById('otp-resend-btn').addEventListener('click', handleResendOtp);
    document.getElementById('otp-code-input').addEventListener('input', (ev) => {
      ev.target.value = ev.target.value.replace(/\D/g, '').slice(0, 6);
    });
    document.getElementById('reset-otp-input').addEventListener('input', (ev) => {
      ev.target.value = ev.target.value.replace(/\D/g, '').slice(0, 6);
    });
    document.getElementById('auth-forgot-link').addEventListener('click', () => {
      stopResendTimer();
      document.getElementById('forgot-error').hidden = true;
      document.getElementById('reset-error').hidden = true;
      document.getElementById('forgot-email-form').hidden = false;
      document.getElementById('reset-confirm-form').hidden = true;
      document.getElementById('reset-resend-btn').hidden = true;
      document.getElementById('forgot-sub').textContent =
        'Masukkan email akun Anda untuk menerima kode OTP 6 digit reset kata sandi.';
      document.getElementById('forgot-email-input').value = document.getElementById('auth-email').value.trim();
      showStep('forgot');
    });
    document.getElementById('forgot-back-btn').addEventListener('click', () => {
      stopResendTimer();
      showStep('credentials');
    });
    document.getElementById('reset-resend-btn').addEventListener('click', handleResendResetOtp);
    document.getElementById('forgot-email-form').addEventListener('submit', handleForgotEmailSubmit);
    document.getElementById('reset-confirm-form').addEventListener('submit', handleResetConfirmSubmit);
  }

  function showStep(step) {
    state.step = step;
    const credEl = document.getElementById('auth-step-credentials');
    const otpEl = document.getElementById('auth-step-otp');
    const forgotEl = document.getElementById('auth-step-forgot');
    if (credEl) credEl.hidden = step !== 'credentials';
    if (otpEl) otpEl.hidden = step !== 'otp';
    if (forgotEl) forgotEl.hidden = step !== 'forgot';
    if (step === 'otp') {
      const inp = document.getElementById('otp-code-input');
      if (inp) {
        inp.value = '';
        setTimeout(() => inp.focus(), 20);
      }
    } else if (step === 'forgot') {
      setTimeout(() => document.getElementById('forgot-email-input')?.focus(), 20);
    }
  }

  function syncGoogleButton() {
    const gBtn = document.getElementById('auth-google-btn');
    const gDiv = document.getElementById('auth-google-divider');
    if (!gBtn || !gDiv) return;
    gBtn.hidden = !state.googleEnabled;
    gDiv.hidden = !state.googleEnabled;
    const nextPath =
      window.location.pathname === '/plugins' || window.location.pathname === '/plugins.html'
        ? '/plugins'
        : '/';
    gBtn.setAttribute('href', `/api/auth/google/start?next=${encodeURIComponent(nextPath)}`);
  }

  function setMode(mode) {
    state.mode = mode === 'register' ? 'register' : 'login';
    const modal = document.getElementById('auth-modal');
    if (!modal) return;
    showStep('credentials');
    syncGoogleButton();
    modal.querySelectorAll('[data-auth-tab]').forEach((b) => {
      b.classList.toggle('is-active', b.getAttribute('data-auth-tab') === state.mode);
    });
    const isReg = state.mode === 'register';
    document.getElementById('auth-name-field').hidden = !isReg;
    document.getElementById('auth-name').required = isReg;
    document.getElementById('auth-consent-wrap').hidden = !isReg;
    document.getElementById('auth-consent-check').required = isReg;
    document.getElementById('auth-forgot-link').hidden = isReg;
    document.getElementById('auth-modal-title').textContent = isReg ? 'Buat Akun Harness' : 'Masuk ke Harness';
    document.getElementById('auth-modal-sub').textContent = isReg
      ? 'Daftar akun lalu verifikasi lewat kode OTP 6 digit yang dikirim ke email Anda.'
      : 'Masuk dengan Google atau email + verifikasi kode OTP 6 digit.';
    document.getElementById('auth-password').setAttribute(
      'autocomplete',
      isReg ? 'new-password' : 'current-password'
    );
    document.getElementById('auth-submit-btn').textContent = isReg ? 'Daftar & Kirim OTP' : 'Masuk & Kirim OTP';
    const err = document.getElementById('auth-error');
    err.hidden = true;
    err.textContent = '';
  }

  function openAuthModal(mode = 'login', afterAuth = null, initialError = '') {
    ensureAuthModal();
    state.pendingAfterAuth = typeof afterAuth === 'function' ? afterAuth : null;
    setMode(mode);
    const modal = document.getElementById('auth-modal');
    modal.hidden = false;
    if (initialError) {
      const err = document.getElementById('auth-error');
      err.textContent = initialError;
      err.hidden = false;
    }
    setTimeout(() => {
      const target =
        state.mode === 'register'
          ? document.getElementById('auth-name')
          : document.getElementById('auth-email');
      if (target) target.focus();
    }, 20);
  }

  function closeAuthModal() {
    stopResendTimer();
    const modal = document.getElementById('auth-modal');
    if (modal) modal.hidden = true;
    state.pendingAfterAuth = null;
    state.challengeId = null;
  }

  async function handleCredentialsSubmit(ev) {
    ev.preventDefault();
    const errEl = document.getElementById('auth-error');
    const submitBtn = document.getElementById('auth-submit-btn');
    errEl.hidden = true;

    const isReg = state.mode === 'register';
    if (isReg && !document.getElementById('auth-consent-check').checked) {
      errEl.textContent = 'Centang persetujuan Ketentuan Layanan & Kebijakan Privasi terlebih dahulu.';
      errEl.hidden = false;
      return;
    }

    submitBtn.disabled = true;
    const prevLabel = submitBtn.textContent;
    submitBtn.textContent = 'Mengirim kode OTP...';

    const payload = {
      email: document.getElementById('auth-email').value.trim(),
      password: document.getElementById('auth-password').value,
    };
    if (isReg) {
      payload.name = document.getElementById('auth-name').value.trim();
    }

    try {
      const res = await fetch(isReg ? '/api/auth/register' : '/api/auth/login', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        errEl.textContent = data.error || 'Autentikasi gagal.';
        errEl.hidden = false;
        return;
      }

      if (data.otp_required) {
        state.challengeId = data.challenge_id;
        state.challengeEmail = data.email || payload.email;
        state.challengePurpose = data.purpose || state.mode;
        state.attemptsRemaining = data.attempts_remaining ?? 5;
        document.getElementById('otp-modal-sub').innerHTML = `Kode OTP 6 digit telah dikirim ke <strong>${escapeHtml(
          state.challengeEmail
        )}</strong>. Periksa Inbox atau folder Spam.`;
        document.getElementById('otp-attempts-label').textContent = `Sisa percobaan: ${state.attemptsRemaining} / 5`;
        const otpErr = document.getElementById('otp-error');
        otpErr.hidden = true;
        otpErr.textContent = '';
        startResendTimer(data.resend_cooldown || 45);
        showStep('otp');
        return;
      }

      completeLogin(data.user);
    } catch {
      errEl.textContent = 'Tidak dapat terhubung ke server Harness.';
      errEl.hidden = false;
    } finally {
      submitBtn.disabled = false;
      submitBtn.textContent = prevLabel;
    }
  }

  async function handleOtpSubmit(ev) {
    ev.preventDefault();
    const errEl = document.getElementById('otp-error');
    const submitBtn = document.getElementById('otp-submit-btn');
    const code = document.getElementById('otp-code-input').value.trim();
    errEl.hidden = true;

    if (!/^\d{6}$/.test(code)) {
      errEl.textContent = 'Masukkan 6 digit angka kode OTP.';
      errEl.hidden = false;
      return;
    }

    submitBtn.disabled = true;
    const prevLabel = submitBtn.textContent;
    submitBtn.textContent = 'Memverifikasi...';

    try {
      const res = await fetch('/api/auth/verify-otp', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ challenge_id: state.challengeId, code }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        if (typeof data.attempts_remaining === 'number') {
          state.attemptsRemaining = data.attempts_remaining;
          document.getElementById('otp-attempts-label').textContent = `Sisa percobaan: ${state.attemptsRemaining} / 5`;
        }
        errEl.textContent = data.error || 'Verifikasi OTP gagal.';
        errEl.hidden = false;
        return;
      }
      completeLogin(data.user);
    } catch {
      errEl.textContent = 'Gagal terhubung ke server saat memverifikasi OTP.';
      errEl.hidden = false;
    } finally {
      submitBtn.disabled = false;
      submitBtn.textContent = prevLabel;
    }
  }

  async function handleResendOtp() {
    const errEl = document.getElementById('otp-error');
    errEl.hidden = true;
    try {
      const res = await fetch('/api/auth/resend-otp', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ challenge_id: state.challengeId }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        errEl.textContent = data.error || 'Gagal mengirim ulang kode OTP.';
        errEl.hidden = false;
        return;
      }
      startResendTimer(data.resend_cooldown || 45);
      document.getElementById('otp-modal-sub').innerHTML = `Kode OTP baru telah dikirim ulang ke <strong>${escapeHtml(
        state.challengeEmail
      )}</strong>.`;
    } catch {
      errEl.textContent = 'Gagal mengirim ulang kode OTP.';
      errEl.hidden = false;
    }
  }

  async function handleForgotEmailSubmit(ev) {
    ev.preventDefault();
    const errEl = document.getElementById('forgot-error');
    const btn = document.getElementById('forgot-send-btn');
    errEl.hidden = true;
    btn.disabled = true;
    const email = document.getElementById('forgot-email-input').value.trim();
    try {
      const res = await fetch('/api/auth/forgot-password', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ email }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        errEl.textContent = data.error || 'Gagal mengirim kode reset.';
        errEl.hidden = false;
        return;
      }
      if (data.generic || !data.challenge_id) {
        document.getElementById('forgot-sub').textContent =
          data.message ||
          'Jika email tersebut terdaftar, kode OTP reset telah dikirim. Periksa Inbox atau folder Spam.';
        return;
      }
      state.challengeId = data.challenge_id;
      state.challengeEmail = email;
      state.challengePurpose = 'reset';
      document.getElementById('forgot-sub').innerHTML = `Kode OTP reset telah dikirim ke <strong>${escapeHtml(
        email
      )}</strong>. Masukkan kode dan kata sandi baru Anda.`;
      document.getElementById('forgot-email-form').hidden = true;
      document.getElementById('reset-confirm-form').hidden = false;
      document.getElementById('reset-resend-btn').hidden = false;
      startResendTimer(data.resend_cooldown || 45);
      document.getElementById('reset-otp-input').focus();
    } catch {
      errEl.textContent = 'Gagal terhubung ke server.';
      errEl.hidden = false;
    } finally {
      btn.disabled = false;
    }
  }

  async function handleResendResetOtp() {
    const errEl = document.getElementById('reset-error');
    errEl.hidden = true;
    try {
      const res = await fetch('/api/auth/resend-otp', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ challenge_id: state.challengeId }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        errEl.textContent = data.error || 'Gagal mengirim ulang kode OTP reset.';
        errEl.hidden = false;
        return;
      }
      startResendTimer(data.resend_cooldown || 45);
      document.getElementById('forgot-sub').innerHTML = `Kode OTP reset baru telah dikirim ulang ke <strong>${escapeHtml(
        state.challengeEmail
      )}</strong>.`;
    } catch {
      errEl.textContent = 'Gagal mengirim ulang kode OTP reset.';
      errEl.hidden = false;
    }
  }

  async function handleResetConfirmSubmit(ev) {
    ev.preventDefault();
    const errEl = document.getElementById('reset-error');
    const btn = document.getElementById('reset-submit-btn');
    errEl.hidden = true;
    btn.disabled = true;
    const code = document.getElementById('reset-otp-input').value.trim();
    const newPassword = document.getElementById('reset-new-pw').value;
    try {
      const res = await fetch('/api/auth/reset-password', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ challenge_id: state.challengeId, code, new_password: newPassword }),
      });
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        errEl.textContent = data.error || 'Gagal mereset kata sandi.';
        errEl.hidden = false;
        return;
      }
      document.getElementById('reset-confirm-form').reset();
      completeLogin(data.user);
    } catch {
      errEl.textContent = 'Gagal terhubung ke server.';
      errEl.hidden = false;
    } finally {
      btn.disabled = false;
    }
  }

  function openAccountModal() {
    if (!state.user) return;
    let modal = document.getElementById('account-modal');
    if (!modal) {
      modal = document.createElement('div');
      modal.id = 'account-modal';
      modal.className = 'modal-backdrop';
      modal.hidden = true;
      modal.setAttribute('role', 'dialog');
      modal.setAttribute('aria-modal', 'true');
      modal.innerHTML = `
        <div class="modal-card">
          <button type="button" class="modal-close" id="acc-close-btn" aria-label="Tutup">×</button>
          <h2>Pengaturan Akun</h2>
          <p class="modal-sub" id="acc-email-sub"></p>
          <form id="acc-profile-form" class="modal-form">
            <div class="field">
              <label for="acc-name-input">Nama Tampilan</label>
              <input id="acc-name-input" class="field-input" type="text" required minlength="2" maxlength="60" />
            </div>
            <div class="field">
              <label for="acc-cur-pw">Kata Sandi Saat Ini (kosongkan jika tidak ganti sandi)</label>
              <input id="acc-cur-pw" class="field-input" type="password" autocomplete="current-password" />
            </div>
            <div class="field">
              <label for="acc-new-pw">Kata Sandi Baru (opsional, min. 8 karakter)</label>
              <input id="acc-new-pw" class="field-input" type="password" autocomplete="new-password" minlength="8" />
            </div>
            <div class="form-error" id="acc-error" hidden></div>
            <div class="form-success" id="acc-success" hidden></div>
            <button type="submit" class="btn btn-primary btn-sm" id="acc-save-btn">Simpan Perubahan</button>
          </form>
          <div class="danger-zone">
            <strong>Hapus Akun Permanen</strong>
            <p>Menghapus akun akan menghapus seluruh sesi dan daftar plugin di workspace Anda.</p>
            <div class="danger-row">
              <input id="acc-del-confirm" class="field-input field-input-sm" type="email" placeholder="Ketik email Anda untuk konfirmasi" />
              <input id="acc-del-pw" class="field-input field-input-sm" type="password" autocomplete="current-password" placeholder="Kata sandi saat ini (jika punya)" />
              <button type="button" class="btn btn-danger btn-sm" id="acc-delete-btn">Hapus Akun</button>
            </div>
          </div>
        </div>
      `;
      document.body.appendChild(modal);
      document.getElementById('acc-close-btn').addEventListener('click', () => (modal.hidden = true));
      modal.addEventListener('click', (e) => {
        if (e.target === modal) modal.hidden = true;
      });
      document.getElementById('acc-profile-form').addEventListener('submit', async (ev) => {
        ev.preventDefault();
        const err = document.getElementById('acc-error');
        const ok = document.getElementById('acc-success');
        const submitBtn = ev.target.querySelector('button[type="submit"]');
        err.hidden = true;
        ok.hidden = true;
        if (submitBtn) submitBtn.disabled = true;
        const payload = {
          name: document.getElementById('acc-name-input').value.trim(),
          current_password: document.getElementById('acc-cur-pw').value,
          new_password: document.getElementById('acc-new-pw').value,
        };
        try {
          const res = await fetch('/api/auth/profile', {
            method: 'POST',
            credentials: 'same-origin',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify(payload),
          });
          const data = await res.json().catch(() => ({}));
          if (!res.ok) {
            err.textContent = data.error || 'Gagal menyimpan profil.';
            err.hidden = false;
            return;
          }
          state.user = data.user;
          document.getElementById('acc-cur-pw').value = '';
          document.getElementById('acc-new-pw').value = '';
          ok.textContent = 'Profil berhasil diperbarui.';
          ok.hidden = false;
          renderNavAuth();
          window.dispatchEvent(new CustomEvent('harness:auth-changed', { detail: { user: state.user } }));
        } catch (_e) {
          err.textContent = 'Gagal terhubung ke server. Periksa koneksi Anda.';
          err.hidden = false;
        } finally {
          if (submitBtn) submitBtn.disabled = false;
        }
      });
      document.getElementById('acc-delete-btn').addEventListener('click', async (ev) => {
        const err = document.getElementById('acc-error');
        const delBtn = ev.currentTarget;
        err.hidden = true;
        delBtn.disabled = true;
        const confirmEmail = document.getElementById('acc-del-confirm').value.trim();
        const currentPassword = document.getElementById('acc-del-pw')?.value || '';
        try {
          const res = await fetch('/api/auth/account', {
            method: 'DELETE',
            credentials: 'same-origin',
            headers: { 'Content-Type': 'application/json' },
            body: JSON.stringify({ confirm_email: confirmEmail, current_password: currentPassword }),
          });
          const data = await res.json().catch(() => ({}));
          if (!res.ok) {
            err.textContent = data.error || 'Gagal menghapus akun.';
            err.hidden = false;
            return;
          }
          modal.hidden = true;
          state.user = null;
          renderNavAuth();
          window.dispatchEvent(new CustomEvent('harness:auth-changed', { detail: { user: null } }));
        } catch (_e) {
          err.textContent = 'Gagal terhubung ke server. Periksa koneksi Anda.';
          err.hidden = false;
        } finally {
          delBtn.disabled = false;
        }
      });
    }
    document.getElementById('acc-email-sub').textContent = state.user.email;
    document.getElementById('acc-name-input').value = state.user.name || '';
    document.getElementById('acc-del-confirm').value = '';
    if (document.getElementById('acc-del-pw')) document.getElementById('acc-del-pw').value = '';
    document.getElementById('acc-error').hidden = true;
    document.getElementById('acc-success').hidden = true;
    modal.hidden = false;
  }

  function completeLogin(user) {
    state.user = user;
    const cb = state.pendingAfterAuth;
    closeAuthModal();
    document.getElementById('auth-form')?.reset();
    document.getElementById('otp-form')?.reset();
    renderNavAuth();
    window.dispatchEvent(new CustomEvent('harness:auth-changed', { detail: { user: state.user } }));
    if (cb) cb(state.user);
  }

  async function logout() {
    try {
      await fetch('/api/auth/logout', {
        method: 'POST',
        credentials: 'same-origin',
        headers: { 'Content-Type': 'application/json' },
        body: '{}',
      });
    } catch {
      // ignore
    }
    state.user = null;
    state.installedCount = 0;
    renderNavAuth();
    window.dispatchEvent(new CustomEvent('harness:auth-changed', { detail: { user: null } }));
  }

  function renderNavAuth() {
    const slot = document.getElementById('nav-auth-slot');
    if (!slot) return;
    if (!state.user) {
      slot.innerHTML = `
        <button type="button" class="btn btn-ghost btn-sm" data-open-auth="login">Masuk</button>
        <button type="button" class="btn btn-primary btn-sm" data-open-auth="register">Daftar</button>
      `;
      slot.querySelectorAll('[data-open-auth]').forEach((b) => {
        b.addEventListener('click', () => openAuthModal(b.getAttribute('data-open-auth')));
      });
      return;
    }

    slot.innerHTML = `
      <div class="account-menu">
        <button type="button" class="account-pill" id="account-menu-btn" aria-expanded="false">
          <span class="account-avatar">${escapeHtml(initials(state.user.name))}</span>
          <span class="account-name">${escapeHtml(state.user.name)}</span>
        </button>
        <div class="account-dropdown" id="account-dropdown" hidden>
          <div class="account-dropdown-head">
            <strong>${escapeHtml(state.user.name)}</strong>
            <span>${escapeHtml(state.user.email)}</span>
          </div>
          <a href="/plugins" class="account-item">Direktori Plugins</a>
          <button type="button" class="account-item" id="btn-account-settings">Pengaturan Akun</button>
          <a href="/privacy" class="account-item">Kebijakan Privasi</a>
          <a href="/terms" class="account-item">Ketentuan Layanan</a>
          <button type="button" class="account-item account-item-danger" id="btn-logout">Keluar</button>
        </div>
      </div>
    `;

    const menuBtn = document.getElementById('account-menu-btn');
    const dd = document.getElementById('account-dropdown');
    menuBtn.addEventListener('click', (e) => {
      e.stopPropagation();
      const open = dd.hidden;
      dd.hidden = !open;
      menuBtn.setAttribute('aria-expanded', String(open));
    });
    document.getElementById('btn-account-settings').addEventListener('click', () => {
      dd.hidden = true;
      openAccountModal();
    });
    document.getElementById('btn-logout').addEventListener('click', logout);
    if (!window.__dalangNavOutsideBound) {
      window.__dalangNavOutsideBound = true;
      document.addEventListener('click', () => {
        const curDd = document.getElementById('account-dropdown');
        const curBtn = document.getElementById('account-menu-btn');
        if (curDd && !curDd.hidden) {
          curDd.hidden = true;
          if (curBtn) curBtn.setAttribute('aria-expanded', 'false');
        }
      });
    }
  }

  async function refreshSession() {
    try {
      const res = await fetch('/api/auth/me', { credentials: 'same-origin' });
      if (res.ok) {
        const data = await res.json();
        state.user = data.user || null;
        state.installedCount = data.installed_count || 0;
        if (typeof data.google_enabled === 'boolean') {
          state.googleEnabled = data.google_enabled;
        }
      }
    } catch {
      // ignore
    }
    renderNavAuth();
    window.dispatchEvent(new CustomEvent('harness:auth-changed', { detail: { user: state.user } }));

    // Resume OTP verification modal after Google OAuth redirect
    const params = new URLSearchParams(window.location.search);
    const otpCid = params.get('otp_challenge');
    if (otpCid) {
      params.delete('otp_challenge');
      const cleanUrl = window.location.pathname + (params.toString() ? `?${params.toString()}` : '');
      window.history.replaceState({}, '', cleanUrl);
      try {
        const chRes = await fetch(`/api/auth/otp-challenge?id=${encodeURIComponent(otpCid)}`, {
          credentials: 'same-origin',
        });
        const chData = await chRes.json().catch(() => ({}));
        if (chRes.ok && chData.challenge_id) {
          ensureAuthModal();
          setMode('login');
          state.challengeId = chData.challenge_id;
          state.challengeEmail = chData.email || '';
          state.challengePurpose = chData.purpose || 'google';
          state.attemptsRemaining = chData.attempts_remaining ?? 5;
          document.getElementById('otp-modal-sub').innerHTML =
            `Login Google berhasil. Masukkan kode OTP 6 digit yang dikirim ke <strong>${escapeHtml(
              state.challengeEmail
            )}</strong> (cek Inbox/Spam).`;
          document.getElementById('otp-attempts-label').textContent =
            `Sisa percobaan: ${state.attemptsRemaining} / 5`;
          const otpErr = document.getElementById('otp-error');
          otpErr.hidden = true;
          otpErr.textContent = '';
          startResendTimer(chData.resend_cooldown ?? 45);
          document.getElementById('auth-modal').hidden = false;
          showStep('otp');
        } else {
          openAuthModal('login', null, chData.error || 'Sesi OTP Google sudah berakhir.');
        }
      } catch {
        openAuthModal('login', null, 'Gagal memuat sesi verifikasi OTP Google.');
      }
      return state.user;
    }

    // Surface Google OAuth redirect error if present
    const authErr = params.get('auth_error');
    if (authErr) {
      const msg = AUTH_ERROR_MESSAGES[authErr] || `Autentikasi Google gagal (${authErr}).`;
      params.delete('auth_error');
      const cleanUrl = window.location.pathname + (params.toString() ? `?${params.toString()}` : '');
      window.history.replaceState({}, '', cleanUrl);
      openAuthModal('login', null, msg);
    }
    return state.user;
  }

  document.addEventListener('keydown', (ev) => {
    if (ev.key === 'Escape') {
      const modal = document.getElementById('auth-modal');
      if (modal && !modal.hidden) closeAuthModal();
      const accModal = document.getElementById('account-modal');
      if (accModal && !accModal.hidden) accModal.hidden = true;
    }
  });

  document.querySelectorAll('[data-open-auth]').forEach((b) => {
    b.addEventListener('click', () => openAuthModal(b.getAttribute('data-open-auth')));
  });

  window.DalangAuth = {
    getUser: () => state.user,
    openAuthModal,
    closeAuthModal,
    refreshSession,
    logout,
    escapeHtml,
  };

  refreshSession();
})();
