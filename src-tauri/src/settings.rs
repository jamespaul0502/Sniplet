use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use parking_lot::Mutex;
use winreg::enums::{HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

pub use crate::types::{
    default_history_dir_path, default_save_dir_path, ActionHotkeyStatus, AppSettings,
    HotkeyAction, HotkeySpec, ShortcutsConfig, SnipletError, ThemeMode, UpdateSettingsResponse,
};

const MOD_ALT: u32 = 0x0001;
const MOD_CONTROL: u32 = 0x0002;
const MOD_SHIFT: u32 = 0x0004;
const MOD_WIN: u32 = 0x0008;
const MOD_NOREPEAT: u32 = 0x4000;

const DEFAULT_RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const DEFAULT_RUN_VALUE_NAME: &str = "Sniplet";

#[derive(Debug)]
pub struct SettingsStore {
    path: PathBuf,
    inner: Mutex<AppSettings>,
}

fn clamp_loaded_settings(mut s: AppSettings) -> AppSettings {
    s.jpeg_quality = s.jpeg_quality.clamp(50, 100);
    s.history_max_items = s.history_max_items.clamp(10, 200);
    s.pin_default_opacity = s.pin_default_opacity.clamp(30, 100);
    s.scroll_frame_delay_ms = s.scroll_frame_delay_ms.clamp(100, 1000);
    s.scroll_max_frames = s.scroll_max_frames.clamp(5, 100);

    if s.default_save_dir.trim().is_empty() {
        s.default_save_dir = default_save_dir_path().to_string_lossy().into_owned();
    }
    if s.history_dir.trim().is_empty() {
        s.history_dir = default_history_dir_path().to_string_lossy().into_owned();
    }
    s
}

fn normalize_shortcut_field(raw: &str) -> Result<String, SnipletError> {
    match parse_hotkey_str(raw)? {
        Some(spec) => Ok(format_hotkey_spec(&spec)),
        None => Ok(String::new()),
    }
}

fn normalize_optional_legacy_shortcut_field(raw: &str) -> String {
    match parse_hotkey_str(raw) {
        Ok(Some(spec)) => format_hotkey_spec(&spec),
        Ok(None) => String::new(),
        Err(_) => raw.trim().to_string(),
    }
}

fn normalize_settings(mut s: AppSettings) -> Result<AppSettings, SnipletError> {
    s.default_save_dir = s.default_save_dir.trim().to_string();
    s.history_dir = s.history_dir.trim().to_string();
    s.shortcuts.capture_region = normalize_shortcut_field(&s.shortcuts.capture_region)?;
    s.shortcuts.capture_fullscreen =
        normalize_optional_legacy_shortcut_field(&s.shortcuts.capture_fullscreen);
    s.shortcuts.capture_scroll =
        normalize_optional_legacy_shortcut_field(&s.shortcuts.capture_scroll);
    s.shortcuts.open_history = normalize_shortcut_field(&s.shortcuts.open_history)?;
    Ok(s)
}

impl SettingsStore {
    pub fn default_path() -> PathBuf {
        dirs::config_dir()
            .or_else(dirs::data_local_dir)
            .unwrap_or_else(std::env::temp_dir)
            .join("Sniplet")
            .join("settings.json")
    }

    /// Read-only initialization: never writes or creates directories/files when missing or corrupt.
    pub fn new(path: PathBuf) -> Result<Self, SnipletError> {
        let loaded = if path.is_file() {
            match std::fs::read(&path) {
                Ok(bytes) if !bytes.is_empty() => {
                    match serde_json::from_slice::<AppSettings>(&bytes) {
                        Ok(parsed) => clamp_loaded_settings(parsed),
                        Err(_) => AppSettings::default(),
                    }
                }
                _ => AppSettings::default(),
            }
        } else {
            AppSettings::default()
        };

        Ok(Self {
            path,
            inner: Mutex::new(loaded),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn get(&self) -> AppSettings {
        self.inner.lock().clone()
    }

    pub fn save(&self, settings: &AppSettings) -> Result<AppSettings, SnipletError> {
        validate_settings(settings)?;
        let normalized = normalize_settings(settings.clone())?;

        if let Some(parent) = self.path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }

        let json = serde_json::to_vec_pretty(&normalized)?;
        let tmp_path = self.path.with_extension("json.tmp");
        if let Err(err) = std::fs::write(&tmp_path, &json) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(SnipletError::IoError(err));
        }
        if let Err(err) = std::fs::rename(&tmp_path, &self.path) {
            let _ = std::fs::remove_file(&tmp_path);
            return Err(SnipletError::IoError(err));
        }

        *self.inner.lock() = normalized.clone();
        Ok(normalized)
    }
}

pub fn validate_settings(settings: &AppSettings) -> Result<(), SnipletError> {
    if !(50..=100).contains(&settings.jpeg_quality) {
        return Err(SnipletError::InvalidArgument(format!(
            "jpeg_quality {} must be within 50..=100",
            settings.jpeg_quality
        )));
    }
    if !(10..=200).contains(&settings.history_max_items) {
        return Err(SnipletError::InvalidArgument(format!(
            "history_max_items {} must be within 10..=200",
            settings.history_max_items
        )));
    }
    if !(30..=100).contains(&settings.pin_default_opacity) {
        return Err(SnipletError::InvalidArgument(format!(
            "pin_default_opacity {} must be within 30..=100",
            settings.pin_default_opacity
        )));
    }
    if !(100..=1000).contains(&settings.scroll_frame_delay_ms) {
        return Err(SnipletError::InvalidArgument(format!(
            "scroll_frame_delay_ms {} must be within 100..=1000",
            settings.scroll_frame_delay_ms
        )));
    }
    if !(5..=100).contains(&settings.scroll_max_frames) {
        return Err(SnipletError::InvalidArgument(format!(
            "scroll_max_frames {} must be within 5..=100",
            settings.scroll_max_frames
        )));
    }
    if settings.default_save_dir.trim().is_empty() {
        return Err(SnipletError::InvalidArgument(
            "default_save_dir cannot be empty".into(),
        ));
    }
    if settings.history_dir.trim().is_empty() {
        return Err(SnipletError::InvalidArgument(
            "history_dir cannot be empty".into(),
        ));
    }

    validate_shortcuts(&settings.shortcuts)?;
    Ok(())
}

fn is_bare_allowed_vk(vk: u32) -> bool {
    (0x70..=0x87).contains(&vk) || vk == 0x2C // F1..=F24 or PrintScreen (VK_SNAPSHOT)
}

fn parse_modifier_token(token: &str) -> Option<u32> {
    match token.to_ascii_lowercase().as_str() {
        "ctrl" | "control" => Some(MOD_CONTROL),
        "shift" => Some(MOD_SHIFT),
        "alt" => Some(MOD_ALT),
        "win" | "super" | "meta" => Some(MOD_WIN),
        _ => None,
    }
}

fn parse_key_token(token: &str) -> Option<u32> {
    if token.len() == 1 {
        let b = token.as_bytes()[0];
        if b.is_ascii_alphabetic() {
            return Some(b.to_ascii_uppercase() as u32);
        }
        if b.is_ascii_digit() {
            return Some(b as u32);
        }
        return match b {
            b'-' => Some(0xBD), // VK_OEM_MINUS
            b'=' => Some(0xBB), // VK_OEM_PLUS
            b'[' => Some(0xDB), // VK_OEM_4
            b']' => Some(0xDD), // VK_OEM_6
            b'\\' => Some(0xDC), // VK_OEM_5
            b';' => Some(0xBA), // VK_OEM_1
            b'\'' => Some(0xDE), // VK_OEM_7
            b',' => Some(0xBC), // VK_OEM_COMMA
            b'.' => Some(0xBE), // VK_OEM_PERIOD
            b'/' => Some(0xBF), // VK_OEM_2
            b'`' => Some(0xC0), // VK_OEM_3
            _ => None,
        };
    }

    let lower = token.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(num) = rest.parse::<u32>() {
            if (1..=24).contains(&num) {
                return Some(0x70 + (num - 1));
            }
        }
    }

    match lower.as_str() {
        "printscreen" | "prtsc" | "snapshot" => Some(0x2C),
        "space" => Some(0x20),
        "tab" => Some(0x09),
        "enter" | "return" => Some(0x0D),
        "escape" | "esc" => Some(0x1B),
        "insert" | "ins" => Some(0x2D),
        "delete" | "del" => Some(0x2E),
        "home" => Some(0x24),
        "end" => Some(0x23),
        "pageup" | "pgup" => Some(0x21),
        "pagedown" | "pgdn" => Some(0x22),
        "up" | "arrowup" => Some(0x26),
        "down" | "arrowdown" => Some(0x28),
        "left" | "arrowleft" => Some(0x25),
        "right" | "arrowright" => Some(0x27),
        _ => None,
    }
}

pub fn parse_hotkey_str(raw: &str) -> Result<Option<HotkeySpec>, SnipletError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }

    let parts: Vec<&str> = trimmed.split('+').map(|p| p.trim()).collect();
    if parts.iter().any(|p| p.is_empty()) {
        return Err(SnipletError::InvalidArgument(format!(
            "invalid hotkey syntax '{raw}'"
        )));
    }

    let (mod_tokens, key_token) = parts.split_at(parts.len() - 1);
    let key_tok = key_token[0];

    let mut modifiers = 0u32;
    for mtok in mod_tokens {
        let Some(mflag) = parse_modifier_token(mtok) else {
            return Err(SnipletError::InvalidArgument(format!(
                "unknown hotkey modifier '{mtok}' in '{raw}'"
            )));
        };
        if (modifiers & mflag) != 0 {
            return Err(SnipletError::InvalidArgument(format!(
                "duplicate modifier '{mtok}' in '{raw}'"
            )));
        }
        modifiers |= mflag;
    }

    if parse_modifier_token(key_tok).is_some() {
        return Err(SnipletError::InvalidArgument(format!(
            "hotkey '{raw}' cannot consist of modifiers only"
        )));
    }

    let vk = parse_key_token(key_tok).ok_or_else(|| {
        SnipletError::InvalidArgument(format!("unknown hotkey key '{key_tok}' in '{raw}'"))
    })?;

    if modifiers == 0 && !is_bare_allowed_vk(vk) {
        return Err(SnipletError::InvalidArgument(format!(
            "hotkey '{raw}' requires at least one modifier (only F1-F24 and PrintScreen may be bare)"
        )));
    }

    Ok(Some(HotkeySpec {
        modifiers: modifiers | MOD_NOREPEAT,
        vk,
    }))
}

