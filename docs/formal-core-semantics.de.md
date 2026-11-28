# Zelyra 0.1: Formale Kernsemantik und SMT-Fragment v1

## Zweck und Status

Zelyra 1.9.0 führt eine optionale SMT-LIB-2.6-Anbindung für die Erfüllbarkeit von Funktionsvorbedingungen ein. Sie ergänzt die vorhandene Verifikation, ersetzt sie nicht und läuft nur nach ausdrücklicher Angabe von `--smt-solver`.

Die Solverantwort wird nicht unabhängig zertifiziert. `SAT` und `UNSAT` tragen deshalb die Evidenzklasse `ASSUMED`; `UNKNOWN`, Timeout, Solverfehler, fehlerhafte Antwort und nicht unterstützte Syntax tragen `UNVERIFIED`. Kein SMT-Ausgang aktualisiert den Status der bestehenden Verifikation oder erzeugt `PROVEN`.

Dieses Dokument legt außerdem den ausführbaren Kernvertrag des AST-Interpreters fest. Es ist eine versionierte, an Implementierung und Konformitätstests gebundene Spezifikation, aber weder ein maschinengeprüfter Äquivalenzbeweis noch eine unabhängige Sicherheitsprüfung. Eine Implementierungsänderung mit abweichendem Verhalten erfordert eine ausdrückliche Änderung des Sprachvertrags und eine Kompatibilitätsprüfung.

## Ausführbare Kernsemantik

Die Urteile `ρ ⊢ e ⇓ v` und `ρ ⊢ e ⇑ r` bedeuten, dass der Ausdruck `e` in Umgebung `ρ` den Wert `v` liefert oder mit Laufzeitfehler `r` abbricht. Der AST-Interpreter ist der Referenzauswerter dieses Vertrags (`runtime/src/expression_evaluation.rs`, `runtime/src/statement_execution.rs` und `runtime/src/function_execution.rs`). Laufzeitfehler sind von gewöhnlichen Werten `Result::Err` und `Option::None` verschieden.

### Werte und Arithmetik

- `Int` ist ein vorzeichenbehafteter 64-Bit-Wert im Bereich [−2⁶³, 2⁶³−1]; `UInt` ist ein vorzeichenloser 64-Bit-Wert im Bereich [0, 2⁶⁴−1]. Addition, Subtraktion, Multiplikation, Division, Rest und unäres Negieren von Ganzzahlen werden geprüft. Überlauf, `UInt`-Unterlauf, Division durch null und `Int::MIN / -1` erzeugen einen Laufzeitfehler; sie laufen niemals über.
- `Decimal` ist ein vorzeichenbehafteter 128-Bit-Koeffizient mit fester Skalierung 10⁹ (neun Nachkommastellen). Addition und Subtraktion werden geprüft. Multiplikation und Division verwenden bei Bedarf einen breiteren Zwischenwert und kürzen den skalierten Quotienten gegen null; Werte außerhalb des Koeffizientenbereichs und Division durch null erzeugen einen Laufzeitfehler. Beim Rest wird ein Divisor von null als Fehler behandelt.
- `Float` verwendet die binären 64-Bit-Operationen der Laufzeit. Dabei können Unendlich und NaN entstehen; anders als bei Ganzzahl- und Decimalüberlauf wandeln die binären Operatoren diese Ergebnisse nicht in Laufzeitfehler um. Programme, die endliche Werte verlangen, müssen dies ausdrücklich prüfen.
- Vergleiche erfordern kompatible Laufzeittypen. Funktionswerte können nicht verglichen werden. Unzulässige Operator-/Typ-Kombinationen erzeugen Laufzeitfehler.

### Auswertungsreihenfolge und Kontrollfluss

Die Auswertung erfolgt strikt von links nach rechts, sofern eine Regel unten keine Ausnahme festlegt. Arrayelemente werden der Reihe nach ausgewertet; bei jedem Map-Eintrag zuerst der Schlüssel, dann der Wert; Funktionsargumente vom ersten bis zum letzten; bei einem binären Operator zuerst der linke und dann der rechte Operand. Der erste Laufzeitfehler bricht den umschließenden Ausdruck ab; spätere Operanden werden nicht ausgewertet.

