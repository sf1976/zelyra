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
    }
}
