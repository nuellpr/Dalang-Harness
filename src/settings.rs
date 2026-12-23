//! Unified settings configuration for Harness.
//!
//! Structure, option names, and defaults mirror the real reference apps:
//! - **OpenCode v2.6.7 desktop** `settings.v3` + `rune.settings` (from
//!   `%APPDATA%/rune-opencode.stable/opencode.sqlite` `state` table) and the
//!   `opencode.json` `$schema`/`version` header.
//! - **WorkBuddy 5.12.5** preference schema (`main/config.js`: `theme`,
//!   `language`, `fontSize`, `fontSizeLevel`, `defaultModelId`,
//!   `localTaskPermissionMode`, `sandboxSafetyEnabled`) and `app-config.json`
//!   keys (`locale`, `disableAgentTeams`, `personalization`, browser/computer
//!   use, sandbox safety, local skills memory, prewarm pool size).
//!
//! Legacy `gui_prefs.json` keys (`auto_accept`, `language`, `layout`,
//! `show_agents`, `default_model`) are bidirectionally mapped so existing
//! behavior stays unchanged.

use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};

use crate::brand;

pub const SETTINGS_VERSION: u32 = 3;

pub fn settings_path() -> Option<PathBuf> {
    brand::config_dir().map(|d| d.join("settings.json"))
}

/// Effective default configuration (OpenCode desktop `settings.v3` + `rune.settings`
/// + `language`/`model`, plus WorkBuddy `preferences` + `appConfig`).
pub fn default_settings() -> Value {
    json!({
        "$schema": "https://opencode.ai/config.json",
        "version": SETTINGS_VERSION,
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
        // OpenCode desktop `rune.settings` (state table, key `rune.settings`).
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
        "permissions": {
            "autoApprove": true,
            "autoApproveProjects": {}
        },
        "workspaces": {
            "startIn": "project",
            "worktree": "default",
            "lastUsed": {}
        },
        "notifications": {
            "agent": true,
            "permissions": true,
            "questions": true,
            "errors": true,
            "previews": true
        },
        "sounds": {
            "agentEnabled": true,
            "agent": "yup-04",
            "permissionsEnabled": true,
            "permissions": "bip-bop-03",
            "questionsEnabled": true,
            "questions": "staplebops-05",
            "errorsEnabled": false,
            "errors": "nope-03",
            "interfaceEnabled": true
        },
        "navigation": {
            "mode": "tabs",
            "sidebarSort": "recent",
            "groupBy": "none",
            "manualGroupBy": "none",
            "rowDetails": "compact",
            "showProject": false,
            "showServer": false,
            "showTime": false,
            "showCount": true,
            "rowActions": [],
            "hideAction": "ask",
            "subagents": false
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
    })
}

fn merge_json(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(dst), Value::Object(src)) => {
            for (k, v) in src {
                if let Some(existing) = dst.get_mut(k) {
                    if existing.is_object() && v.is_object() {
                        merge_json(existing, v);
                    } else {
                        *existing = v.clone();
                    }
                } else {
                    dst.insert(k.clone(), v.clone());
                }
            }
        }
        (dst, src) => *dst = src.clone(),
    }
}

fn set_path(root: &mut Value, path: &[&str], value: Value) {
    if path.is_empty() {
        return;
    }
    let mut cur = root;
    for key in &path[..path.len() - 1] {
        if !cur.is_object() {
            *cur = json!({});
        }
        let obj = cur.as_object_mut().expect("object");
        cur = obj.entry((*key).to_string()).or_insert_with(|| json!({}));
    }
    if !cur.is_object() {
        *cur = json!({});
    }
    cur.as_object_mut()
        .expect("object")
        .insert(path[path.len() - 1].to_string(), value);
}

fn get_path<'a>(root: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut cur = root;
    for key in path {
        cur = cur.get(*key)?;
    }
    Some(cur)
}

