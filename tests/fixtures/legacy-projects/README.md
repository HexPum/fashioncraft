# Projects saved by earlier builds

Read-only fixtures for `tests/fcraft.rs`. They prove that projects written before the
FashionCraft identifiers (docs/fcraft.md) still open, keep their cached drape and convert on
save. Do not rewrite them: regenerating changes what they prove.

Both were made on 14 December 2026 (macOS arm64, CPU) with each build's own `cloth-fit`, built
from `git archive` of the named revision with `cargo build --locked --release
--no-default-features -j 2 --bin cloth-fit`:

```
cloth-fit --subdivisions 0 --avatar box.obj --steps 2 --threads 2 --output <folder>
```

Only `fitting-project.json` and its `fitting-project.json.assets/` folder are kept. The avatar is
a 12-triangle box written for these fixtures (0.30 × 0.50 × 0.20 m, centred at y = 1.20 m), so
the saved drape is a few steps of falling cloth, not a fit.

| Folder | Revision | Template tag it wrote | License |
|---|---|---|---|
| `fashioncraft-0.2.8` | tag `v0.2.8` of this repository | `clothcraft-template` | MIT (this repository) |
| `clothcraft-upstream` | `erythrofr/ClothCraft@6e5bab1` (22 November 2026) | the original upstream ClothCraft template tag | MIT (upstream ClothCraft) |

Each file keeps the `mesh_signature` its build computed over its own tag, which is what
`fitting::signature_matches` must still accept for loose JSON.
