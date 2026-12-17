use std::str::FromStr;

use anyhow::{anyhow, Result};
use tauri::{AppHandle, Runtime};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut};

use crate::models::Hotkeys;

pub fn canonicalize(hotkeys: &Hotkeys) -> Result<Hotkeys> {
    let save = canonical(&hotkeys.save)?;
    let mut save_again = canonical(&hotkeys.save_again)?;
    if save.eq_ignore_ascii_case(&save_again) {
        save_again = canonical(if save.eq_ignore_ascii_case("alt+KeyA") {
            "alt+KeyD"
        } else {
            "alt+KeyA"
        })?;
    }
    let seconds = clip_length(hotkeys.seconds)?;
    let again_seconds = clip_length(hotkeys.again_seconds)?;
    Ok(Hotkeys {
        save,
        seconds,
        save_again,
        again_seconds,
    })
}

fn clip_length(seconds: u32) -> Result<u32> {
    match seconds {
        15 | 30 | 60 | 120 => Ok(seconds),
        _ => Err(anyhow!("Choose 15 seconds, 30 seconds, 1 min, or 2 min")),
    }
}

fn canonical(raw: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(anyhow!("Shortcut cannot be empty"));
    }
    let shortcut = Shortcut::from_str(trimmed).map_err(|_| anyhow!("Unsupported shortcut"))?;
    let text = shortcut.into_string();
    if text.eq_ignore_ascii_case("escape") || text.to_ascii_lowercase().ends_with("+escape") {
        return Err(anyhow!("Escape closes the player"));
    }
    Ok(text)
}

pub fn seconds_for(shortcut: &Shortcut, hotkeys: &Hotkeys) -> Option<u32> {
    let length = |seconds: u32| match seconds {
        30 => 30,
        60 => 60,
        120 => 120,
        _ => 15,
    };
    if let Ok(parsed) = Shortcut::from_str(&hotkeys.save) {
        if parsed.id() == shortcut.id() {
            return Some(length(hotkeys.seconds));
        }
    }
    if let Ok(parsed) = Shortcut::from_str(&hotkeys.save_again) {
        if parsed.id() == shortcut.id() {
            return Some(length(hotkeys.again_seconds));
        }
    }
    None
}

pub fn apply<R: Runtime>(app: &AppHandle<R>, hotkeys: &Hotkeys) -> Result<()> {
    let shortcuts = app.global_shortcut();
    shortcuts
        .unregister_all()
        .map_err(|err| anyhow!(err.to_string()))?;
    shortcuts
        .register(hotkeys.save.as_str())
        .map_err(|err| anyhow!(err.to_string()))?;
    shortcuts
        .register(hotkeys.save_again.as_str())
        .map_err(|err| anyhow!(err.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_form_sorts_modifiers() {
        let hotkeys = canonicalize(&Hotkeys {
            save: "ctrl+shift+F8".into(),
            seconds: 60,
            save_again: "alt+KeyD".into(),
            again_seconds: 15,
        })
        .unwrap();
        assert_eq!(hotkeys.save, "shift+control+F8");
        assert_eq!(hotkeys.seconds, 60);
        assert_eq!(hotkeys.again_seconds, 15);
    }

    #[test]
    fn rejects_escape_and_unknown_length() {
        assert!(canonical("Escape").is_err());
        assert!(canonical("ctrl+Escape").is_err());
        assert!(canonicalize(&Hotkeys {
            save: "F8".into(),
            seconds: 45,
            save_again: "alt+KeyD".into(),
            again_seconds: 15,
        })
        .is_err());
    }

    #[test]
    fn old_shortcut_list_becomes_the_first_key() {
        let hotkeys: Hotkeys =
            serde_json::from_str(r#"{"save15":"F8","save30":"F9","save60":"alt+KeyS"}"#).unwrap();
        assert_eq!(hotkeys.save, "F8");
        assert_eq!(hotkeys.seconds, 15);
        let stored = serde_json::to_value(&hotkeys).unwrap();
        assert_eq!(stored["save"], "F8");
        assert_eq!(stored["seconds"], 15);
        assert_eq!(stored["againSeconds"], 60);
        assert!(stored.get("save60").is_none());
    }
}
