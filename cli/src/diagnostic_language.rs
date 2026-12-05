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

const FOUR_EYES_PREFIX: &str =
    "E-BUSINESS-014: four-eyes rule violation; the authenticated user cannot approve a record they created (creator field `";
const FOUR_EYES_SUFFIX: &str = "`). Solution: use an independent approver.";

fn translate_lex(message: &str) -> Option<Cow<'_, str>> {
    match message {
        "unterminated block comment; expected a standalone `##` line" => Some(Cow::Borrowed(
            "Nicht geschlossener Blockkommentar; erwartet eine einzelne Zeile mit `##`",
        )),
        "unterminated literal" => Some(Cow::Borrowed(
            "Nicht geschlossenes Zeichenketten- oder Zeichenliteral",
        )),
        "unterminated escape" => Some(Cow::Borrowed("Unvollständige Escape-Sequenz")),
        "empty character literal" => Some(Cow::Borrowed("Leeres Zeichenliteral")),
        "character literal must contain exactly one character" => Some(Cow::Borrowed(
            "Zeichenliteral darf genau ein Zeichen enthalten",
        )),
        _ => {
            if let Some(escaped) = message
                .strip_prefix("unknown escape `\\")
                .and_then(|rest| rest.strip_suffix('`'))
            {
                return Some(Cow::Owned(format!(
                    "Unbekannte Escape-Sequenz `\\{escaped}`"
                )));
            }
            if let Some(raw) = message
                .strip_prefix("invalid float literal `")
                .and_then(|rest| rest.strip_suffix('`'))
            {
                return Some(Cow::Owned(format!("Ungültiges Gleitkommaliteral `{raw}`")));
            }
            if let Some(raw) = message
                .strip_prefix("integer literal `")
                .and_then(|rest| rest.strip_suffix("` is outside the Int range"))
            {
                return Some(Cow::Owned(format!(
                    "Ganzzahlliteral `{raw}` liegt außerhalb des zulässigen Int-Bereichs"
                )));
            }
            None
        }
    }
}

fn translate_type(message: &str) -> Option<Cow<'_, str>> {
    if let Some((expected, actual)) = message
        .strip_prefix("type mismatch: expected `")
        .and_then(|rest| rest.split_once("`, found `"))
        .and_then(|(expected, actual)| actual.strip_suffix('`').map(|a| (expected, a)))
    {
        return Some(Cow::Owned(format!(
            "Typkonflikt: erwartet `{expected}`, gefunden `{actual}`"
        )));
    }
    if let Some(name) = message
        .strip_prefix("unknown type `")
        .and_then(|rest| rest.strip_suffix('`'))
    {
        return Some(Cow::Owned(format!("unbekannter Typ `{name}`")));
    }
    if let Some((column, target)) = message
        .strip_prefix("column `")
        .and_then(|rest| rest.split_once("` references unknown table `"))
        .and_then(|(column, target)| target.strip_suffix('`').map(|t| (column, t)))
    {
        return Some(Cow::Owned(format!(
            "Spalte `{column}` verweist auf unbekannte Tabelle `{target}`"
        )));
    }
    None
}

