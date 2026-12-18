# Layflat Nest

SolidCraft plugins that take the cabinets built with the Woodwork plugin (or blocks cut into boards along section lines) through to the CNC. Layflat Nest is all you need now; Layflat CIX is the older exporter, kept for now:

| Plugin | Zip | What it adds |
|---|---|---|
| **Layflat Nest** (`layflat-nest`) | `dist/layflat-nest-0.2.1.zip` | Commands: **Cut body along section lines**, **List panels**, **Lay panels flat**, **Nest panels on sheets**, **Nest parts onto sheets in the model**, **Write CIX files**, under **Plugins › Layflat Nest** and in one **Layflat** dropdown on the ribbon |
| **Layflat CIX** (`layflat-cix`) | `dist/layflat-cix-0.1.0.zip` | An exporter: **Biesse CIX** (a zip of CIX programs, operator nest sheets and part labels). No longer needed: **Write CIX files** in Layflat Nest does the same into a folder |

The exporter had to be a plugin of its own because a SolidCraft plugin can only have one kind of entry: commands, importers or exporters. **Write CIX files** writes the same files as a command, so the exporter is no longer needed. Both share the same Rust code. `cix-export/` is only a thin wasm wrapper around `src/cix.rs`.

Hardware (bodies named `HW ...`) and Woodwork face frame parts (`... Face frame ...`) are left out. Face frames are solid wood cut on the saw, so they are never put on a sheet. Copies made by **Nest parts onto sheets in the model** (`NEST ...`) are left out too.

![The Layflat dropdown on the ribbon](docs/images/ribbon.png)

## What it does

1. **Lay panels flat.** Each board is laid with its long side along x. The face with most of the drilling goes up, and a mitred board's show face goes down for the V-bit. It reads bores, grooves, countersinks, cut-outs and mitred ends from the board's own shape.
2. **Nest.** Boards are grouped by material and thickness and nested on sheets, 4 x 8 ft by default. Every material is treated as grained, so parts keep their grain along the sheet.
3. **See the nest in the model.** As in PYTHA, each sheet is drawn below the model with its material written over it, and a copy of every part lies on it where it will be cut.
4. **Write CIX files.** One Biesse CIX per sheet, and a `.bwkl` worklist that loads them in order. It also writes the operator's nest sheets, part labels and a `report.txt` of everything it left out.

![A run of base cabinets nested on 4 x 8 sheets below the model](docs/images/nest-in-model.png)

### Kept safe for the machine

These were fixed after a review of a real cabinet run (December 2026):

- **Countersunk holes** are not routed out as cut-outs. The hole under the countersink goes through, and the countersink is listed in `report.txt`, since there is no countersink tool.
- **Grooves narrower than the main router** (the 1/4 in + 0.015 back dado) are cut with a smaller router in side-by-side passes. A groove narrower than every named router is left out and flagged `NOT CUT`. It is never cut wider than drawn.
- **Mitred ends** (the toe kick skin) are cut with a V-bit pass before the outlines, show face down. With no V tool named, or when the V-bit would reach a neighbouring part, the end is routed square and flagged.
- **7 mm Confirmat holes** are drilled with the 8 mm bit (`bore_map` `7=8`), since there is no 7 mm drill on the CNC.

Since 0.2.1 the CIX files have cut parts on the shop's Biesse Rover (December 2026). They are written like programs that already cut on that machine (see **CIX conventions** below). Files from 0.2.0 and earlier mirror the layout and cut outlines on the inside of the parts, so don't run them. Grooves have not been cut on the machine yet, so check the first job with dados in bSolid.

![report.txt after a run, with what was left out](docs/images/report.png)

## Build