fn format_vk_name(vk: u32) -> String {
    match vk {
        0x41..=0x5A | 0x30..=0x39 => ((vk as u8) as char).to_string(),
        0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
        0x2C => "PrintScreen".to_string(),
        0x20 => "Space".to_string(),
        0x09 => "Tab".to_string(),
        0x0D => "Enter".to_string(),
        0x1B => "Escape".to_string(),
        0x2D => "Insert".to_string(),
        0x2E => "Delete".to_string(),
        0x24 => "Home".to_string(),
        0x23 => "End".to_string(),
        0x21 => "PageUp".to_string(),
        0x22 => "PageDown".to_string(),
        0x26 => "Up".to_string(),
        0x28 => "Down".to_string(),
        0x25 => "Left".to_string(),
        0x27 => "Right".to_string(),
        0xBD => "-".to_string(),
        0xBB => "=".to_string(),
        0xDB => "[".to_string(),
        0xDD => "]".to_string(),
        0xDC => "\\".to_string(),
        0xBA => ";".to_string(),
        0xDE => "'".to_string(),
        0xBC => ",".to_string(),
        0xBE => ".".to_string(),
        0xBF => "/".to_string(),
        0xC0 => "`".to_string(),
        other => format!("VK_{other:02X}"),
    }
}

pub fn format_hotkey_spec(spec: &HotkeySpec) -> String {
    let mut parts: Vec<String> = Vec::new();
    if (spec.modifiers & MOD_CONTROL) != 0 {
        parts.push("Ctrl".to_string());
    }
    if (spec.modifiers & MOD_SHIFT) != 0 {
        parts.push("Shift".to_string());
    }
    if (spec.modifiers & MOD_ALT) != 0 {
        parts.push("Alt".to_string());
    }
    if (spec.modifiers & MOD_WIN) != 0 {
        parts.push("Win".to_string());
    }
    parts.push(format_vk_name(spec.vk));
    parts.join("+")
}