/// Maps a short UI locale (`id`, `en`) to a WorkBuddy-style locale (`id-ID`, `en-US`).
pub fn to_workbuddy_locale(locale: &str) -> String {
    let lower = locale.trim().to_ascii_lowercase();
    match lower.as_str() {
        "id" | "id-id" => "id-ID".to_string(),
        "en" | "en-us" => "en-US".to_string(),
        "zh" | "zh-cn" => "zh-CN".to_string(),
        other if other.contains('-') => locale.trim().to_string(),
        other => other.to_string(),
    }
}

/// Maps a WorkBuddy locale (`id-ID`) back to the short OpenCode locale (`id`).
pub fn to_opencode_locale(locale: &str) -> String {
    let lower = locale.trim().to_ascii_lowercase();
    match lower.split(['-', '_']).next().unwrap_or("") {
        "id" => "id".to_string(),
        "en" => "en".to_string(),
        "zh" => "zh".to_string(),
        _ => locale.trim().to_string(),
    }
}

/// Keeps mirrored fields consistent without discarding explicit values.
pub fn normalize_settings(settings: &mut Value) {
    // Locale: top-level language.locale is canonical, mirrored into WorkBuddy appConfig.locale.
    if let Some(locale) = get_path(settings, &["language", "locale"])
        .and_then(Value::as_str)
        .map(str::to_string)
    {
        let wb = to_workbuddy_locale(&locale);
        set_path(settings, &["workbuddy", "appConfig", "locale"], json!(wb));
    }
    // Font size: appearance.fontSize <-> workbuddy.preferences.fontSize.
    if let Some(size) = get_path(settings, &["appearance", "fontSize"]).and_then(Value::as_u64) {
        set_path(
            settings,
            &["workbuddy", "preferences", "fontSize"],
            json!(size),
        );
    }
    // Sandbox safety: WorkBuddy preferences.sandboxSafetyEnabled <-> appConfig.sandboxSafetyEnabled.
    if let Some(flag) = get_path(
        settings,
        &["workbuddy", "preferences", "sandboxSafetyEnabled"],
    )
    .and_then(Value::as_bool)
    {
        set_path(
            settings,
            &["workbuddy", "appConfig", "sandboxSafetyEnabled"],
            json!(flag),
        );
    }
}

pub fn load_settings() -> Value {
    let mut settings = default_settings();
    if let Some(path) = settings_path() {
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(saved) = serde_json::from_str::<Value>(&raw) {
                merge_json(&mut settings, &saved);
            }
        }
    }
    normalize_settings(&mut settings);
    settings
}

pub fn write_settings(settings: &Value) {
    if let Some(path) = settings_path() {
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let mut body = serde_json::to_string_pretty(settings).unwrap_or_default();
        body.push('\n');
        let _ = fs::write(path, body);
    }
}

pub fn write_settings_if_missing(settings: &Value) {
    let missing = settings_path().map(|p| !p.exists()).unwrap_or(false);
    if missing {
        write_settings(settings);
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Bool,
    Int(i64, i64),
    Str,
    Enum(&'static [&'static str]),
    Array,
    Object,
}

fn validate_value(path: &str, value: &Value, kind: Kind) -> Result<(), String> {
    match kind {
        Kind::Bool => {
            if !value.is_boolean() {
                return Err(format!("'{path}' harus boolean."));
            }
        }
        Kind::Int(min, max) => {
            let Some(n) = value.as_i64() else {
                return Err(format!("'{path}' harus bilangan bulat."));
            };
            if n < min || n > max {
                return Err(format!("'{path}' harus di antara {min} dan {max}."));
            }
        }
        Kind::Str => {
            if !value.is_string() {
                return Err(format!("'{path}' harus string."));
            }
        }
        Kind::Enum(options) => {
            let Some(s) = value.as_str() else {
                return Err(format!("'{path}' harus string."));
            };
            if !options.contains(&s) {
                return Err(format!(
                    "'{path}' harus salah satu dari: {}.",
                    options.join(", ")
                ));
            }
        }
        Kind::Array => {
            if !value.is_array() {
                return Err(format!("'{path}' harus array."));
            }
        }
        Kind::Object => {
            if !value.is_object() {
                return Err(format!("'{path}' harus objek."));
            }
        }
    }
    Ok(())
}

