use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum ErrorLanguage {
    #[default]
    English,
    German,
}

impl ErrorLanguage {
    pub(super) fn parse(value: &str) -> Option<Self> {
        match value {
            "en" => Some(Self::English),
            "de" => Some(Self::German),
            _ => None,
        }
    }
}

pub(super) fn translate<'a>(language: ErrorLanguage, code: &str, message: &'a str) -> Cow<'a, str> {
    if language == ErrorLanguage::English {
        return Cow::Borrowed(message);
    }
    match (code, message) {
        ("E-NAME-001", text) if text.starts_with("unknown function `") && text.ends_with('`') => {
            let name = &text["unknown function `".len()..text.len() - 1];
            Cow::Owned(format!("unbekannte Funktion `{name}`"))
        }
        ("E-NAME-001", text) if text.starts_with("unknown variable `") && text.ends_with('`') => {
            let name = &text["unknown variable `".len()..text.len() - 1];
            Cow::Owned(format!("unbekannte Variable `{name}`"))
        }
        ("E-TYPE-001", text) if text.starts_with("type mismatch: expected `") => {
            let Some((expected, actual)) = text["type mismatch: expected `".len()..]
                .split_once("`, found `")
                .and_then(|(expected, actual)| {
                    actual.strip_suffix('`').map(|actual| (expected, actual))
                })
            else {
                return Cow::Borrowed(message);
            };
            Cow::Owned(format!(
                "Typkonflikt: erwartet `{expected}`, gefunden `{actual}`"
            ))
        }
        ("E-PARSE-001", "expected a block after `else if`; use `else if condition { ... }`") => {
            Cow::Borrowed(
                "Nach `else if` wird ein Block erwartet; schreibe `else if Bedingung { ... }`",
            )
        }
        ("E-PARSE-001", "expected an expression") => Cow::Borrowed("Ausdruck erwartet"),
        ("E-PARSE-001", "expected identifier") => Cow::Borrowed("Bezeichner erwartet"),
        ("E-PARSE-001", text) if text.starts_with("expected `") => {
            let Some((expected, found)) = text.split_once(", found ") else {
                return Cow::Borrowed(message);
            };
            if expected.ends_with('`') {
                Cow::Owned(format!("erwartet {}, gefunden {found}", &expected[9..]))
            } else {
                Cow::Borrowed(message)
            }
        }
        ("E-CLI-002", "`--error-language` may be specified only once") => {
            Cow::Borrowed("`--error-language` darf nur einmal angegeben werden")
        }
        ("E-CLI-002", "`--error-language` requires `en` or `de`") => {
            Cow::Borrowed("`--error-language` benötigt `en` oder `de`")
        }
        ("E-CLI-002", "unsupported error language; expected `en` or `de`") => {
            Cow::Borrowed("Nicht unterstützte Diagnosesprache; erwartet `en` oder `de`")
        }
        _ => Cow::Borrowed(message),
    }
}

#[cfg(test)]
mod tests {
    use super::{translate, ErrorLanguage};

    #[test]
    fn language_selection_is_explicit_and_codes_are_not_localized() {
        assert_eq!(ErrorLanguage::parse("en"), Some(ErrorLanguage::English));
        assert_eq!(ErrorLanguage::parse("de"), Some(ErrorLanguage::German));
        assert_eq!(ErrorLanguage::parse("fr"), None);
        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-NAME-001",
                "unknown function `pay`"
            ),
            "unbekannte Funktion `pay`"
        );
        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-NAME-001",
                "unknown variable `tenant`"
            ),
            "unbekannte Variable `tenant`"
        );
        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-TYPE-001",
                "type mismatch: expected `Int`, found `String`"
            ),
            "Typkonflikt: erwartet `Int`, gefunden `String`"
        );
        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-PARSE-001",
                "expected `{`, found Eof"
            ),
            "erwartet `{`, gefunden Eof"
        );
        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-PARSE-001",
                "expected a block after `else if`; use `else if condition { ... }`"
            ),
            "Nach `else if` wird ein Block erwartet; schreibe `else if Bedingung { ... }`"
        );
        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-TYPE-001",
                "type mismatch: expected `Int`, found `String` (after inference)"
            ),
            "type mismatch: expected `Int`, found `String` (after inference)"
        );
        assert_eq!(
            translate(
                ErrorLanguage::English,
                "E-NAME-001",
                "unknown function `pay`"
            ),
            "unknown function `pay`"
        );
        // Unknown messages stay byte-for-byte intact until an evidence-backed
        // translation is added to the catalog.
        assert_eq!(
            translate(ErrorLanguage::German, "E-TYPE-001", "type mismatch"),
            "type mismatch"
        );
        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-CLI-002",
                "`--error-language` requires `en` or `de`"
            ),
            "`--error-language` benötigt `en` oder `de`"
        );
        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-CLI-002",
                "unsupported error language; expected `en` or `de`"
            ),
            "Nicht unterstützte Diagnosesprache; erwartet `en` oder `de`"
        );
    }
}
