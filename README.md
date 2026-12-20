# larp-bench

Ein kleiner Benchmark, den [larp-more-better](https://github.com/larp-more-better/larp-more-better)
wie ein Spiel lädt. Er enthält keine Spieldaten und braucht kein Xbox-SDK.

| Szene | Inhalt |
|---|---|
| `objects` | 12.000 Zeichenaufrufe pro Bild, 512 Texturen |
| `streaming` | 6.000 Zeichenaufrufe, pro Bild wechselt bei 32 Texturen die größte Stufe |

## LARP vorbereiten

LARP lehnt unbekannte Titel ab. `larp-own-title.patch` (gegen 2f3d9c9) ergänzt
`LARP_OWN_TITLE=1` und den Export `LarpDescribeTable`:

    git apply larp-own-title.patch
    cargo build --locked --release -p larp

Der Titel legt seinen Sampler mit der Konsolenfunktion `CreateSamplerX` an. Das normale
`CreateSampler` liest LARP in 2f3d9c9 von der falschen Adresse, und das Grafikgerät fällt aus.

## Messen

    cargo build --release
    target\release\larp-bench.exe --larp larp\larp-main.exe

- `--compare <larp.exe>` misst einen zweiten Build mit.
- `--set NAME=WERT` misst eine Einstellung; mehrere Variablen mit Komma, `--set` ist wiederholbar.
- `--runs` und `--seconds` bestimmen Runden und Dauer.

Jede Messung läuft in einem eigenen Prozess, die Reihenfolge wechselt pro Runde. Laufen Compiler
oder andere LARP-Prozesse, wartet der Runner. Ergebnisse liegen in `results\`.

## Grenzen

- Der LARP-Score ist das geometrische Mittel der FPS mal 10. Er sagt nichts über die FPS in einem Spiel.
- Beide Szenen belasten vor allem die CPU. GPU-Zeit wird nicht gemessen: LARP gibt Titeln dafür CPU-Uhrzeiten.
- Zwei Builds unterscheiden sich auch ohne echten Grund um einige Prozent. Bei `--compare` deshalb
  immer auch mit abgeschalteter Optimierung messen.
- „Deutlich“ heißt nur: alle Runden in dieselbe Richtung und mehr als die Kontrolle.
