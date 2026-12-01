# Fonts
Fonts for the OTF ecosystem: load, shape, lay out and subset fonts. Pure Rust, built for untrusted input.

| Crate | Status |
|---|---|
| [`otf-fonts-core`](crates/otf-fonts-core) | F1 in progress: load, inspect, metrics, coverage |
| `otf-fonts-shape`, `-layout`, `-subset`, `-system`, `-woff`, `otf-fonts` | Planned (F2–F6) |

- Plan: [docs/00-proposal.md](docs/00-proposal.md) · Decisions: [docs/DECISIONS.md](docs/DECISIONS.md)
- Develop with [tsr](https://tsr.opentechf.org): `tsr ci` runs what a pull request must pass;
  `tsr msrv`, `tsr deny` and `tsr fuzz` (nightly + cargo-fuzz) run as separate CI jobs.
