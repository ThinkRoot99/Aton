// SPDX-License-Identifier: GPL-3.0-or-later
//! Limba: română dacă sistemul e în română, altfel engleză.

use std::sync::OnceLock;

pub fn ro() -> bool {
    static RO: OnceLock<bool> = OnceLock::new();
    *RO.get_or_init(|| {
        for var in ["ATON_LIMBA", "LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(v) = std::env::var(var)
                && !v.is_empty()
            {
                return v.starts_with("ro");
            }
        }
        false
    })
}

/// Textul în limba aleasă.
pub fn t(ro_text: &'static str, en_text: &'static str) -> &'static str {
    if ro() { ro_text } else { en_text }
}

/// Un text între ghilimele, după limbă: „așa” în română, "like this" în engleză.
pub fn quote(text: &str) -> String {
    if ro() { format!("„{text}”") } else { format!("\"{text}\"") }
}

/// Tastele scrise în texte: „Ctrl+” pe Linux, „⌘” pe macOS (unde scurtăturile merg cu Cmd).
pub fn keys(text: &str) -> String {
    if cfg!(target_os = "macos") { text.replace("Ctrl+", "⌘") } else { text.to_string() }
}

/// Tasta principală a scurtăturilor ținută apăsată: Ctrl pe Linux, Cmd pe macOS.
pub const fn primary(mods: gtk::gdk::ModifierType) -> bool {
    mods.contains(if cfg!(target_os = "macos") { gtk::gdk::ModifierType::META_MASK } else { gtk::gdk::ModifierType::CONTROL_MASK })
}