/// Validates a partial settings patch against OpenCode/WorkBuddy option types, ranges, and enums.
/// Unknown keys are ignored so forward-compatible config can still be stored.
pub fn validate_settings_patch(patch: &Value) -> Result<(), String> {
    if !patch.is_object() {
        return Err("settings harus objek JSON".into());
    }
    const SECTIONS: [&str; 12] = [
        "general",
        "appearance",
        "rune",
        "keybinds",
        "permissions",
        "workspaces",
        "notifications",
        "sounds",
        "navigation",
        "language",
        "model",
        "workbuddy",
    ];
    for sec in SECTIONS {
        if let Some(v) = patch.get(sec) {
            validate_value(sec, v, Kind::Object)?;
        }
    }
    const BOOLS: [&str; 43] = [
        "general.autoSave",
        "general.showFileTree",
        "general.releaseNotes",
        "general.showNavigation",
        "general.showSearch",
        "general.showTerminal",
        "general.showCustomAgents",
        "general.showTurnDiffs",
        "general.foldUserMessages",
        "general.wrapCodeBlocks",
        "general.sharedSidePanel",
        "general.mobileDiffWrap",
        "appearance.sidebarOpen",
        "rune.spellcheck",
        "rune.keepScreenActive",
        "rune.scrollToBottomOnSubmit",
        "rune.pinchZoom",
        "rune.chatgptPlanWelcomeSeen",
        "rune.closeToTray",
        "rune.keepServiceRunning",
        "rune.disableLocalServer",
        "rune.backgroundNoticeShown",
        "rune.developer.rewind",
        "rune.terminal.optionAsMeta",
        "permissions.autoApprove",
        "notifications.agent",
        "notifications.permissions",
        "notifications.questions",
        "notifications.errors",
        "notifications.previews",
        "sounds.agentEnabled",
        "sounds.permissionsEnabled",
        "sounds.questionsEnabled",
        "sounds.errorsEnabled",
        "sounds.interfaceEnabled",
        "navigation.showProject",
        "navigation.showServer",
        "navigation.showTime",
        "navigation.showCount",
        "navigation.subagents",
        "workbuddy.preferences.sandboxSafetyEnabled",
        "workbuddy.appConfig.disableAgentTeams",
        "workbuddy.appConfig.browserControlEnabled",
    ];
    for path in BOOLS {
        if let Some(v) = get_path(patch, &path.split('.').collect::<Vec<_>>()) {
            validate_value(path, v, Kind::Bool)?;
        }
    }
    for path in [
        "workbuddy.appConfig.computerUseEnabled",
        "workbuddy.appConfig.sandboxSafetyEnabled",
        "workbuddy.appConfig.disableLocalSkillsMemory",
        "workbuddy.appConfig.personalization.loadingTips",
        "workbuddy.appConfig.personalization.fileChanges",
        "workbuddy.appConfig.personalization.homeTaskRecommend",
        "workbuddy.appConfig.personalization.followUpRecommend",
    ] {
        if let Some(v) = get_path(patch, &path.split('.').collect::<Vec<_>>()) {
            validate_value(path, v, Kind::Bool)?;
        }
    }
    const INTS: [(&str, i64, i64); 5] = [
        ("appearance.fontSize", 12, 24),
        ("rune.terminalFont", 1, 10),
        ("workbuddy.preferences.fontSize", 12, 24),
        ("workbuddy.preferences.fontSizeLevel", 1, 6),
        ("workbuddy.appConfig.prewarmPoolSize", 0, 1024),
    ];
    for (path, min, max) in INTS {
        if let Some(v) = get_path(patch, &path.split('.').collect::<Vec<_>>()) {
            validate_value(path, v, Kind::Int(min, max))?;
        }
    }
    for (path, options) in [
        ("appearance.tabLayout", &["horizontal", "vertical"][..]),
        (
            "appearance.reduceMotion",
            &["system", "always", "never"][..],
        ),
        (
            "general.backgroundActivity",
            &["left", "right", "hidden"][..],
        ),
        (
            "general.timelineWidth",
            &["comfortable", "compact", "wide"][..],
        ),
        ("general.sidebarOrganize", &["list", "tabs"][..]),
        ("general.mobileTitlebarPosition", &["top", "bottom"][..]),
        ("general.followUpBehavior", &["steer", "queue"][..]),
        (
            "general.questionSubmitKey",
            &["enter", "ctrl+enter", "alt+enter"][..],
        ),
        ("rune.appearance", &["system", "light", "dark"][..]),
        ("rune.terminalPlacement", &["side", "bottom"][..]),
        ("rune.fileLinks", &["side-panel", "editor", "browser"][..]),
        ("rune.renderer", &["auto", "gpu", "cpu"][..]),
        (
            "workspaces.startIn",
            &["project", "default", "lastUsed", "newWorktree"][..],
        ),
        ("workspaces.worktree", &["default", "new"][..]),
        ("navigation.mode", &["tabs", "list"][..]),
        ("navigation.groupBy", &["none", "project", "server"][..]),
        (
            "navigation.manualGroupBy",
            &["none", "project", "server"][..],
        ),
        (
            "navigation.rowDetails",
            &["compact", "comfortable", "detailed"][..],
        ),
        ("navigation.hideAction", &["ask", "archive", "hide"][..]),
        (
            "workbuddy.preferences.theme",
            &["auto", "light", "dark"][..],
        ),
        (
            "workbuddy.preferences.localTaskPermissionMode",
            &["default-sandbox", "full-access"][..],
        ),
        (
            "workbuddy.appConfig.personalization.toneStyle",
            &[
                "default",
                "professional",
                "friendly",
                "straightforward",
                "creative",
                "efficient",
                "sarcastic",
                "socratic",
            ][..],
        ),
    ] {
        if let Some(v) = get_path(patch, &path.split('.').collect::<Vec<_>>()) {
            validate_value(path, v, Kind::Enum(options))?;
        }
    }
    for path in [
        "appearance.mono",
        "appearance.sans",
        "appearance.terminal",
        "rune.theme",
        "rune.textRenderer",
        "language.locale",
        "workbuddy.preferences.language",
        "workbuddy.preferences.defaultModelId",
        "workbuddy.appConfig.locale",
        "workbuddy.appConfig.personalization.customPrompt",
    ] {
        if let Some(v) = get_path(patch, &path.split('.').collect::<Vec<_>>()) {
            validate_value(path, v, Kind::Str)?;
            if path == "language.locale" && v.as_str().is_some_and(|s| s.trim().is_empty()) {
                return Err("'language.locale' tidak boleh kosong.".into());
            }
            if path == "workbuddy.appConfig.personalization.customPrompt"
                && v.as_str().is_some_and(|s| s.chars().count() > 4000)
            {
                return Err("'customPrompt' maksimal 4000 karakter.".into());
            }
        }
    }
    for path in [
        "rune.spellcheckLanguages",
        "rune.terminal.marks",
        "navigation.rowActions",
        "workbuddy.appConfig.computerUseBlockedApps",
    ] {
        if let Some(v) = get_path(patch, &path.split('.').collect::<Vec<_>>()) {
            validate_value(path, v, Kind::Array)?;
        }
    }
    for path in [
        "keybinds",
        "permissions.autoApproveProjects",
        "workspaces.lastUsed",
        "workbuddy.preferences",
        "workbuddy.appConfig",
        "workbuddy.appConfig.personalization",
        "workbuddy",
    ] {
        if let Some(v) = get_path(patch, &path.split('.').collect::<Vec<_>>()) {
            validate_value(path, v, Kind::Object)?;
        }
    }
    if let Some(v) = get_path(patch, &["workbuddy", "preferences", "sandboxSafetyEnabled"]) {
        validate_value("workbuddy.preferences.sandboxSafetyEnabled", v, Kind::Bool)?;
    }
    if let Some(v) = get_path(patch, &["rune", "terminal", "leaderKey"]) {
        if !v.is_string() && !v.is_null() {
            return Err("'rune.terminal.leaderKey' harus string atau null.".into());
        }
    }
    Ok(())
}