Boolesches `&&` und `||` werden kurzschließend ausgewertet: `false && e` liefert `false`, ohne `e` auszuwerten; `true || e` liefert `true`, ebenfalls ohne `e`. Andernfalls wird `e` ausgewertet und muss `Bool` ergeben. Unäres `!` verlangt `Bool`.

Anweisungen eines Blocks laufen in Quelltextreihenfolge und lexikalischem Gültigkeitsbereich. `if` wertet eine boolesche Bedingung aus und führt genau einen Zweig aus. Eine `while`-Schleife prüft jede deklarierte Invariante vor der Bedingung und nach jedem ausgeführten Schleifenkörper, auch wenn dieser `break` oder `continue` ausführt. Eine verletzte Invariante ist ein Laufzeitfehler; die dynamische Prüfung ist kein statischer Invariantenbeweis. `match` wertet den Prüfwert einmal aus und führt den ersten passenden Zweig aus. Ein nicht exhaustives `match`, das die Laufzeit erreicht, ist ein Fehler.

### Aufrufe, Contracts und frühe Rückgabe

Ein Aufruf prüft Parameteranzahl und Laufzeittypen der Argumente und wertet dann alle `requires`-Ausdrücke in der Parameterumgebung vor dem Funktionsrumpf aus. Eine falsche Vorbedingung ist ein Laufzeitfehler. Bei normalem Funktionsabschluss wird der Rückgabewert an `result` gebunden und jeder `ensures`-Ausdruck ausgewertet; eine falsche Nachbedingung ist ein Laufzeitfehler. Contracts sind Laufzeitprüfungen, selbst wenn der Verifizierer einen unterstützten Teil davon separat beweist.

Bei Postfix-`?` wird `Result::Ok(v)` beziehungsweise `Some(v)` zu `v` ausgewertet. `Result::Err(e)` gibt diesen Fehlerwert aus der aktuellen Funktion zurück; `None` gibt `None` zurück. Der Rückgabetyp der umschließenden Funktion muss zum `Result` oder `Option` passen. Diese Propagierung ist gewöhnlicher Funktionskontrollfluss und kein Laufzeitfehler. Ein Laufzeitfehler in einem Operanden, Contract oder Funktionsrumpf bleibt ein Fehler und wird durch `?` nicht zu `Result::Err` umgewandelt.

### Datenbank- und Capability-Effekte

Ein SQL-Ausdruck prüft zuerst SQL-Grenzen, die erforderliche Datenbank-Capability und die Mandantenbindung. In einer API-Sitzung muss eine geprüfte mandantengebundene Abfrage den verifizierten Sitzungsmandanten verwenden. Erst danach werden Abfrage und gebundene Parameter an den konfigurierten Datenbank-Hostdienst übergeben. Ein Fehler des Hosts oder der Datenbank wird zum Laufzeitfehler. Datenbank-Engine, Verbindung, Isolationseinstellungen, Netzwerk und Daten gehören zur Ausführungsumgebung; diese Spezifikation beweist deren Verhalten nicht.

Deklarierte Funktions-Capabilities werden beim Aufruf geprüft, wenn der Ausführungskontext Freigaben vorgibt. Effektbehaftete Operationen prüfen außerdem ihre jeweilige Capability, bevor sie Hostdienste aufrufen. Eine Capability ist die Erlaubnis, einen Effekt zu versuchen; sie garantiert weder Erfolg des Hostdienstes noch Transaktionalität beliebiger externer Systeme.

Ein expliziter `transaction`-Block gruppiert seine unterstützten Datenbankoperationen — einschließlich SQL und transaktionalem Outbox-Einreihen — in einer Datenbanktransaktion. In einer Entscheidungstransaktion rollt ein Laufzeitfehler oder ein zurückgegebenes `Result::Err` die Transaktion zurück; erfolgreicher Abschluss committet sie. Diese Atomarität gilt ausschließlich für Datenbankoperationen dieser Transaktion. Sie macht Konsolenausgabe, Netzwerkanfragen, Dateien oder beliebige Hosteffekte weder atomar noch exakt einmalig. Für Zustellung über Outbox/Inbox gilt der eigene Vertrag mit mindestens einmaliger Zustellung und idempotenter Verarbeitung.

### Ressourcenlimits und Konformität