fn translate_capability(message: &str) -> Option<Cow<'_, str>> {
    if let Some((function, rest)) = message
        .strip_prefix("function `")
        .and_then(|rest| rest.split_once("` uses "))
    {
        if let Some((operation, tail)) = rest.split_once(" but does not declare capability `") {
            if let Some((capability, add_cap)) = tail.split_once("`; add `uses ") {
                if let Some(add_cap) = add_cap.strip_suffix('`') {
                    return Some(Cow::Owned(format!(
                        "Funktion `{function}` nutzt {operation}, deklariert aber nicht die Capability `{capability}`; ergänze `uses {add_cap}`"
                    )));
                }
            }
        }
    }
    if let Some((function, rest)) = message
        .strip_prefix("function `")
        .and_then(|rest| rest.split_once("` calls `"))
    {
        if let Some((callee, tail)) = rest.split_once("`, which requires capability `") {
            if let Some((capability, declare_cap)) = tail.split_once("`; declare `uses ") {
                if let Some(declare_cap) = declare_cap.strip_suffix('`') {
                    return Some(Cow::Owned(format!(
                        "Funktion `{function}` ruft `{callee}` auf, wofür Capability `{capability}` erforderlich ist; deklariere `uses {declare_cap}`"
                    )));
                }
            }
        }
    }
    if let Some((capability, allowed)) = message
        .strip_prefix("unknown capability `")
        .and_then(|rest| rest.split_once("`; expected one of "))
    {
        return Some(Cow::Owned(format!(
            "unbekannte Capability `{capability}`; erwartet eine von {allowed}"
        )));
    }
    if let Some(capability) = message
        .strip_prefix("capability `")
        .and_then(|rest| rest.strip_suffix("` is declared more than once"))
    {
        return Some(Cow::Owned(format!(
            "Capability `{capability}` wurde mehrfach deklariert"
        )));
    }
    if let Some((capability, key)) = message
        .strip_prefix("capability `")
        .and_then(|rest| rest.split_once("` is not enabled by the project; set `"))
        .and_then(|(capability, tail)| {
            tail.strip_suffix("` to true in zelyra.toml")
                .map(|key| (capability, key))
        })
    {
        return Some(Cow::Owned(format!(
            "Capability `{capability}` ist im Projekt nicht freigegeben; setze `{key}` in zelyra.toml auf true"
        )));
    }
    None
}

fn translate_privacy(message: &str) -> Option<Cow<'_, str>> {
    if let Some(route) = message
        .strip_prefix("API route `")
        .and_then(|rest| rest.strip_suffix("` must not expose `@secret` data"))
    {
        return Some(Cow::Owned(format!(
            "API-Route `{route}` darf keine `@secret`-Daten ausgeben"
        )));
    }
    if let Some(route) = message
        .strip_prefix("public API route `")
        .and_then(|rest| {
            rest.strip_suffix("` exposes `@pii` data without `requires auth`; authenticate the route or use `redact(...)`")
        })
    {
        return Some(Cow::Owned(format!(
            "Öffentliche API-Route `{route}` gibt `@pii`-Daten ohne `requires auth` aus; authentifiziere die Route oder verwende `redact(...)`"
        )));
    }
    if let Some((page, query)) = message
        .strip_prefix("page `")
        .and_then(|rest| rest.split_once("` data query `"))
        .and_then(|(page, tail)| {
            tail.strip_suffix("` accesses `@secret` data")
                .map(|q| (page, q))
        })
    {
        return Some(Cow::Owned(format!(
            "Seite `{page}` greift in der Datenabfrage `{query}` auf `@secret`-Daten zu"
        )));
    }
    if let Some((page, query)) = message
        .strip_prefix("public page `")
        .and_then(|rest| rest.split_once("` exposes `@pii` data in `"))
        .and_then(|(page, tail)| {
            tail.strip_suffix("` without authentication or permissions")
                .map(|q| (page, q))
        })
    {
        return Some(Cow::Owned(format!(
            "Öffentliche Seite `{page}` gibt `@pii`-Daten in `{query}` ohne Authentifizierung oder Berechtigungen aus"
        )));
    }
    if let Some(view) = message.strip_prefix("tableview `").and_then(|rest| {
        rest.strip_suffix("` exposes classified data outside its permitted route scope")
    }) {
        return Some(Cow::Owned(format!(
            "Tableview `{view}` gibt klassifizierte Daten außerhalb des zulässigen Routenbereichs aus"
        )));
    }
    if let Some(sink) = message
        .strip_prefix("cannot pass `@secret` value into `")
        .and_then(|rest| rest.strip_suffix('`'))
    {
        return Some(Cow::Owned(format!(
            "Ein `@secret`-Wert darf nicht an `{sink}` übergeben werden"
        )));
    }
    if let Some(sink) = message
        .strip_prefix("cannot pass `@pii` value into `")
        .and_then(|rest| rest.strip_suffix("` without explicit `redact(...)`"))
    {
        return Some(Cow::Owned(format!(
            "Ein `@pii`-Wert darf nicht ohne explizites `redact(...)` an `{sink}` übergeben werden"
        )));
    }
    None
}

