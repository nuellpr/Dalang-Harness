# Konfigurasi Pengaturan Harness — Selaras OpenCode v2.6.7 & WorkBuddy 5.12.5

Berkas: `~/.harness/settings.json` (ditulis atomik oleh backend GUI; dapat diedit
langsung atau lewat **Pengaturan → Konfigurasi** di Harness Desktop).

Sumber referensi nyata:

| Referensi | Berkas / bukti |
| :--- | :--- |
| OpenCode desktop `settings.v3` | `%APPDATA%/rune-opencode.stable/opencode.sqlite` tabel `state`, key `opencode.global.dat` → `settings.v3` (section `general`, `appearance`, `keybinds`, `permissions`, `workspaces`, `notifications`, `sounds`, `navigation`) |
| OpenCode desktop `rune.settings` | key `opencode.global.dat` → `rune.settings` (`disableLocalServer`, `appearance`, `backgroundNoticeShown`, `terminalPlacement`, `spellcheck`, `fileLinks`, `theme`, `keepScreenActive`, `textRenderer`, `renderer`, `terminalFont`, `scrollToBottomOnSubmit`, `pinchZoom`, `chatgptPlanWelcomeSeen`, `closeToTray`, `developer`, `keepServiceRunning`, `terminal`, `spellcheckLanguages`) |
| OpenCode locale | `%LOCALAPPDATA%/Programs/@opencode-aidesktop/i18n/id.txt` (label opsi: Tema, Tampilan, Font UI, Font kode, Font terminal, Posisi tab, Tata letak antarmuka, Navigasi, Perilaku tindak lanjut, Terima izin otomatis, Tampilkan agen, Efek suara, dll.) |
| WorkBuddy preference schema | `app.asar` → `main/config.js`: `theme` (`auto`), `language` (`zh-CN`), `fontSize` (14; 12–24), `fontSizeLevel` (2; 1–6), `defaultModelId`, `localTaskPermissionMode` (`default-sandbox`/`full-access`), `sandboxSafetyEnabled` (true) |
| WorkBuddy `app-config.json` | `~/.workbuddy-ai/app/app-config.json` + `main/app-config-keys.js`: `locale`, `disableAgentTeams`, `personalization` (`toneStyle`, `customPrompt`), `browserControlEnabled`, `computerUseEnabled`, `computerUseBlockedApps`, `sandboxSafetyEnabled`, `disableLocalSkillsMemory`, `prewarmPoolSize` |
| WorkBuddy pengaturan UI | `renderer/assets/settings-route-*.js` (tab: `account`, `subscriptionUsage`, `connectors`, `settings`, `appearance`, `extensions`, `deviceConnections`, `securityCenter`, `keyboardShortcuts`, `memory`, `models`, `claw`, `buddyApps`, `personalization`, `conversationFlow`, `dataManagement`, `dataImport`, `helpFeedback`, `getHelp`) & locale `id-id` |

## Struktur & nilai default akhir

