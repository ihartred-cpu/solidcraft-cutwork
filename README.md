# Layflat Nest

Two SolidCraft plugins that take the cabinets built with the Woodwork plugin through to the CNC:

| Plugin | Zip | What it adds |
|---|---|---|
| **Layflat Nest** (`layflat-nest`) | `dist/layflat-nest-0.1.0.zip` | Menu commands: **List panels**, **Lay panels flat**, **Nest panels on sheets** |
| **Layflat CIX** (`layflat-cix`) | `dist/layflat-cix-0.1.0.zip` | An exporter: **Biesse CIX** (a zip of CIX programs, operator nest sheets and part labels) |

They are two plugins because a SolidCraft plugin can only have one kind of entry: commands, importers or exporters. Both share the same Rust code. `cix-export/` is only a thin wasm wrapper around `src/cix.rs`.

Hardware (bodies named `HW ...`) and Woodwork face frame parts (`... Face frame ...`) are left out. Face frames are solid wood cut on the saw, so they are never put on a sheet.

## Build

You need `cargo` with the `wasm32-unknown-unknown` target, `wasm-tools`, and `solidcraft-cli`. The build looks for `solidcraft-cli` on your PATH, then in `SOLIDCRAFT_CLI`, then in `C:\Program Files\SolidCraft\`.

```
rustup target add wasm32-unknown-unknown
python build.py        # cargo test, wasm build, dist/layflat-nest-0.1.0.zip, solidcraft-cli plugin check
python build_cix.py    # same for dist/layflat-cix-0.1.0.zip
```

`cargo test` runs on its own without SolidCraft, because every module is plain Rust over the app's JSON commands.

Install both zips from `dist/` in SolidCraft. The CIX exporter needs nothing from the commands plugin at runtime, because it carries its own copy of the code.

## Layout

```
src/lib.rs     entries (panels, layflat, nest), hardware filter, wasm guest (feature "guest")
src/geom.rs    laying a panel's mesh flat: outline, holes, bores, pockets, face up
src/role.rs    grain and edge banding from Woodwork's part names
src/nest.rs    rectangular nesting (MaxRects, best short side fit)
src/cix.rs     Biesse CIX writer (ported from the Fabex biesse_cix.py post)
src/paper.rs   nest_sheets.html and labels.html
cix-export/    the Layflat CIX plugin (own Cargo package, depends on this crate without "guest")
icons/         64x64 SVG icons named by x-solidcraft-icon in the manifests
wit/           SolidCraft plugin interface
```

`icons/face-frame.svg` is for the face frame option in the Woodwork fork. Nothing in this repo uses it.

## Commands and inputs

All sizes are in mm unless the input says otherwise.

**List panels** (`panels`)
- `match`: only bodies whose name contains this text. Empty lists every body.

**Lay panels flat** (`layflat`)
- `match`: as above.
- `tolerance`, default 0.05: how closely curved edges and round holes are followed.
- `face_up`, default `auto`. `auto` puts the face with most of the drilling up. `ref` forces the larger face up, and `back` forces the other face up.

**Nest panels on sheets** (`nest`): the `layflat` inputs, plus:
- `sheet_length`, default 2800: the sheet's side along its grain.
- `sheet_width`, default 2070.
- `margin`, default 10: kept clear at every edge.
- `spacing`, default 12: the gap between parts. Use the router's diameter, or the kerf for a saw.
- `rotate`, default true: parts with no locked grain may turn 90°.

**Biesse CIX** export: the `nest` inputs, plus:
- `layout`, default `sheets`. `sheets` writes one CIX per nested sheet with every outline routed. `panels` writes one CIX per panel, cut to size, for the machine's own nesting.
- `router_tool`, default empty: the router's TNM name in the tool table. Empty leaves TNM out.
- `router_dia`, default 12: a groove no wider than this is cut in one pass down its middle.
- `paperwork`, default true: adds `nest_sheets.html` and `labels.html` to the zip.
- `units`, default `in`: units for the paperwork, either `in` (to 1/32) or `mm`. The CIX files are always in mm.
- `job`, default empty: the job name printed on the sheets and labels.
- `label_width`, `label_height`, default 2 × 2 in.

## Output

**layflat** returns one entry per panel with these fields:
- `outline`: a CCW polygon, long side on x, rounded to 0.001 mm.
- `holes`: through cut-outs only.
- `ops`: bores and pockets, with z measured from the face that is up.
- `flipped`: true when the back face is up.
- `other_side_cuts`: cuts on the face that is down.
- `grain`: `"x"`, `"y"` or null. Only Birch plywood and Oak have grain.
- `no_turn`.
- `banding`: `{cabinet, part, sides x0/x1/y0/y1, notes}`.
- `warnings`.

**nest** returns:
- `count`.
- `sheet`: `{length, width, margin, spacing, grain: "x"}`.
- `sheets`: one entry per sheet with `{index, material, thickness, used, parts}`. Each part has `{id, x, y, rotation 0|90, length, width, origin}`.
- `unplaced`, `warnings`, and the laid-flat `panels`.

Panels are grouped by material and thickness. The sheet's grain runs along its length. A grain-locked part keeps its grain along the sheet. A curved part nests by its bounding box. `(x, y)` is the sheet corner of the part's footprint, and `nest::to_sheet` maps part points onto the sheet.

**Biesse CIX** writes a zip that holds:
- one `.cix` per sheet, or per panel;
- `report.txt`, which lists the parts on each program, anything not nested or not written, and any unverified macros;
- `nest_sheets.html`, one Letter landscape page per sheet with the program #, layout and parts list;
- `labels.html`, one label per part.

Open the HTML files in a browser to print them.

## Notes on behaviour

- **Drawer sides:** under `auto`, when only one face has a pocket, that face goes up (the groove side). This comes with a warning, and the slide holes stay underneath. This was a guess, to revisit if the shop wants it the other way.
- **Cabinet turns:** these come from `component.list`. `model.mesh` is component-local.
- **CIX conventions:** `CID3 REL=5.0`, FCN=1 (mm), Z=0 is the top face, `DP` is a positive depth, bores are `BG`, routing is `ROUT` with `AZ=90`, and there is no TP0 or M-code at the end.

## Open items

- **CIX not run on the machine yet.** These need checking against a known-good CIX sample (for example a Cabinet Vision export): `ROUT` with its own `START_POINT`/`LINE_EP` path, `CRC` 1 = left / 2 = right, and grooves as a centreline pass.
- **Edge bores and underside cuts** are not written. They are listed in `report.txt`.
- **Stock size:** the 2800 × 2070 default is metric, but Woodwork parts are in inches. Confirm the shop's sheet size.
- **Paperwork guesses:** Letter landscape nest sheets, 2 × 2 in labels, sizes length-first (grain direction first), sheet origin lower left, and program # = CIX file name. Confirm these with the shop.
- **Woodwork settings** (sheet size, router) can't be read by an app command, so they are inputs here.
- **Nesting is rectangular only.** True-shape nesting was left out on purpose.