pub fn parse_shortcuts_bindings(
    shortcuts: &ShortcutsConfig,
) -> Result<HashMap<HotkeyAction, Option<HotkeySpec>>, SnipletError> {
    let active_pairs = [
        (HotkeyAction::CaptureRegion, shortcuts.capture_region.as_str()),
        (HotkeyAction::OpenHistory, shortcuts.open_history.as_str()),
    ];

    let mut map = HashMap::with_capacity(4);
    let mut seen: HashMap<(u32, u32), HotkeyAction> = HashMap::new();

    for (action, raw) in active_pairs {
        let parsed = parse_hotkey_str(raw)?;
        if let Some(spec) = parsed {
            let key = (spec.modifiers, spec.vk);
            if let Some(prev_action) = seen.get(&key) {
                return Err(SnipletError::InvalidArgument(format!(
                    "duplicate shortcut '{}' assigned to both {:?} and {:?}",
                    format_hotkey_spec(&spec),
                    prev_action,
                    action
                )));
            }
            seen.insert(key, action);
        }
        map.insert(action, parsed);
    }

    // Legacy fullscreen/scroll shortcuts are intentionally unbound so Sniplet only claims
    // the 2 active global hotkeys (capture_region & open_history).
    map.insert(HotkeyAction::CaptureFullscreen, None);
    map.insert(HotkeyAction::CaptureScroll, None);

    Ok(map)
}