You need `cargo` with the `wasm32-unknown-unknown` target, `wasm-tools`, and `solidcraft-cli`. The build looks for `solidcraft-cli` on your PATH, then in `SOLIDCRAFT_CLI`, then in `C:\Program Files\SolidCraft\`.

```
rustup target add wasm32-unknown-unknown
python build.py        # cargo test, wasm build, dist/layflat-nest-0.2.1.zip, solidcraft-cli plugin check
python build_cix.py    # same for dist/layflat-cix-0.1.0.zip
```

The Layflat CIX exporter shares `src/cix.rs`, so rebuild it to get the 0.2.1 CIX format. A `layflat-cix-0.1.0.zip` built before then writes the old format.

`cargo test` runs on its own without SolidCraft, because every module is plain Rust over the app's JSON commands.

Install `dist/layflat-nest-0.2.1.zip` in SolidCraft and choose its **output** folder (where Write CIX files writes) when it asks. The Layflat CIX zip is optional: it carries its own copy of the code and needs nothing from Layflat Nest.

## Layout

```
src/lib.rs     entries (section, panels, layflat, nest, cix), hardware filter, wasm guest (feature "guest")
src/section.rs section lines: cutting bodies into boards along sketch lines
src/geom.rs    laying a panel's mesh flat: outline, holes, bores, pockets, face up
src/role.rs    grain and edge banding from Woodwork's part names
src/nest.rs    nesting by boxes (MaxRects, best short side fit), grouping, the nest entry
src/shape.rs   true-shape nesting (no-fit polygons) for shaped and curved parts
src/cix.rs     Biesse CIX writer (format matched to programs that cut on the Rover)
src/paper.rs   nest_sheets.html and labels.html
cix-export/    the Layflat CIX plugin (own Cargo package, depends on this crate without "guest")
icons/         64x64 SVG icons named by x-solidcraft-icon in the manifests (build.py and build_cix.py pack them)
wit/           SolidCraft plugin interface
```

The ribbon dropdown is `runtime.ribbon_groups` in `plugin.json`. A command you pin keeps its own button. Icons must use only absolute `M L C Q A Z` paths and SolidCraft's icon colours, or the app leaves them out without a message.

`icons/face-frame.svg` is for the face frame option in the Woodwork fork. Nothing in this repo uses it.

## Commands and inputs

All sizes are in mm unless the input says otherwise.

**Cut body along section lines** (`section`, an `edit` entry)
- `sketch`, default empty: the sketch holding the section lines, by name. Empty uses the sketch being edited. Each chain of joined lines, arcs or splines cuts right through every body it is drawn over, with SolidCraft's Split Body. Construction lines are left out.
- `match`: only cut bodies whose name contains this text.
- `extend` (**Extend lines**), default false: continue each line past its ends, so a line that stops short still cuts right across. Off, a line must reach the edge or another line that has cut, since a continued end can also cut pieces it was never drawn over.

The pieces are named after the body they came from (`Worktop 1`, `Worktop 2`..., along the sketch's x then y), keep its material, and are checked to be one even thickness. They are then ordinary panels for the commands below.

**List panels** (`panels`)
- `match`: only bodies whose name contains this text. Empty lists every body.

**Lay panels flat** (`layflat`)
- `match`: as above.
- `tolerance`, default 0.05: how closely curved edges and round holes are followed.
- `face_up`, default `auto`. `auto` puts the face with most of the drilling up. `ref` forces the larger face up, and `back` forces the other face up.
- `up_faces` (**Faces up**), optional: click the face that should lie up, one per board. A picked board ignores `face_up`. A pick on an edge or a curved face is ignored with a warning. Reads each picked body's faces with `model.faces`, so picked bodies count toward the 240-command limit.

**Nest panels on sheets** (`nest`): the `layflat` inputs, plus:
- `sheet_length`, default 2438.4 (8 ft): the sheet's side along its grain. The shop's prefinished ply is 2451.1 x 1231.9, and MDF and VP-1 are 2463.8 x 1244.6.
- `sheet_width`, default 1219.2 (4 ft).
- `margin`, default 10: kept clear at every edge.
- `spacing`, default 12.7: the gap between parts. Use the router's diameter, or the kerf for a saw.
- `rotate`, default true: parts with no locked grain may turn 90°. Every material is grained now, so in practice parts keep their grain along the sheet.
- `true_shape`, default true: a group with a shaped or curved part is also nested by the parts' outlines, and the better of the two layouts is kept. Off nests every part by its box.

**Nest parts onto sheets in the model** (`nest-model`): the `nest` inputs, plus:
- `gap`, default 300: mm between the model and the first sheet, and between sheets.

It nests as **Nest panels on sheets** does, then draws the nest in the design, as PYTHA does. Each sheet is a sketch (`NEST Sheet 01`) on the XY plane below the model: the sheet's outline with its number, material, thickness and part count written over it. A copy of each part (`NEST S01 <part>`) is laid flat on its sheet where the nest put it, face up as it will be cut. The originals don't move. Lay flat and nest skip `NEST` bodies, and the command refuses to run while an earlier nest is still in the design. Delete the `NEST` bodies and sketches first. One run may send 256 app commands: each sheet takes 4 and each part 1.

**Write CIX files** (`cix`): the `nest` inputs, plus the export inputs below, and:

![The Write CIX files form with the shop's defaults](docs/images/cix-form.png)

- `zip`, default false: write one `cix.zip` instead of separate files.
- `worklist`, default `bwkl`: also write a worklist named for the job (`<job>.bwkl`, or `worklist.bwkl`) that loads every CIX in order, quantity 1 each. `bwkl` matches what S2M writes and the shop loads today. `wlist` is the Rover's own format, as in its `p_p/dstn` folder. `none` writes no worklist.
- `worklist_folder`, default `C:/WNC/home/d_xnc/P_P/`: where the CIX files are copied on the machine's PC. Each worklist item points there.

It writes straight into the plugin's **output** folder, which you choose when you install the plugin (Preferences › Plugins). When `job` is set it leads every file name: `Smith_12_Sheet01_MDF_18.cix`, `Smith_12_report.txt`. It is an `edit` entry only because SolidCraft refuses file writes from `read` entries; it changes nothing in the design.

**Biesse CIX** export (the older Layflat CIX plugin, still built by `build_cix.py`): the `nest` inputs, plus:
- `layout`, default `sheets`. `sheets` writes one CIX per nested sheet with every outline routed. `panels` writes one CIX per panel, cut to size, for the machine's own nesting.
- `router_tool`, default `1_2CS`: the main router's TNM name in the tool table. Empty leaves TNM out.
- `router_dia`, default 12.7: the main router, for outlines and grooves at least this wide.
- `groove_tools`, default `1_4DS:6.35`: smaller routers as `NAME:DIA`, comma separated. Each straight groove is cut with the largest router that is not wider than it, in passes side by side. A groove narrower than every router is left out and listed as NOT CUT. A stopped groove's passes stop half a cutter short of its ends, and its ends stay round.
- `v_tool`, default empty: the V-bit for mitred ends (the machine's is `VBIT`). Empty writes no V cuts, and mitred ends are routed square and listed.
- `v_angle`, default 90: the V-bit's included angle. A mitre at another angle is not V-cut.
- `v_extra`, default 0.3: how far the V-bit's tip goes below the board. The line moves out to match. A V cut that would reach a neighbouring part on the sheet is left out and listed.
- `bore_map`, default `7=8`: bore diameters drilled with another bit, as `MODEL=MACHINE`. The CNC has no 7 mm drill, so 7 mm Confirmat holes are drilled 8 mm.
- `paperwork`, default true: adds `nest_sheets.html` and `labels.html` to the zip.
- `units`, default `in`: units for the paperwork, either `in` (to 1/32) or `mm`. The CIX files are always in mm.
- `job`, default empty: the job name printed on the sheets and labels.
- `label_width`, `label_height`, default 2 × 2 in.

## Output

**layflat** returns one entry per panel with these fields:
- `outline`: a CCW polygon, long side on x, rounded to 0.001 mm.
- `holes`: through cut-outs only.
- `ops`: bores, pockets, countersinks and bevels, with z measured from the face that is up. A countersink has its cone's depth, and the hole under it goes through. It is listed in `report.txt`, not written. A `bevel` is a mitred end: its outline is the long face's edge line, then the short face's. `auto` lays a mitred board long (show) face down, for the V-bit.
- `flipped`: true when the back face is up.
- `other_side_cuts`: cuts on the face that is down.
- `grain`: `"x"`, `"y"` or null. Every material is grained (TM, M-020). A part with no cabinet role has its grain along its longest side.
- `no_turn`.
- `banding`: `{cabinet, part, sides x0/x1/y0/y1, notes}`.
- `warnings`.

**nest** returns:
- `count`.
- `sheet`: `{length, width, margin, spacing, grain: "x"}`.
- `sheets`: one entry per sheet with `{index, material, thickness, used, parts}`. Each part has `{id, x, y, rotation 0|90|180|270, length, width, origin}`.
- `unplaced`, `warnings`, `true_shape_groups` (how many groups kept the true-shape layout), and the laid-flat `panels`.

Panels are grouped by material and thickness. The sheet's grain runs along its length. A grain-locked part keeps its grain along the sheet. A group of plain rectangles nests by boxes. A group with a shaped or curved part is nested both by boxes and by true shape, and the layout with fewer sheets (then the longer offcut) is kept; true shape may turn a part 180° (grain kept) so an L or a triangle can tuck into another. Parts are not nested inside another part's cut-outs. `used` is the parts' own area over the sheet's. `(x, y)` is the sheet corner of the part's footprint (its box as it lies), and `nest::to_sheet` maps part points onto the sheet.

**Biesse CIX** writes a zip that holds:
- one `.cix` per sheet, or per panel;
- `report.txt`, which lists the parts on each program, and anything not nested or not written;
- `nest_sheets.html`, one Letter landscape page per sheet with the program #, layout and parts list;
- `labels.html`, one label per part.

Open the HTML files in a browser to print them.

## Notes on behaviour

- **Drawer sides:** under `auto`, when only one face has a pocket, that face goes up (the groove side). This comes with a warning, and the slide holes stay underneath. This was a guess, to revisit if the shop wants it the other way.
- **Cabinet turns:** these come from `component.list`. `model.mesh` is component-local.
- **CIX conventions** (proven on the machine; change them only after a new machine test):
  - `CID3 REL=5.0`, FCN=1 (mm), `ORLST="5"`, and every macro on corner `CRN="2"`. With these the machine's X/Y is a true top view. Origin 1 / corner 1 mirrored it, which put the cut on the wrong side.
  - No `GEO` block, and no TP0 or M-code at the end.
  - Bores are `BG`, with `DP` the depth into the panel. A through bore goes 0.1 mm below, with `THR=NO`.
  - Routing is `ROUT` with `AZ=90` and `TNM` naming the tool. Each path starts 12.7 mm above the top face (`DP=-12.7`), and each `LINE_EP`'s `ZE` is a change in depth.
  - A closed path ramps down at 1:2 onto the middle of its longest side, goes round, runs on one tool width past the middle and ramps back up. An open groove ramps in and back along its first segment, and ramps out back along its last. A through rout goes 0.127 mm below the panel.
  - Outlines run counter-clockwise with `CRC=2` (tool on the right), cut-outs clockwise with `CRC=2`, and pockets counter-clockwise with `CRC=1`.

## Open items

- **Grooves not yet cut on the machine.** Outlines and bores have cut on the Rover; the side-by-side groove passes and V cuts have only been checked in tests.
- **Open runs beside a V cut** (an outline broken by a mitred end) plunge straight to depth instead of ramping, because turning back along a compensated run would cut into the part.
- **Edge bores and underside cuts** are not written. They are listed in `report.txt`.
- **Paperwork guesses:** Letter landscape nest sheets, 2 × 2 in labels, sizes length-first (grain direction first), sheet origin lower left, and program # = CIX file name. Confirm these with the shop.
- **Woodwork settings** (sheet size, router) can't be read by an app command, so they are inputs here.
- **True-shape nesting** keeps parts at least `spacing` apart by their exact outlines (each layout is checked before it is used; a failed check falls back to boxes with a warning). Curved outlines are thinned by up to 0.25 mm for speed, and that much is added to the gap. It does not nest small parts inside another part's cut-outs yet.

## Licence

MIT, see `LICENSE`. The icons in `icons/` are original to this repository and under the same licence.
