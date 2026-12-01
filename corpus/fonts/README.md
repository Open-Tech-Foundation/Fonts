# Test fonts

Small fonts the unit and integration tests load, and the seeds for every fuzz
target (`scripts/fuzz.sh`). All are licensed under the SIL Open Font License
1.1 ([OFL.txt](OFL.txt)); see the repository `NOTICE`.

| File | Format | Source | SHA-256 |
|---|---|---|---|
| `NotoSansHebrew-Regular.ttf` | TrueType (`glyf`), static | Debian `fonts-noto-core` 20201225-2 | `436900d5ad77d33e4234247f3076eaecd25b92b9bea0519514f684140e3566a7` |
| `Cantarell-VF.otf` | CFF2, variable (`wght` 100–800) | Debian `fonts-cantarell` 0.303.1-4 | `2b77edbd4fef6bb2683dd25dba4c7ba285ad07d6566291623a4225af789a3aaf` |

Expected values in the tests come from fontTools on these exact files. A
collection (`.ttc`) is built from both inside the tests rather than committed.

The larger corpus (Noto families, Source Sans 3, Source Serif 4) is listed in
[`corpus/sources.tsv`](../sources.tsv) and fetched at pinned commits with
`tsr corpus:fetch`; `tsr fonttools` checks everything against fontTools
(docs/DECISIONS.md D11).