Die Ausführung kann mit einem Laufzeitfehler abbrechen, wenn das konfigurierte Schritt- oder Aufruftiefenbudget aufgebraucht ist. Eine Ressourcenbegrenzung ist keine erfolgreiche Auswertung. Konformitätsnachweise liegen in den Laufzeittests für geprüfte Ganzzahlgrenzen, Contracts, Kurzschlussauswertung, `?`, Transaktions-Rollback und datenbankspezifische Interaktionen. Für alle Programme wird keine Äquivalenz zwischen AST, MIR und Bytecode behauptet; Paritätsaussagen beschränken sich auf die Tests und funktionsbezogenen Gates, die für das jeweilige Release bestanden wurden.

Die Regeln spezifizieren Laufzeitverhalten, aber weder das vollständige statische Typsystem noch Parsergrammatik, sämtliche Standardbibliotheksfunktionen, Nebenläufigkeitsmodell, Scheduler, Datenbankdialekte, Datei-/Netzwerk-Hostdienste oder Plattformverhalten. Nicht aufgeführte Bereiche liegen außerhalb dieser Semantikversion und erben keine Beweisbehauptung.

## Unterstütztes Fragment

Eine Funktion mit `requires` wird als Erfüllbarkeitsproblem für die Konjunktion ihrer Vorbedingungen übersetzt. Unterstützt sind:

- Boolesche Literale und Parameter vom Typ `Bool`.
- Ganzzahlliterale sowie Parameter vom Typ `Int` und `UInt`.
- `not`, `and`, `or`, Gleichheit und Ungleichheit.
- Ganzzahlvergleiche `<`, `<=`, `>` und `>=`.

`Int` wird auf den inklusiven Bereich von −2⁶³ bis 2⁶³−1 und `UInt` auf 0 bis 2⁶⁴−1 begrenzt. Parameter werden nach UTF-8-Bytes deterministisch in SMT-Bezeichner überführt. Nur tatsächlich referenzierte Parameter werden deklariert.

Arithmetik, Aufrufe, Felder, Indizes, Zeichenketten, Gleitkommazahlen, Option-/Record-/Arraywerte und unbekannte Variablen sind außerhalb des Fragments. Ein Ausdrucksbaum darf höchstens 256 Knoten und 64 Ebenen umfassen; die erzeugte Anfrage ist auf 64 KiB begrenzt. Abweichungen werden abgewiesen und nie vereinfacht.

## Ausführung und Vertrauen

Der CLI-Prozess startet keinen Solver ohne `--smt-solver`. Der Solver wird direkt als Prozess gestartet, nicht über eine Shell. Argumente werden einzeln mit `--smt-solver-arg` übergeben. Das Standardtimeout beträgt 1.000 ms; zulässig sind 1 bis 60.000 ms. Solverausgabe ist auf 64 KiB begrenzt und muss exakt `sat`, `unsat` oder `unknown` enthalten.

Der Bericht enthält Solver-Basisname, optional vom Betreiber angegebene Version, Timeout und die Vertrauensannahme, dass Solver und Ausführungsumgebung vertrauenswürdig sind. Die Version wird nicht automatisch verifiziert. Eine Solverantwort ist kein unabhängig geprüfter Beweis und sagt nichts darüber aus, ob der Funktionsrumpf alle Nachbedingungen erfüllt. Insbesondere bedeutet `SAT` nur, dass der Solver eine erfüllbare Menge unterstützter Vorbedingungen meldet.

Mit `--json` und konfiguriertem Solver liefert `zelyra verify` ein Objekt mit `schema_version: 1`, dem bisherigen Feld `verification` und `smt_preconditions`. Ohne `--smt-solver` bleibt die bisherige JSON-Arrayform erhalten. Jeder SMT-Eintrag enthält Funktion, Status, Evidenzklasse, Solvername/-version, Timeout und Vertrauensannahme.

## Nicht abgedeckt

Dieses Fragment spezifiziert nicht die vollständige Zelyra-Sprache. Es modelliert weder Ausdrucksüberläufe noch Seiteneffekte, Fehlerpropagierung, Kontrollfluss, Schleifen, Datenbankoperationen oder `ensures`. Auch ein erfolgreicher Solverlauf ist keine formale Korrektheitsaussage über Programmausführung. Diese Grenzen bleiben `ASSUMED` beziehungsweise `UNVERIFIED`, bis sie separat formalisiert und unabhängig geprüft sind.
