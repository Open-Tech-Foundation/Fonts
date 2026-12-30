# Timings

`tsr speed` on an idle machine, 2026-12-30: 0.11.0 → `208ddf1`, which has the
faster content widths and preparation of 0.12. Intel i7-8700K, Rust 1.100.1. The
load was 0.30 before and 0.86 after, most of it this program.

| ms: before → after | bytes | `new` | `min` | `max` | one line |
|---|---|---|---|---|---|
| words | 109120 | 20.59 → 18.89 | 126.17 → 29.61 | 10.09 → 0.22 | 10.40 → 10.74 |
| no breaks | 131008 | 24.24 → 23.80 | 152.83 → 39.00 | 12.98 → 0.24 | 13.06 → 13.78 |
| Hebrew | 109120 | 25.04 → 24.83 | 64.51 → 16.31 | 15.01 → 0.14 | 15.41 → 15.69 |
| both ways | 91392 | 31.08 → 18.36 | 57.53 → 13.13 | 18.60 → 18.76 | 19.08 → 19.30 |
| marks | 130945 | 20.65 → 20.52 | 3.39 → 0.13 | 3.40 → 0.12 | 3.42 → 3.59 |
| breaks | 130944 | 88.13 → 46.41 | 88.05 → 31.60 | 69.31 → 15.86 | 0.00 → 0.00 |
| boxes | 65472 | 88.65 → 35.13 | 126.30 → 38.67 | 64.04 → 58.95 | 63.27 → 59.07 |
| nested | 640 | 0.15 → 0.15 | 14.77 → 1.58 | 0.10 → 0.01 | 0.11 → 0.11 |
| varied lines | 101104 | 28.02 → 25.43 | 125.13 → 33.05 | 13.88 → 1.38 | 0.00 → 0.00 |
| varied boxes | 66818 | 43.64 → 22.33 | 111.81 → 31.92 | 26.08 → 24.07 | 26.95 → 24.86 |
| prose | 112785 | 22.02 → 21.19 | 129.86 → 32.37 | 11.00 → 0.21 | 11.40 → 11.18 |

`new` is `Paragraph::new`, `min` and `max` the content widths, and one line is
`Paragraph::line` without a limit to its width: for the texts with hard breaks,
the first of thousands. The texts are described in `src/main.rs`.
