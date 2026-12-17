# Third-party material

## MakeHuman assets

`assets/makehuman/base.obj` comes from the MakeHuman community repository at revision `a8bc2d54ff0ac92e78ff71431b1023eda42bf482`. The base mesh is CC0, as distinguished from program code in the [upstream notice](https://github.com/makehumancommunity/makehuman/blob/a8bc2d54ff0ac92e78ff71431b1023eda42bf482/LICENSE.md).

The asset notice is retained at [LICENSE.ASSETS.md](assets/makehuman/LICENSE.ASSETS.md), with [provenance](assets/makehuman/provenance.json). `examples/prepare_mannequin.rs` extracts the body, removes helpers, triangulates, straightens the rest forearms and normalizes to 1.75 m (`scripts/prepare-avatar.py` keeps the source-pose extraction); `mannequin.obj` and `measurements.json` are derived outputs. No MakeHuman program code is incorporated.

`assets/makehuman/macro-targets.bin` packs MakeHuman's CC0 body targets (`data/targets/macrodetails`, the bust's `female-…` targets of `breast` and `measure`, 604 files at the same revision; see [its provenance](assets/makehuman/macro-targets.provenance.json)) with the joint helpers of `base.obj`. `scripts/pack-macro-targets.py` makes it from those files; `src/avatar_maker.rs` blends them into new bodies. No MakeHuman or MPFB program code is incorporated.

`assets/avatars` holds MakeHuman's CC0 looks for those bodies: ten skins, five eye colours, two eyebrows, two eyelashes and eight hair styles, each part with its fitting (`.mhclo`) and mesh, from MakeHuman's system asset pack (`makehuman_system_assets_cc0.zip`); every one is listed as CC0 in the pack's manifest, recorded in [its provenance](assets/avatars/provenance.json). `scripts/curate-avatar-assets.py` copies them, resizing the images; `src/avatar_look.rs` fits the parts to each body as their fitting files describe. MakeHuman's material files are not used, and the underwear painted over the skins is FashionCraft's own. No MakeHuman or MPFB program code is incorporated.

## Anny