/// Deep-merges a partial settings patch, applies cross-field consistency, writes
/// `~/.harness/settings.json`, and returns the effective settings.
pub fn apply_settings_patch(patch: &Value) -> Value {
    let mut settings = load_settings();
    if let Some(obj) = patch.as_object() {
        // Cross-field mirrors before merging.
        if let Some(locale) = obj
            .get("language")
            .and_then(|v| v.get("locale"))
            .and_then(Value::as_str)
        {
            let wb = to_workbuddy_locale(locale);
            set_path(
                &mut settings,
                &["workbuddy", "appConfig", "locale"],
                json!(wb),
            );
        }
        if let Some(locale) = obj
            .get("workbuddy")
            .and_then(|v| v.get("appConfig"))
            .and_then(|v| v.get("locale"))
            .and_then(Value::as_str)
        {
            let oc = to_opencode_locale(locale);
            set_path(&mut settings, &["language", "locale"], json!(oc));
        }
        if let Some(size) = obj
            .get("appearance")
            .and_then(|v| v.get("fontSize"))
            .and_then(Value::as_u64)
        {
            set_path(
                &mut settings,
                &["workbuddy", "preferences", "fontSize"],
                json!(size),
            );
        }
        if let Some(size) = obj
            .get("workbuddy")
            .and_then(|v| v.get("preferences"))
            .and_then(|v| v.get("fontSize"))
            .and_then(Value::as_u64)
        {
            set_path(&mut settings, &["appearance", "fontSize"], json!(size));
        }
        if let Some(flag) = obj
            .get("workbuddy")
            .and_then(|v| v.get("preferences"))
            .and_then(|v| v.get("sandboxSafetyEnabled"))
            .and_then(Value::as_bool)
        {
            set_path(
                &mut settings,
                &["workbuddy", "appConfig", "sandboxSafetyEnabled"],
                json!(flag),
            );
        }
        if let Some(flag) = obj
            .get("workbuddy")
            .and_then(|v| v.get("appConfig"))
            .and_then(|v| v.get("sandboxSafetyEnabled"))
            .and_then(Value::as_bool)
        {
            set_path(
                &mut settings,
                &["workbuddy", "preferences", "sandboxSafetyEnabled"],
                json!(flag),
            );
        }
    }
    merge_json(&mut settings, patch);
    normalize_settings(&mut settings);
    write_settings(&settings);
    settings
}

