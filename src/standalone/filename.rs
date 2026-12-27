/// Obim uses toLocaleLowerCase for filenames. Only these languages have
/// special lowercase rules. Keep the common case free of per-file FFI.
pub(super) fn filename_lowercase(text: &str) -> String {
    #[cfg(target_os = "macos")]
    {
        use objc2::rc::Retained;
        use objc2_foundation::NSLocale;
        use std::sync::LazyLock;
        static LOCALE: LazyLock<Option<Retained<NSLocale>>> = LazyLock::new(|| {
            let locale = NSLocale::currentLocale();
            matches!(
                locale.languageCode().to_string().as_str(),
                "az" | "tr" | "lt"
            )
            .then_some(locale)
        });
        if let Some(locale) = LOCALE.as_ref() {
            return localized(text, locale);
        }
    }
    text.to_lowercase()
}

#[cfg(target_os = "macos")]
fn localized(text: &str, locale: &objc2_foundation::NSLocale) -> String {
    if text.contains(['I', 'İ', 'J', 'Į', 'Ì', 'Í', 'Ĩ']) {
        objc2_foundation::NSString::from_str(text)
            .lowercaseStringWithLocale(Some(locale))
            .to_string()
    } else {
        text.to_lowercase()
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::localized;
    use obim_native_editor::ui::search::ranges_with;

    #[test]
    fn localized_filename_matches_keep_original_byte_offsets() {
        use objc2_foundation::{NSLocale, NSString};
        let locale = |id| NSLocale::localeWithLocaleIdentifier(&NSString::from_str(id));
        for id in ["tr_TR", "az_AZ"] {
            let language = locale(id);
            let lower = |s: &str| localized(s, &language);
            assert_eq!(lower("Iİ I\u{307}"), "ıi i");
            assert_eq!(
                ranges_with("I\u{307}zmir", "iz", lower).as_slice(),
                std::slice::from_ref(&(0..4))
            );
            assert_eq!(
                ranges_with("I\u{307}zmir", "mir", lower).as_slice(),
                std::slice::from_ref(&(4..7))
            );
        }
        let lt = locale("lt_LT");
        assert_eq!(localized("I\u{301}", &lt), "i\u{307}\u{301}");
        assert_eq!(
            ranges_with("I\u{301}sky", "sky", |s| localized(s, &lt)).as_slice(),
            std::slice::from_ref(&(3..6))
        );
    }
}
