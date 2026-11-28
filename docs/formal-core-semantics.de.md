# Formale Kernaussagen und SMT-Fragment v1

## Zweck und Status

Zelyra 1.9.0 führt eine optionale SMT-LIB-2.6-Anbindung für die Erfüllbarkeit von Funktionsvorbedingungen ein. Sie ergänzt die vorhandene Verifikation, ersetzt sie nicht und läuft nur nach ausdrücklicher Angabe von `--smt-solver`.

Die Solverantwort wird nicht unabhängig zertifiziert. `SAT` und `UNSAT` tragen deshalb die Evidenzklasse `ASSUMED`; `UNKNOWN`, Timeout, Solverfehler, fehlerhafte Antwort und nicht unterstützte Syntax tragen `UNVERIFIED`. Kein SMT-Ausgang aktualisiert den Status der bestehenden Verifikation oder erzeugt `PROVEN`.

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