fn translate_tenant_sql(message: &str) -> Option<Cow<'_, str>> {
    if matches!(
        message,
        "only `SELECT` queries may access tenant-scoped tables in custom SQL"
            | "only read-only `SELECT` queries may access tenant-scoped tables in custom SQL"
    ) {
        return Some(Cow::Borrowed(
            "Nur lesende `SELECT`-Abfragen dürfen in eigenem SQL auf mandantengebundene Tabellen zugreifen",
        ));
    }
    if let Some((table, rest)) = message
        .strip_prefix("tenant-scoped table `")
        .and_then(|rest| rest.split_once("` (as `"))
    {
        if let Some((alias, tail)) = rest.split_once("`) is missing required conjunctive `") {
            if let Some((predicate, location)) = tail.split_once("` filter ") {
                return Some(Cow::Owned(format!(
                    "Mandantengebundene Tabelle `{table}` (als `{alias}`) benötigt den verbindlichen Filter `{predicate}` ({location})"
                )));
            }
        }
    }
    if let Some((first, second)) = message
        .strip_prefix("all tenant-scoped tables in one SQL query must bind the same tenant parameter (found `:")
        .and_then(|rest| rest.split_once("` and `:"))
        .and_then(|(first, tail)| tail.strip_suffix("`)").map(|s| (first, s)))
    {
        return Some(Cow::Owned(format!(
            "Alle mandantengebundenen Tabellen in einer SQL-Abfrage müssen denselben Mandantenparameter binden (gefunden `:{first}` und `:{second}`)"
        )));
    }
    None
}

fn translate_sql(message: &str) -> Option<Cow<'_, str>> {
    if message == "SQL query must not be empty" {
        return Some(Cow::Borrowed("SQL-Abfrage darf nicht leer sein"));
    }
    if let Some(command) = message
        .strip_prefix("unsupported SQL statement `")
        .and_then(|rest| rest.strip_suffix('`'))
    {
        return Some(Cow::Owned(format!(
            "Nicht unterstützte SQL-Anweisung `{command}`"
        )));
    }
    if let Some(cte) = message
        .strip_prefix("CTE `")
        .and_then(|rest| rest.strip_suffix("` shadows a declared table; use a distinct CTE name"))
    {
        return Some(Cow::Owned(format!(
            "CTE `{cte}` verdeckt eine deklarierte Tabelle; verwende einen eindeutigen CTE-Namen"
        )));
    }
    if let Some((table, suffix)) = message
        .strip_prefix("table `")
        .and_then(|rest| rest.split_once("` does not exist in the Zelyra schema"))
    {
        return Some(Cow::Owned(format!(
            "Tabelle `{table}` existiert nicht im Zelyra-Schema{suffix}"
        )));
    }
    if let Some((column, suffix)) = message
        .strip_prefix("column `")
        .and_then(|rest| rest.split_once("` does not exist in the referenced tables"))
    {
        return Some(Cow::Owned(format!(
            "Spalte `{column}` existiert nicht in den referenzierten Tabellen{suffix}"
        )));
    }
    None
}

