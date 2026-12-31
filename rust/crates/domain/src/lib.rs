//! Pure process-domain contracts, editable-document migration and defaults.
mod defaults;
mod hierarchy;
mod migration;
mod optional;
mod types;

pub use defaults::*;
pub use hierarchy::*;
pub use migration::*;
pub use optional::*;
pub use types::*;

// ECMAScript trim treats BOM as whitespace and keeps NEXT LINE (U+0085).
fn has_text(value: &str) -> bool {
    value
        .chars()
        .any(|c| c == '\u{85}' || (!c.is_whitespace() && c != '\u{feff}'))
}