pub fn validate_shortcuts(shortcuts: &ShortcutsConfig) -> Result<(), SnipletError> {
    let _ = parse_shortcuts_bindings(shortcuts)?;
    Ok(())
}

#[derive(Debug, Clone)]
pub struct StartupManager {
    subkey: String,
    value_name: String,
}

impl Default for StartupManager {
    fn default() -> Self {
        Self {
            subkey: DEFAULT_RUN_SUBKEY.to_string(),
            value_name: DEFAULT_RUN_VALUE_NAME.to_string(),
        }
    }
}

impl StartupManager {
    pub fn with_subkey(subkey: impl Into<String>) -> Self {
        Self {
            subkey: subkey.into(),
            value_name: DEFAULT_RUN_VALUE_NAME.to_string(),
        }
    }

    pub fn read_value(&self) -> Result<Option<String>, SnipletError> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        let key = match hkcu.open_subkey_with_flags(&self.subkey, KEY_READ) {
            Ok(k) => k,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(SnipletError::IoError(e)),
        };

        match key.get_value::<String, _>(&self.value_name) {
            Ok(v) => Ok(Some(v)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(SnipletError::IoError(e)),
        }
    }

    pub fn is_enabled(&self) -> Result<bool, SnipletError> {
        Ok(self.read_value()?.is_some())
    }