pub(super) fn translate<'a>(language: ErrorLanguage, code: &str, message: &'a str) -> Cow<'a, str> {
    if language == ErrorLanguage::English {
        return Cow::Borrowed(message);
    }
    match (code, message) {
        ("E-IO-001", text) => {
            if let Some((path, error)) = text
                .strip_prefix("cannot read `")
                .and_then(|rest| rest.split_once("`: "))
            {
                Cow::Owned(format!("Datei `{path}` kann nicht gelesen werden: {error}"))
            } else {
                Cow::Borrowed(message)
            }
        }
        ("E-LEX-001", text) => translate_lex(text).unwrap_or(Cow::Borrowed(message)),
        ("E-NAME-001", text) if text.starts_with("unknown function `") && text.ends_with('`') => {
            let name = &text["unknown function `".len()..text.len() - 1];
            Cow::Owned(format!("unbekannte Funktion `{name}`"))
        }
        ("E-NAME-001", text) if text.starts_with("unknown variable `") && text.ends_with('`') => {
            let name = &text["unknown variable `".len()..text.len() - 1];
            Cow::Owned(format!("unbekannte Variable `{name}`"))
        }
        ("E-TYPE-001", text) => translate_type(text).unwrap_or(Cow::Borrowed(message)),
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
        ("E-CAP-001", text) => translate_capability(text).unwrap_or(Cow::Borrowed(message)),
        ("E-PRIVACY-001", text) => translate_privacy(text).unwrap_or(Cow::Borrowed(message)),
        ("E-TENANT-003", text) => translate_tenant_sql(text).unwrap_or(Cow::Borrowed(message)),
        ("E-SQL-004", text) => translate_sql(text).unwrap_or(Cow::Borrowed(message)),
        ("E-RUNTIME-001", "division by zero") => Cow::Borrowed("Division durch Null"),
        ("E-RUNTIME-001", text) if text.starts_with("runtime capability denied: ") => {
            let rest = &text["runtime capability denied: ".len()..];
            Cow::Owned(format!("Laufzeit-Capability verweigert: {rest}"))
        }
        ("E-RUNTIME-001", text) if text.starts_with("entry function returned Err: ") => {
            let rest = &text["entry function returned Err: ".len()..];
            Cow::Owned(format!("Einstiegsfunktion lieferte Err zurück: {rest}"))
        }
        ("E-BUSINESS-014", text) => {
            if let Some(creator_col) = text
                .strip_prefix(FOUR_EYES_PREFIX)
                .and_then(|rest| rest.strip_suffix(FOUR_EYES_SUFFIX))
            {
                Cow::Owned(format!(
                    "Vier-Augen-Regel verletzt: Eine genehmigende Person darf keinen selbst erstellten Datensatz freigeben (Erstellerfeld `{creator_col}`)."
                ))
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

/// Return a short next step only for diagnostics whose checked context makes
/// the remedy reliable. Unknown messages intentionally have no suggestion.
pub(super) fn remedy(
    language: ErrorLanguage,
    code: &str,
    message: &str,
) -> Option<Cow<'static, str>> {
    let english = language == ErrorLanguage::English;
    let text = match code {
        "E-IO-001"
            if message
                .strip_prefix("cannot read `")
                .and_then(|rest| rest.split_once("`: "))
                .is_some() =>
        {
            if english {
                "Check that the file path exists and is readable by the current user."
            } else {
                "Prüfe, ob der Dateipfad existiert und für den aktuellen Benutzer lesbar ist."
            }
        }
        "E-LEX-001" if message == "unterminated block comment; expected a standalone `##` line" => {
            if english {
                "Close the block comment with a standalone `##` line."
            } else {
                "Schließe den Blockkommentar mit einer eigenen `##`-Zeile."
            }
        }
        "E-LEX-001" if message == "unterminated literal" => {
            if english {
                "Close the literal with its matching quote before the end of the line or file."
            } else {
                "Schließe das Literal mit dem passenden Anführungszeichen vor Zeilen- oder Dateiende."
            }
        }
        "E-LEX-001" if message == "unterminated escape" => {
            if english {
                "Complete the escape sequence (for example `\\n`, `\\t`, `\\\"`, or `\\\\`)."
            } else {
                "Vervollständige die Escape-Sequenz (z. B. `\\n`, `\\t`, `\\\"` oder `\\\\`)."
            }
        }
        "E-LEX-001"
            if message
                .strip_prefix("unknown escape `\\")
                .and_then(|rest| rest.strip_suffix('`'))
                .is_some() =>
        {
            if english {
                "Use a supported escape sequence or escape the backslash as `\\\\`."
            } else {
                "Verwende eine unterstützte Escape-Sequenz oder maskiere den Backslash als `\\\\`."
            }
        }
        "E-LEX-001" if message == "empty character literal" => {
            if english {
                "Put exactly one character inside single quotes, or use `\"\"` for an empty String."
            } else {
                "Schreibe genau ein Zeichen in einfache Anführungszeichen oder verwende `\"\"` für einen leeren String."
            }
        }
        "E-LEX-001" if message == "character literal must contain exactly one character" => {
            if english {
                "Use single quotes for one character or double quotes for a String literal."
            } else {
                "Verwende einfache Anführungszeichen für ein einzelnes Zeichen oder doppelte für einen String."
            }
        }
        "E-LEX-001"
            if message
                .strip_prefix("invalid float literal `")
                .and_then(|rest| rest.strip_suffix('`'))
                .is_some() =>
        {
            if english {
                "Write a valid decimal floating-point literal with digits on both sides of `.`."
            } else {
                "Schreibe ein gültiges Dezimal-Gleitkommaliteral mit Ziffern auf beiden Seiten von `.`."
            }
        }
        "E-LEX-001"
            if message
                .strip_prefix("integer literal `")
                .and_then(|rest| rest.strip_suffix("` is outside the Int range"))
                .is_some() =>
        {
            if english {
                "Use a value within the 64-bit signed `Int` range or an explicit `Decimal`/`BigInt` representation."
            } else {
                "Verwende einen Wert innerhalb des vorzeichenbehafteten 64-Bit-`Int`-Bereichs oder eine explizite `Decimal`/`BigInt`-Darstellung."
            }
        }
        "E-NAME-001" if message.starts_with("unknown function `") && message.ends_with('`') => {
            if english {
                "Check the function name and define or import it in this project."
            } else {
                "Prüfe den Funktionsnamen und definiere oder importiere die Funktion im Projekt."
            }
        }
        "E-NAME-001" if message.starts_with("unknown variable `") && message.ends_with('`') => {
            if english {
                "Check the name and scope; declare the value or pass it as a parameter."
            } else {
                "Prüfe Namen und Gültigkeitsbereich; definiere den Wert oder übergib ihn als Parameter."
            }
        }
        "E-TYPE-001" if message.starts_with("type mismatch: expected `") => {
            if english {
                "Pass a value of the expected type, or revise the call after checking both declarations."
            } else {
                "Übergib einen Wert des erwarteten Typs oder prüfe beide Deklarationen, bevor du den Aufruf änderst."
            }
        }
        "E-TYPE-001"
            if message
                .strip_prefix("unknown type `")
                .and_then(|rest| rest.strip_suffix('`'))
                .is_some() =>
        {
            if english {
                "Check the type spelling and declare or import the type before using it."
            } else {
                "Prüfe die Schreibweise des Typs und deklariere oder importiere ihn vor der Verwendung."
            }
        }
        "E-TYPE-001"
            if message
                .strip_prefix("column `")
                .and_then(|rest| rest.split_once("` references unknown table `"))
                .and_then(|(_, target)| target.strip_suffix('`'))
                .is_some() =>
        {
            if english {
                "Declare the referenced table or correct the table name in the foreign-key reference."
            } else {
                "Deklariere die referenzierte Tabelle oder korrigiere den Tabellennamen im Fremdschlüsselverweis."
            }
        }
        "E-PARSE-001"
            if message == "expected a block after `else if`; use `else if condition { ... }`" =>
        {
            if english {
                "Add a block after the condition: `else if condition { ... }`."
            } else {
                "Füge nach der Bedingung einen Block ein: `else if Bedingung { ... }`."
            }
        }
        "E-PARSE-001" if message == "expected an expression" => {
            if english {
                "Complete this construct with an expression valid in this position."
            } else {
                "Vervollständige diesen Ausdruck mit einem Wert, der an dieser Stelle zulässig ist."
            }
        }
        "E-PARSE-001" if message == "expected identifier" => {
            if english {
                "Provide a valid identifier at this location."
            } else {
                "Gib an dieser Stelle einen gültigen Bezeichner an."
            }
        }
        "E-CAP-001"
            if message.starts_with("function `")
                && message.contains("` uses ")
                && message.contains(" but does not declare capability `") =>
        {
            if english {
                "Add the missing `uses <Capability>` clause to the function signature if this effect is intended."
            } else {
                "Ergänze die fehlende `uses <Capability>`-Klausel an der Funktionssignatur, sofern dieser Effekt beabsichtigt ist."
            }
        }
        "E-CAP-001"
            if message.starts_with("function `")
                && message.contains("` calls `")
                && message.contains("`, which requires capability `") =>
        {
            if english {
                "Declare the required capability with `uses ...` on the calling function, or remove the effectful call."
            } else {
                "Deklariere die benötigte Capability mit `uses ...` an der aufrufenden Funktion oder entferne den effektbehafteten Aufruf."
            }
        }
        "E-CAP-001" if message.starts_with("unknown capability `") => {
            if english {
                "Use one of the documented Zelyra capability names in the `uses` clause."
            } else {
                "Verwende einen der dokumentierten Zelyra-Capability-Namen in der `uses`-Klausel."
            }
        }
        "E-CAP-001"
            if message
                .strip_prefix("capability `")
                .and_then(|rest| rest.strip_suffix("` is declared more than once"))
                .is_some() =>
        {
            if english {
                "Remove the duplicate capability from the function's `uses` clause."
            } else {
                "Entferne die doppelte Capability aus der `uses`-Klausel der Funktion."
            }
        }
        "E-CAP-001"
            if message.starts_with("capability `")
                && message.ends_with("` to true in zelyra.toml") =>
        {
            if english {
                "Enable the capability explicitly under `[capabilities]` in zelyra.toml after reviewing the security impact."
            } else {
                "Gib die Capability nach Sicherheitsprüfung explizit unter `[capabilities]` in zelyra.toml frei."
            }
        }
        "E-PRIVACY-001" if message.ends_with("` must not expose `@secret` data") => {
            if english {
                "Remove `@secret` fields from the API output type and handler return value."
            } else {
                "Entferne `@secret`-Felder aus dem API-Ausgabetyp und dem Rückgabewert des Handlers."
            }
        }
        "E-PRIVACY-001"
            if message.contains("` exposes `@pii` data without `requires auth`;") =>
        {
            if english {
                "Add `requires auth` to the API route or mask personal data explicitly with `redact(...)`."
            } else {
                "Ergänze `requires auth` an der API-Route oder maskiere personenbezogene Daten explizit mit `redact(...)`."
            }
        }
        "E-PRIVACY-001" if message.ends_with("` accesses `@secret` data") => {
            if english {
                "Exclude `@secret` columns from page data queries."
            } else {
                "Schließe `@secret`-Spalten aus Datenabfragen von Seiten aus."
            }
        }
        "E-PRIVACY-001"
            if message.ends_with("` without authentication or permissions") =>
        {
            if english {
                "Protect the page with `requires auth` or explicit permissions, or remove `@pii` fields."
            } else {
                "Schütze die Seite mit `requires auth` oder expliziten Berechtigungen oder entferne `@pii`-Felder."
            }
        }
        "E-PRIVACY-001"
            if message.ends_with("` exposes classified data outside its permitted route scope") =>
        {
            if english {
                "Remove `@secret` fields or protect the tableview with `requires auth` and appropriate permissions."
            } else {
                "Entferne `@secret`-Felder oder schütze die Tableview mit `requires auth` und passenden Berechtigungen."
            }
        }
        "E-PRIVACY-001" if message.starts_with("cannot pass `@secret` value into `") => {
            if english {
                "Do not pass `@secret` values into logs, outputs, or external sinks."
            } else {
                "Übergib keine `@secret`-Werte an Logs, Ausgaben oder externe Senken."
            }
        }
        "E-PRIVACY-001"
            if message.starts_with("cannot pass `@pii` value into `")
                && message.ends_with("` without explicit `redact(...)`") =>
        {
            if english {
                "Wrap the `@pii` value in `redact(...)` or avoid sending it to this sink."
            } else {
                "Maskiere den `@pii`-Wert explizit mit `redact(...)` oder vermeide die Übergabe an diese Senke."
            }
        }
        "E-TENANT-003"
            if message.starts_with("tenant-scoped table `")
                && message.contains("is missing required conjunctive `") =>
        {
            if english {
                "Add the required tenant filter predicate with the verified tenant parameter to every query branch."
            } else {
                "Ergänze den erforderlichen Mandantenfilter mit dem verifizierten Mandantenparameter in jedem Abfragezweig."
            }
        }
        "E-TENANT-003"
            if matches!(
                message,
                "only `SELECT` queries may access tenant-scoped tables in custom SQL"
                    | "only read-only `SELECT` queries may access tenant-scoped tables in custom SQL"
            ) =>
        {
            if english {
                "Use a tenant-scoped `SELECT` query or a checked Zelyra write/CRUD operation."
            } else {
                "Verwende eine mandantengebundene `SELECT`-Abfrage oder eine geprüfte Zelyra-Schreib-/CRUD-Operation."
            }
        }
        "E-TENANT-003"
            if message.starts_with("all tenant-scoped tables in one SQL query must bind the same tenant parameter") =>
        {
            if english {
                "Bind every tenant-scoped table in the query to the same tenant parameter."
            } else {
                "Binde alle mandantengebundenen Tabellen in der Abfrage an denselben Mandantenparameter."
            }
        }
        "E-SQL-004" if message == "SQL query must not be empty" => {
            if english {
                "Provide a valid SQL query inside the `sql { ... }` block."
            } else {
                "Gib eine gültige SQL-Abfrage im `sql { ... }`-Block an."
            }
        }
        "E-SQL-004" if message.starts_with("unsupported SQL statement `") => {
            if english {
                "Use `SELECT`, `INSERT`, `UPDATE`, or `DELETE` in application SQL blocks."
            } else {
                "Verwende in Anwendungs-SQL-Blöcken nur `SELECT`, `INSERT`, `UPDATE` oder `DELETE`."
            }
        }
        "E-SQL-004"
            if message.starts_with("CTE `")
                && message.ends_with("` shadows a declared table; use a distinct CTE name") =>
        {
            if english {
                "Rename the CTE so it does not match any physical or declared table name."
            } else {
                "Benenne die CTE so um, dass sie keinen deklarierten Tabellennamen überdeckt."
            }
        }
        "E-SQL-004"
            if message.starts_with("table `")
                && message.contains("` does not exist in the Zelyra schema") =>
        {
            if english {
                "Check the table name against the declared `table` definitions in this project."
            } else {
                "Prüfe den Tabellennamen gegen die deklarierten `table`-Definitionen im Projekt."
            }
        }
        "E-SQL-004"
            if message.starts_with("column `")
                && message.contains("` does not exist in the referenced tables") =>
        {
            if english {
                "Check the column name against the columns declared on the referenced tables."
            } else {
                "Prüfe den Spaltennamen gegen die deklarierten Spalten der referenzierten Tabellen."
            }
        }
        "E-RUNTIME-001" if message == "division by zero" => {
            if english {
                "Ensure the divisor is non-zero before dividing, or guard it with a precondition or conditional check."
            } else {
                "Stelle vor der Division sicher, dass der Divisor ungleich Null ist, oder sichere ihn per Vorbedingung bzw. Prüfung ab."
            }
        }
        "E-RUNTIME-001" if message.starts_with("runtime capability denied: ") => {
            if english {
                "Declare the required capability on the function and grant it explicitly in zelyra.toml if intended."
            } else {
                "Deklariere die benötigte Capability an der Funktion und gib sie bei Bedarf explizit in zelyra.toml frei."
            }
        }
        "E-BUSINESS-014"
            if message
                .strip_prefix(FOUR_EYES_PREFIX)
                .and_then(|rest| rest.strip_suffix(FOUR_EYES_SUFFIX))
                .is_some() =>
        {
            if english {
                "Use an independent approver."
            } else {
                "Verwende eine unabhängige Genehmigungsinstanz."
            }
        }
        _ => return None,
    };
    Some(Cow::Borrowed(text))
}

#[cfg(test)]
mod tests {
    use super::{remedy, translate, ErrorLanguage};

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

        assert_eq!(
            remedy(
                ErrorLanguage::English,
                "E-NAME-001",
                "unknown function `pay`"
            ),
            Some("Check the function name and define or import it in this project.".into())
        );
        assert_eq!(
            remedy(ErrorLanguage::German, "E-NAME-001", "unknown variable `tenant`"),
            Some("Prüfe Namen und Gültigkeitsbereich; definiere den Wert oder übergib ihn als Parameter.".into())
        );
        assert_eq!(
            remedy(
                ErrorLanguage::German,
                "E-TYPE-001",
                "type mismatch: expected `Int`, found `String`"
            ),
            Some("Übergib einen Wert des erwarteten Typs oder prüfe beide Deklarationen, bevor du den Aufruf änderst.".into())
        );
        assert_eq!(
            remedy(
                ErrorLanguage::English,
                "E-PARSE-001",
                "expected a block after `else if`; use `else if condition { ... }`"
            ),
            Some("Add a block after the condition: `else if condition { ... }`.".into())
        );
        assert_eq!(
            remedy(ErrorLanguage::German, "E-PARSE-001", "expected an expression"),
            Some("Vervollständige diesen Ausdruck mit einem Wert, der an dieser Stelle zulässig ist.".into())
        );
        assert_eq!(
            remedy(
                ErrorLanguage::German,
                "E-PARSE-001",
                "unexpected token in pattern"
            ),
            None
        );
        assert_eq!(
            remedy(ErrorLanguage::German, "E-BUSINESS-014", "unknown context"),
            None
        );
    }

    #[test]
    fn catalog_covers_io_lex_type_capability_privacy_sql_runtime_and_four_eyes() {
        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-IO-001",
                "cannot read `main.zyl`: No such file"
            ),
            "Datei `main.zyl` kann nicht gelesen werden: No such file"
        );
        assert!(remedy(
            ErrorLanguage::German,
            "E-IO-001",
            "cannot read `main.zyl`: No such file"
        )
        .is_some());

        assert_eq!(
            translate(ErrorLanguage::German, "E-LEX-001", "unterminated literal"),
            "Nicht geschlossenes Zeichenketten- oder Zeichenliteral"
        );
        assert!(remedy(ErrorLanguage::English, "E-LEX-001", "unterminated literal").is_some());
        assert_eq!(
            remedy(
                ErrorLanguage::German,
                "E-LEX-001",
                "unexpected character `@`"
            ),
            None
        );

        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-TYPE-001",
                "unknown type `Invoice`"
            ),
            "unbekannter Typ `Invoice`"
        );
        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-TYPE-001",
                "column `orders.customer` references unknown table `customers`"
            ),
            "Spalte `orders.customer` verweist auf unbekannte Tabelle `customers`"
        );
        assert!(remedy(
            ErrorLanguage::German,
            "E-TYPE-001",
            "unknown type `Invoice`"
        )
        .is_some());

        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-CAP-001",
                "function `fetch` uses network access but does not declare capability `Network`; add `uses Network`"
            ),
            "Funktion `fetch` nutzt network access, deklariert aber nicht die Capability `Network`; ergänze `uses Network`"
        );
        assert!(remedy(
            ErrorLanguage::German,
            "E-CAP-001",
            "function `fetch` uses network access but does not declare capability `Network`; add `uses Network`"
        )
        .is_some());

        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-PRIVACY-001",
                "cannot pass `@secret` value into `print`"
            ),
            "Ein `@secret`-Wert darf nicht an `print` übergeben werden"
        );
        assert!(remedy(
            ErrorLanguage::English,
            "E-PRIVACY-001",
            "cannot pass `@secret` value into `print`"
        )
        .is_some());

        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-TENANT-003",
                "only `SELECT` queries may access tenant-scoped tables in custom SQL"
            ),
            "Nur lesende `SELECT`-Abfragen dürfen in eigenem SQL auf mandantengebundene Tabellen zugreifen"
        );
        assert!(remedy(
            ErrorLanguage::German,
            "E-TENANT-003",
            "only `SELECT` queries may access tenant-scoped tables in custom SQL"
        )
        .is_some());

        assert_eq!(
            translate(
                ErrorLanguage::German,
                "E-SQL-004",
                "column `missing_col` does not exist in the referenced tables"
            ),
            "Spalte `missing_col` existiert nicht in den referenzierten Tabellen"
        );
        assert!(remedy(
            ErrorLanguage::German,
            "E-SQL-004",
            "column `missing_col` does not exist in the referenced tables"
        )
        .is_some());

        assert_eq!(
            translate(ErrorLanguage::German, "E-RUNTIME-001", "division by zero"),
            "Division durch Null"
        );
        assert!(remedy(ErrorLanguage::German, "E-RUNTIME-001", "division by zero").is_some());
        assert_eq!(
            remedy(
                ErrorLanguage::German,
                "E-RUNTIME-001",
                "entry function returned Err: custom error"
            ),
            None
        );

        let four_eyes = "E-BUSINESS-014: four-eyes rule violation; the authenticated user cannot approve a record they created (creator field `created_by`). Solution: use an independent approver.";
        assert_eq!(
            translate(ErrorLanguage::German, "E-BUSINESS-014", four_eyes),
            "Vier-Augen-Regel verletzt: Eine genehmigende Person darf keinen selbst erstellten Datensatz freigeben (Erstellerfeld `created_by`)."
        );
        assert_eq!(
            remedy(ErrorLanguage::English, "E-BUSINESS-014", four_eyes),
            Some("Use an independent approver.".into())
        );
        assert_eq!(
            remedy(ErrorLanguage::German, "E-BUSINESS-014", four_eyes),
            Some("Verwende eine unabhängige Genehmigungsinstanz.".into())
        );
    }
}