/// Copies the settings that back existing Harness GUI behavior into legacy `gui_prefs.json`.
pub fn sync_legacy_from_settings(settings: &Value, legacy: &mut Value) {
    if !legacy.is_object() {
        *legacy = json!({});
    }
    let auto_approve = get_path(settings, &["permissions", "autoApprove"])
        .and_then(Value::as_bool)
        .unwrap_or(true);
    set_path(legacy, &["auto_accept"], json!(auto_approve));

    let locale = get_path(settings, &["language", "locale"])
        .and_then(Value::as_str)
        .unwrap_or("id");
    let short = if locale.to_ascii_lowercase().starts_with("en") {
        "en"
    } else {
        "id"
    };
    set_path(legacy, &["language"], json!(short));

    let tab_layout = get_path(settings, &["appearance", "tabLayout"])
        .and_then(Value::as_str)
        .unwrap_or("horizontal");
    let nav_mode = get_path(settings, &["navigation", "mode"])
        .and_then(Value::as_str)
        .unwrap_or("tabs");
    let layout = if tab_layout == "vertical" || nav_mode == "list" {
        "side"
    } else {
        "tab"
    };
    set_path(legacy, &["layout"], json!(layout));

    let show_agents = get_path(settings, &["general", "showCustomAgents"])
        .and_then(Value::as_bool)
        .unwrap_or(true);
    set_path(legacy, &["show_agents"], json!(show_agents));

    let default_model = get_path(settings, &["workbuddy", "preferences", "defaultModelId"])
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty());
    set_path(
        legacy,
        &["default_model"],
        default_model.map(|m| json!(m)).unwrap_or(Value::Null),
    );
}