    pub fn set_enabled(&self, enabled: bool) -> Result<(), SnipletError> {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if enabled {
            let (key, _) = hkcu.create_subkey(&self.subkey)?;
            let exe = std::env::current_exe()?;
            let command = format!("\"{}\"", exe.display());
            key.set_value(&self.value_name, &command)?;
        } else {
            match hkcu.open_subkey_with_flags(&self.subkey, KEY_SET_VALUE) {
                Ok(key) => match key.delete_value(&self.value_name) {
                    Ok(()) => {}
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Err(e) => return Err(SnipletError::IoError(e)),
                },
                Err(e) if e.kind() == ErrorKind::NotFound => {}
                Err(e) => return Err(SnipletError::IoError(e)),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_store_read_only_on_missing_and_fallback_on_corrupt() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("nested").join("settings.json");

        let store = SettingsStore::new(path.clone()).unwrap();
        assert!(!path.exists(), "SettingsStore::new must not create settings.json");
        assert_eq!(store.get().shortcuts.capture_region, "F1");
        assert_eq!(store.get().shortcuts.open_history, "F2");

        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, b"{invalid json").unwrap();
        let corrupt_store = SettingsStore::new(path.clone()).unwrap();
        assert_eq!(corrupt_store.get().jpeg_quality, 92);

        // Out-of-range numeric values in JSON get clamped on load
        std::fs::write(
            &path,
            r#"{"jpeg_quality": 10, "history_max_items": 999, "pin_default_opacity": 5}"#,
        )
        .unwrap();
        let clamped_store = SettingsStore::new(path).unwrap();
        let s = clamped_store.get();
        assert_eq!(s.jpeg_quality, 50);
        assert_eq!(s.history_max_items, 200);
        assert_eq!(s.pin_default_opacity, 30);
        assert_eq!(s.theme, ThemeMode::System);
    }

    #[test]
    fn settings_store_theme_mode_roundtrips_and_defaults_backward_compat() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("settings.json");

        // Legacy settings.json without `theme` field defaults to System.
        std::fs::write(&path, r#"{"jpeg_quality": 90}"#).unwrap();
        let store = SettingsStore::new(path.clone()).unwrap();
        assert_eq!(store.get().theme, ThemeMode::System);

        for mode in [ThemeMode::Light, ThemeMode::Dark, ThemeMode::System] {
            let mut next = store.get();
            next.theme = mode;
            let saved = store.save(&next).unwrap();
            assert_eq!(saved.theme, mode);
            let reloaded = SettingsStore::new(path.clone()).unwrap();
            assert_eq!(reloaded.get().theme, mode);
        }
    }

    #[test]
    fn hotkey_parser_and_validator_handle_valid_and_invalid_inputs() {
        let f1 = parse_hotkey_str("f1").unwrap().unwrap();
        assert_eq!(format_hotkey_spec(&f1), "F1");

        let combo = parse_hotkey_str("shift+control+a").unwrap().unwrap();
        assert_eq!(format_hotkey_spec(&combo), "Ctrl+Shift+A");

        let prtsc = parse_hotkey_str("PrintScreen").unwrap().unwrap();
        assert_eq!(format_hotkey_spec(&prtsc), "PrintScreen");

        assert!(parse_hotkey_str("").unwrap().is_none());
        assert!(parse_hotkey_str("Ctrl").is_err());
        assert!(parse_hotkey_str("A").is_err());
        assert!(parse_hotkey_str("Ctrl+UnknownKey").is_err());

        let mut dup = ShortcutsConfig::default();
        dup.open_history = "f1".into();
        assert!(validate_shortcuts(&dup).is_err());

        // Legacy hidden fullscreen/scroll fields do not cause conflicts with active hotkeys
        let mut legacy_same = ShortcutsConfig::default();
        legacy_same.capture_fullscreen = "f1".into();
        legacy_same.capture_scroll = "f2".into();
        let bindings = parse_shortcuts_bindings(&legacy_same).unwrap();
        assert!(bindings.get(&HotkeyAction::CaptureRegion).unwrap().is_some());
        assert!(bindings.get(&HotkeyAction::OpenHistory).unwrap().is_some());
        assert!(bindings.get(&HotkeyAction::CaptureFullscreen).unwrap().is_none());
        assert!(bindings.get(&HotkeyAction::CaptureScroll).unwrap().is_none());
    }
}