The body settings of `src/avatar_maker.rs` follow Anny, NAVER LABS Europe's human body model ([naver/anny](https://github.com/naver/anny), revision `8f35dc2df1c4062fd2fae86734f9705de50c0c2b`): how its phenotype settings weigh the targets, and its calibration. `assets/makehuman/anny-calibration.json` is Anny's `shape_calibration` (the mapping from age in years to Anny's age, and the age-conditioned distributions of height, weight, muscle and proportions for boys and girls, calibrated on WHO growth data), converted from PyTorch by `scripts/convert-anny-calibration.py`; see [its provenance](assets/makehuman/anny-calibration.provenance.json).

Anny, Copyright (C) 2025 NAVER Corporation, is licensed under the Apache License, Version 2.0, kept at [anny-LICENSE.txt](assets/makehuman/anny-LICENSE.txt). The calibration file is converted, not otherwise modified; the weighting is reimplemented in Rust here. Anny's own body data are MakeHuman's CC0 assets, as above.

`assets/makehuman/anny-rig.bin` packs MakeHuman/MPFB2's CC0 default skeleton and hand-painted skin weights (`src/anny/data/mpfb2/rigs/standard/rig.default.json` and `weights.default.json` at the same Anny revision, licensed under CC0 1.0 Universal at [anny-rig.LICENSE.md](assets/makehuman/anny-rig.LICENSE.md); see [its provenance](assets/makehuman/anny-rig.provenance.json)), pruned to Anny's 104-bone compact `"anny"` rig by `scripts/convert-anny-rig.py`. No Anny or MakeHuman program code is incorporated; the pruning and skinning rules are reimplemented independently.

## Dependencies and references

Rust dependencies are resolved by `Cargo.lock` and retain their respective upstream licenses. Except for the single adapted refinement routine noted under [Spade](#spade) below, they are not vendored here. Consult each dependency's manifest/notices when preparing a binary distribution.

## Spade

`src/garment/meshing.rs` adapts the Ruppert constrained Delaunay refinement routines (`MaterialRefinementHint`, `is_encroaching_edge`, `split_arrangement_constraint`, and `refine_arrangement_material`) from **spade** version `2.15.1` (`src/delaunay_core/refinement.rs`: `RefinementHint`, `is_encroaching_edge`, `resolve_encroachment`, `refine`), and `src/garment/legacy_refine.rs` adapts a faithful non-panicking copy of `spade` `2.15.1`'s legacy constrained Delaunay refinement and DCEL snapshot helpers (`src/delaunay_core/{dcel.rs, dcel_operations.rs, triangulation_ext.rs, refinement.rs, math.rs, handles/handle_impls.rs}`) for `triangulate_domain_legacy`, authored by Stefan Altmayer ([Stoeoef/spade](https://github.com/Stoeoef/spade)), dual-licensed under `MIT OR Apache-2.0`.

Upstream notice from `spade` `2.15.1` (`LICENSE-MIT`):

> Copyright (c) 2017 The Spade Developers
>
> Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:
>
> The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.

`.fcraft` project archives (`src/fcraft.rs`) use [zip](https://github.com/zip-rs/zip2) (MIT) as the container codec, with only its deflate codec on `flate2`, and [sha2](https://github.com/RustCrypto/hashes) (MIT OR Apache-2.0) for entry hashes.

The Assistant (`src/assistant.rs`, `src/atelier/assistant_ui.rs`) reaches model providers over HTTPS with [ureq](https://github.com/algesten/ureq) and [rustls](https://github.com/rustls/rustls), trusting Mozilla's root certificates as packaged by [webpki-roots](https://github.com/rustls/webpki-roots) (the certificate data is CDLA-Permissive-2.0). API keys are kept with [keyring](https://github.com/hwchen/keyring-rs) in the macOS keychain or the Windows credential manager.

Research and public manual references are recorded in `docs/research.md`, `docs/research-patterns.md`, `docs/ogc.md` and `docs/manual-study.md`. Citations do not imply that upstream implementations, assets or trademarks are included or licensed by this project.

## ClothCraft source

FashionCraft is built on ClothCraft by erythrofr and the ClothCraft contributors. Both are
distributed under the MIT license; see [LICENSE](LICENSE), which keeps the original copyright
notice, and [CONTRIBUTORS.md](CONTRIBUTORS.md).
The MakeHuman CC0 notice applies to the bundled assets, not the program source.

## ArtCraft look

The workspace theme in `src/atelier/workspace.rs` follows the look of ArtCraft's own apps: its
colour tokens, hairline rules, square panels and 3 px corners on controls are adapted from
[storytold/artcraft](https://github.com/storytold/artcraft) (`artcraft-native/src/theme.rs`) and
[storytold/craft-launcher](https://github.com/storytold/craft-launcher)
(`crates/ui-egui/src/theme.rs`), both licensed under Apache-2.0. Only values and rules are
adapted; no code or images from those repositories are included.

## Fonts

`assets/fonts/` holds the three typefaces ArtCraft's apps use, taken as distributed in
storytold/craft-launcher (`assets/fonts/`), each under the SIL Open Font License 1.1 with its
licence beside it: Inter (`OFL-Inter.txt`, The Inter Project Authors), Archivo
(`OFL-Archivo.txt`, The Archivo Project Authors) and Geist Mono (`OFL-GeistMono.txt`, The Geist
Project Authors). They are embedded in the studio binary unchanged.

Noto Sans SC Regular (`NotoSansSC-Regular.otf`), the simplified Chinese face behind them for the
Chinese interface, is Noto Sans CJK from [notofonts/noto-cjk](https://github.com/notofonts/noto-cjk)
(`Sans/SubsetOTF/SC`, version 2.004): Copyright 2014-2021 Adobe, under the SIL Open Font License
1.1, kept beside it as `OFL-NotoSansSC.txt`. It sits unchanged in `assets/fonts/` and is not
embedded in the binary: the studio reads it from disk at run time, and the release packages (the
macOS app bundle, the Windows portable folder and installer, the Linux tarball and AppImage)
carry it with its licence in their `assets/fonts/` folder.

## App icon

The FashionCraft icon's drawing (`assets/branding/source/vicuna-chatgpt.webp`) was generated with
ChatGPT (OpenAI) by the project's author; the icon made from it is distributed with the
repository under its MIT License. See [assets/branding/README.md](assets/branding/README.md).

## Optional Box3D research harness

`experiments/box3d` contains ClothCraft's comparison harness. It requires a
separate checkout of Box3D and does not vendor that project's source. Box3D
retains its own MIT license; keep its notice when distributing a combined
build. The pinned source and experimental limitations are recorded in
[the solver laboratory](docs/solver-lab.md).

## Parametric pattern references (GarmentSpec)

The parametric garment block constructions and drafting proportions in `src/garment_spec.rs`
and `src/garment_spec/` (`outerwear.rs`, `lower.rs`, `underwear.rs`) draw on pattern-making formulas adapted
in clean Rust from two MIT-licensed open-source projects, as planned in
[docs/garment-archetypes-blueprint.md](docs/garment-archetypes-blueprint.md):

- **FreeSewing** (`freesewing/freesewing`, MIT License, Copyright (c) 2022 Joost De Cock and
  contributors) — parametric block constructions studied for jackets/hoodies (`huey`), raglan
  sleeves (`hugo`), tailored coats (`jaeger`, `carlita`), trousers (`charlie`, `titan`),
  overalls (`opal`), corsetry (`cathrin`) and capes (`lunetius`, `walburga`); and, for
  `src/garment_spec/underwear.rs`, underwear and swimwear: boxer briefs with a front pouch,
  side-front insets and a crotch gusset (`bruce`, Joost De Cock), briefs with a crotch gusset
  (`uma`, Joost De Cock) and with a bulge option for a pouch (`umbra`, Joost De Cock and
  Jonathan Haas), and a bikini top's cups (`bee`, designed by PrudenceRabbit, coded by
  bobgeorgethe3rd). Their part structure and proportions were read in the designs' MIT source
  and re-expressed; no FreeSewing code, SVG or pattern file is included.
- **GarmentCode** (`maria-korosteleva/GarmentCode`, MIT License, Copyright (c) 2024 Maria
  Korosteleva / ETH Zürich) — modular component interface and parametric garment program
  conventions (`bodice.py`, `sleeves.py`, `bands.py`, `collars.py`, `pants.py`, `godet.py`).

No source code, pattern files or data from either project are included; the formulas were
re-expressed for FashionCraft's measurements and coordinate conventions. No upstream human body
meshes (such as SMPL) or non-MIT datasets are included in FashionCraft.