/// Applies legacy `gui_prefs.json` keys onto the unified settings structure.
pub fn apply_legacy_prefs_to_settings(legacy: &Value, settings: &mut Value) {
    if let Some(v) = legacy.get("auto_accept").and_then(Value::as_bool) {
        set_path(settings, &["permissions", "autoApprove"], json!(v));
    }
    if let Some(lang) = legacy.get("language").and_then(Value::as_str) {
        let short = if lang.to_ascii_lowercase().starts_with("en") {
            "en"
        } else {
            "id"
        };
        set_path(settings, &["language", "locale"], json!(short));
        set_path(
            settings,
            &["workbuddy", "appConfig", "locale"],
            json!(to_workbuddy_locale(short)),
        );
    }
    if let Some(layout) = legacy.get("layout").and_then(Value::as_str) {
        let (tab_layout, nav_mode) = if layout == "side" {
            ("vertical", "list")
        } else {
            ("horizontal", "tabs")
        };
        set_path(settings, &["appearance", "tabLayout"], json!(tab_layout));
        set_path(settings, &["navigation", "mode"], json!(nav_mode));
    }
    if let Some(show) = legacy.get("show_agents").and_then(Value::as_bool) {
        set_path(settings, &["general", "showCustomAgents"], json!(show));
    }
    if let Some(model) = legacy.get("default_model") {
        let value = model.as_str().unwrap_or("").to_string();
        set_path(
            settings,
            &["workbuddy", "preferences", "defaultModelId"],
            json!(value),
        );
    }
    normalize_settings(settings);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_opencode_and_workbuddy_references() {
        let s = default_settings();
        // OpenCode desktop settings.v3
        assert_eq!(s["version"], 3);
        assert_eq!(s["$schema"], "https://opencode.ai/config.json");
        assert_eq!(s["general"]["autoSave"], true);
        assert_eq!(s["general"]["showFileTree"], true);
        assert_eq!(s["general"]["showNavigation"], false);
        assert_eq!(
            s["general"]["timelineDetail"]["shell"]["placement"],
            "grouped"
        );
        assert_eq!(
            s["general"]["timelineDetail"]["shell"]["details"],
            "collapsed"
        );
        assert_eq!(s["general"]["followUpBehavior"], "steer");
        assert_eq!(s["general"]["questionSubmitKey"], "enter");
        assert_eq!(s["general"]["mobileTitlebarPosition"], "top");
        assert_eq!(s["appearance"]["fontSize"], 14);
        assert_eq!(s["appearance"]["mono"], "");
        assert_eq!(s["appearance"]["sans"], "");
        assert_eq!(s["appearance"]["terminal"], "");
        assert_eq!(s["appearance"]["tabLayout"], "horizontal");
        assert_eq!(s["appearance"]["sidebarOpen"], true);
        assert_eq!(s["appearance"]["reduceMotion"], "system");
        assert_eq!(s["rune"]["disableLocalServer"], false);
        assert_eq!(s["rune"]["appearance"], "system");
        assert_eq!(s["rune"]["terminalPlacement"], "side");
        assert_eq!(s["rune"]["spellcheck"], true);
        assert_eq!(s["rune"]["fileLinks"], "side-panel");
        assert_eq!(s["rune"]["theme"], "opencode");
        assert_eq!(s["rune"]["keepScreenActive"], false);
        assert_eq!(s["rune"]["textRenderer"], "default");
        assert_eq!(s["rune"]["renderer"], "auto");
        assert_eq!(s["rune"]["terminalFont"], 3);
        assert_eq!(s["rune"]["scrollToBottomOnSubmit"], true);
        assert_eq!(s["rune"]["pinchZoom"], true);
        assert_eq!(s["rune"]["closeToTray"], false);
        assert_eq!(s["rune"]["keepServiceRunning"], true);
        assert_eq!(s["rune"]["developer"]["rewind"], false);
        assert_eq!(s["rune"]["terminal"]["optionAsMeta"], false);
        assert_eq!(s["permissions"]["autoApprove"], true);
        assert_eq!(s["workspaces"]["startIn"], "project");
        assert_eq!(s["workspaces"]["worktree"], "default");
        assert_eq!(s["notifications"]["previews"], true);
        assert_eq!(s["sounds"]["agent"], "yup-04");
        assert_eq!(s["sounds"]["permissions"], "bip-bop-03");
        assert_eq!(s["sounds"]["questions"], "staplebops-05");
        assert_eq!(s["sounds"]["errors"], "nope-03");
        assert_eq!(s["sounds"]["errorsEnabled"], false);
        assert_eq!(s["navigation"]["mode"], "tabs");
        assert_eq!(s["navigation"]["sidebarSort"], "recent");
        assert_eq!(s["navigation"]["hideAction"], "ask");
        assert_eq!(s["language"]["locale"], "id");

        // WorkBuddy 5.12.5 config.js preference schema
        let wb = &s["workbuddy"]["preferences"];
        assert_eq!(wb["theme"], "auto");
        assert_eq!(wb["language"], "zh-CN");
        assert_eq!(wb["fontSize"], 14);
        assert_eq!(wb["fontSizeLevel"], 2);
        assert_eq!(wb["defaultModelId"], "");
        assert_eq!(wb["localTaskPermissionMode"], "default-sandbox");
        assert_eq!(wb["sandboxSafetyEnabled"], true);

        // WorkBuddy app-config keys
        let app = &s["workbuddy"]["appConfig"];
        assert_eq!(app["locale"], "id-ID");
        assert_eq!(app["disableAgentTeams"], true);
        assert_eq!(app["personalization"]["toneStyle"], "default");
        assert_eq!(app["personalization"]["customPrompt"], "");
        assert_eq!(app["browserControlEnabled"], false);
        assert_eq!(app["computerUseEnabled"], false);
        assert_eq!(app["sandboxSafetyEnabled"], true);
        assert_eq!(app["disableLocalSkillsMemory"], false);
        assert_eq!(app["prewarmPoolSize"], 1);
    }

    #[test]
    fn validates_types_ranges_and_enums() {
        assert!(validate_settings_patch(&json!({"appearance": {"fontSize": 14}})).is_ok());
        assert!(validate_settings_patch(&json!({"appearance": {"fontSize": 30}})).is_err());
        assert!(validate_settings_patch(&json!({"appearance": {"fontSize": "big"}})).is_err());
        assert!(validate_settings_patch(&json!({"appearance": {"fontSize": 11}})).is_err());
        assert!(
            validate_settings_patch(&json!({"appearance": {"tabLayout": "diagonal"}})).is_err()
        );
        assert!(validate_settings_patch(&json!({"appearance": {"tabLayout": "vertical"}})).is_ok());
        assert!(validate_settings_patch(&json!({"permissions": {"autoApprove": "yes"}})).is_err());
        assert!(validate_settings_patch(&json!({"permissions": {"autoApprove": false}})).is_ok());
        assert!(validate_settings_patch(&json!({"general": "nope"})).is_err());
        assert!(validate_settings_patch(
            &json!({"workbuddy": {"preferences": {"fontSizeLevel": 7}}})
        )
        .is_err());
        assert!(validate_settings_patch(
            &json!({"workbuddy": {"appConfig": {"personalization": {"toneStyle": "weird"}}}})
        )
        .is_err());
        assert!(validate_settings_patch(
            &json!({"workbuddy": {"appConfig": {"personalization": {"toneStyle": "friendly"}}}})
        )
        .is_ok());
        assert!(validate_settings_patch(
            &json!({"workbuddy": {"appConfig": {"prewarmPoolSize": -1}}})
        )
        .is_err());
        assert!(validate_settings_patch(&json!({"notifications": {"agent": 1}})).is_err());
        assert!(validate_settings_patch(&json!({"language": {"locale": ""}})).is_err());
        assert!(validate_settings_patch(&json!({"keybinds": []})).is_err());
        assert!(validate_settings_patch(&json!({"customUnknown": {"x": 1}})).is_ok());
        assert!(validate_settings_patch(&json!([])).is_err());
    }

    #[test]
    fn legacy_preferences_map_both_directions() {
        let mut legacy = json!({
            "auto_accept": false,
            "language": "en",
            "layout": "side",
            "show_agents": false,
            "default_model": "openai:gpt-4o-mini",
            "mode": "plan"
        });
        let mut s = default_settings();
        apply_legacy_prefs_to_settings(&legacy, &mut s);
        assert_eq!(s["permissions"]["autoApprove"], false);
        assert_eq!(s["language"]["locale"], "en");
        assert_eq!(s["workbuddy"]["appConfig"]["locale"], "en-US");
        assert_eq!(s["appearance"]["tabLayout"], "vertical");
        assert_eq!(s["navigation"]["mode"], "list");
        assert_eq!(s["general"]["showCustomAgents"], false);
        assert_eq!(
            s["workbuddy"]["preferences"]["defaultModelId"],
            "openai:gpt-4o-mini"
        );

        sync_legacy_from_settings(&s, &mut legacy);
        assert_eq!(legacy["auto_accept"], false);
        assert_eq!(legacy["language"], "en");
        assert_eq!(legacy["layout"], "side");
        assert_eq!(legacy["show_agents"], false);
        assert_eq!(legacy["default_model"], "openai:gpt-4o-mini");
        // Legacy-only keys are untouched.
        assert_eq!(legacy["mode"], "plan");
    }

    #[test]
    fn patch_keeps_mirrored_fields_consistent() {
        let mut s = default_settings();
        merge_json(
            &mut s,
            &json!({
                "language": {"locale": "en"},
                "appearance": {"fontSize": 16},
                "workbuddy": {"preferences": {"sandboxSafetyEnabled": false}}
            }),
        );
        normalize_settings(&mut s);
        assert_eq!(s["workbuddy"]["appConfig"]["locale"], "en-US");
        assert_eq!(s["workbuddy"]["preferences"]["fontSize"], 16);
        assert_eq!(s["workbuddy"]["appConfig"]["sandboxSafetyEnabled"], false);
        // Reverse mapping via appConfig.locale.
        merge_json(
            &mut s,
            &json!({"workbuddy": {"appConfig": {"locale": "id-ID"}}}),
        );
        set_path(
            &mut s,
            &["language", "locale"],
            json!(to_opencode_locale("id-ID")),
        );
        assert_eq!(s["language"]["locale"], "id");
        assert_eq!(to_workbuddy_locale("en"), "en-US");
        assert_eq!(to_opencode_locale("en-US"), "en");
    }
}