```json
{
  "$schema": "https://opencode.ai/config.json",
  "version": 3,
  "general": {
    "autoSave": true,
    "showFileTree": true,
    "releaseNotes": true,
    "showNavigation": false,
    "showSearch": true,
    "showTerminal": false,
    "timelineDetail": {
      "shell": { "placement": "grouped", "details": "collapsed" },
      "edit": { "placement": "grouped", "details": "collapsed" },
      "thinking": { "placement": "grouped", "details": "collapsed" },
      "subagents": { "placement": "grouped" },
      "notices": { "placement": "grouped" },
      "tools": { "placement": "grouped" },
      "commentary": { "placement": "grouped" }
    },
    "showCustomAgents": true,
    "showTurnDiffs": true,
    "backgroundActivity": "left",
    "timelineWidth": "comfortable",
    "foldUserMessages": true,
    "wrapCodeBlocks": true,
    "sharedSidePanel": true,
    "sidebarOrganize": "list",
    "mobileTitlebarPosition": "top",
    "followUpBehavior": "steer",
    "questionSubmitKey": "enter",
    "mobileDiffWrap": true
  },
  "appearance": {
    "fontSize": 14,
    "mono": "",
    "sans": "",
    "terminal": "",
    "tabLayout": "horizontal",
    "sidebarOpen": true,
    "reduceMotion": "system"
  },
  "rune": {
    "disableLocalServer": false,
    "appearance": "system",
    "backgroundNoticeShown": true,
    "terminalPlacement": "side",
    "spellcheck": true,
    "fileLinks": "side-panel",
    "theme": "opencode",
    "keepScreenActive": false,
    "textRenderer": "default",
    "renderer": "auto",
    "terminalFont": 3,
    "scrollToBottomOnSubmit": true,
    "pinchZoom": true,
    "chatgptPlanWelcomeSeen": false,
    "closeToTray": false,
    "developer": { "rewind": false },
    "keepServiceRunning": true,
    "terminal": { "optionAsMeta": false, "marks": [], "leaderKey": null },
    "spellcheckLanguages": []
  },
  "keybinds": {},
  "permissions": { "autoApprove": true, "autoApproveProjects": {} },
  "workspaces": { "startIn": "project", "worktree": "default", "lastUsed": {} },
  "notifications": { "agent": true, "permissions": true, "questions": true, "errors": true, "previews": true },
  "sounds": {
    "agentEnabled": true, "agent": "yup-04",
    "permissionsEnabled": true, "permissions": "bip-bop-03",
    "questionsEnabled": true, "questions": "staplebops-05",
    "errorsEnabled": false, "errors": "nope-03",
    "interfaceEnabled": true
  },
  "navigation": {
    "mode": "tabs", "sidebarSort": "recent", "groupBy": "none", "manualGroupBy": "none",
    "rowDetails": "compact", "showProject": false, "showServer": false, "showTime": false,
    "showCount": true, "rowActions": [], "hideAction": "ask", "subagents": false
  },
  "language": { "locale": "id" },
  "model": { "favorite": [], "recent": [], "presets": [] },
  "workbuddy": {
    "preferences": {
      "theme": "auto",
      "language": "zh-CN",
      "fontSize": 14,
      "fontSizeLevel": 2,
      "defaultModelId": "",
      "localTaskPermissionMode": "default-sandbox",
      "sandboxSafetyEnabled": true
    },
    "appConfig": {
      "locale": "id-ID",
      "disableAgentTeams": true,
      "personalization": {
        "toneStyle": "default",
        "customPrompt": "",
        "loadingTips": true,
        "fileChanges": true,
        "homeTaskRecommend": true,
        "followUpRecommend": true
      },
      "browserControlEnabled": false,
      "computerUseEnabled": false,
      "computerUseBlockedApps": [],
      "sandboxSafetyEnabled": true,
      "disableLocalSkillsMemory": false,
      "prewarmPoolSize": 1
    }
  }
}
```

Catatan sumber nilai:
- `rune.theme` default `opencode`; state OpenCode yang teramati di mesin ini memakai
  `amoled` (pilihan pengguna). `language.locale` `id` dan `workbuddy.appConfig.locale`
  `id-ID` mengikuti locale terpasang OpenCode/WorkBuddy di mesin ini; default pabrik
  WorkBuddy untuk preferensi `language` adalah `zh-CN` (dipertahankan di
  `workbuddy.preferences.language`).
- `workbuddy.appConfig.personalization.toneStyle` default `default` (WorkBuddy UI:
  Default/Profesional/Ramah/Sederhana/Kreatif/Efisien/Sarkastik/Sokratik).

## Pemetaan preferensi lama (`gui_prefs.json`) — perilaku tidak berubah

| Kunci lama | Kunci baru | Arah |
| :--- | :--- | :--- |
| `auto_accept` | `permissions.autoApprove` | dua arah |
| `language` (`id`/`en`) | `language.locale` + `workbuddy.appConfig.locale` (`id-ID`/`en-US`) | dua arah |
| `layout` (`tab`/`side`) | `appearance.tabLayout` (`horizontal`/`vertical`) + `navigation.mode` (`tabs`/`list`) | dua arah |
| `show_agents` | `general.showCustomAgents` | dua arah |
| `default_model` | `workbuddy.preferences.defaultModelId` | dua arah |
| `mode`, `recent_projects`, `last_project` | tetap di `gui_prefs.json` (bukan bagian skema settings) | — |

Sinkronisasi lain: `appearance.fontSize` ↔ `workbuddy.preferences.fontSize`;
`workbuddy.preferences.sandboxSafetyEnabled` ↔ `workbuddy.appConfig.sandboxSafetyEnabled`.

## API & UI

- `GET /api/settings` → `{ ok, path, settings }`
- `POST /api/settings` → deep-merge patch, sinkronkan field cermin & preferensi lama,
  tulis `~/.harness/settings.json`, balas `{ ok, settings, preferences }`
- `GET/POST /api/preferences` tetap ada (kompatibel) dan sekarang ikut menyinkronkan
  `settings.json`.
- UI: **Pengaturan** memiliki section: Umum, Tampilan, Notifikasi & Suara, Navigasi,
  Izin & Keamanan, Personalisasi, Memori, Model, Penyedia, Ekstensi, Ruang kerja,
  Pintasan, Canggih, Konfigurasi (JSON editor + salin/muat ulang/simpan), Tentang.
  Alias hash lama (`#settings/prefs`, `#settings/shortcuts`, `#settings/project`,
  `#settings/workspace`, `#settings/skills`) tetap diarahkan ke section baru.
