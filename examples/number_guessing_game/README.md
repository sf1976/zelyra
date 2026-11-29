# Zahlenratespiel / Number guessing game

Ein vollständiges Konsolenbeispiel: Zelyra wählt eine Zufallszahl, liest
beliebig viele Versuche ein, weist ungültige Zahlen zurück und gibt Hinweise.
Ausgabe erscheint direkt während des Laufs, vor dem jeweiligen Prompt.

```sh
cd examples/number_guessing_game
zelyra run main.zyl
```

Das Projekt erteilt dafür ausdrücklich die `Console`- und `Random`-Capabilities.
Zum Testen einer festen Zahl kann die Spielroutine direkt gestartet werden:

```sh
zelyra run main.zyl --entry play --entry-args '[42]'
```

## English

A complete console example: Zelyra chooses a random number, accepts any number
of guesses, rejects invalid input, and gives hints. Output is visible as the
program runs, before each prompt.

```sh
cd examples/number_guessing_game
zelyra run main.zyl
```

The project explicitly grants the `Console` and `Random` capabilities. To test
against a fixed number, run the game routine directly:

```sh
zelyra run main.zyl --entry play --entry-args '[42]'
```
