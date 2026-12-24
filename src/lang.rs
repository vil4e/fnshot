//! Язык интерфейса: на русской Windows русский, на любой другой английский.
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use windows::Win32::Globalization::GetUserDefaultUILanguage;

static RU: AtomicBool = AtomicBool::new(true);

/// `choice` берётся из настроек: `ru`, `en` или `auto`.
pub fn init(choice: &str) {
    let system = unsafe { GetUserDefaultUILanguage() };
    RU.store(pick_ru(choice, system), Relaxed);
}

fn pick_ru(choice: &str, system: u16) -> bool {
    match choice {
        "ru" => true,
        "en" => false,
        // Младшие 10 бит кода задают язык без региона, 0x19 это русский.
        _ => system & 0x3FF == 0x19,
    }
}

pub fn is_ru() -> bool {
    RU.load(Relaxed)
}

pub fn tr(ru: &'static str, en: &'static str) -> &'static str {
    if is_ru() { ru } else { en }
}

#[cfg(test)]
mod tests {
    use super::pick_ru;

    #[test]
    fn follows_windows() {
        assert!(pick_ru("auto", 0x0419)); // русский, Россия
        assert!(pick_ru("auto", 0x0819)); // русский, Молдова
        assert!(!pick_ru("auto", 0x0409)); // английский, США
        assert!(!pick_ru("auto", 0x0809)); // английский, Британия
        assert!(!pick_ru("auto", 0x0407)); // немецкий
    }

    #[test]
    fn setting_wins() {
        assert!(!pick_ru("en", 0x0419));
        assert!(pick_ru("ru", 0x0409));
    }
}
