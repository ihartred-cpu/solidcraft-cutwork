# Working on the code

You need `cargo` with the `wasm32-unknown-unknown` target, `wasm-tools`, and `solidcraft-cli` (on your PATH or in `SOLIDCRAFT_CLI`).

```
rustup target add wasm32-unknown-unknown
python build.py        # cargo test, wasm build, dist/cutwork-<version>.zip, plugin check,
                       # and solidcraft-workshop.json set to that version
```

`cargo test` runs without SolidCraft: every module is plain Rust over the app's JSON commands.

```
src/lib.rs     entries, hardware filter, wasm guest (feature "guest")
src/section.rs cutting bodies into boards along sketch lines
src/floors.rs  cuts that run out of an edge, read from their floors
src/geom.rs    laying a panel flat: outline, holes, bores, pockets, face up
src/woodwork.rs Woodwork's names: which bodies are not boards, each part's banding and grain
src/mesh.rs    reading a body's mesh within SolidCraft's limit on what a plugin may read
src/role.rs    grain and edge banding from Woodwork's part names
src/nest.rs    nesting by boxes (MaxRects, best short side fit), grouping
src/shape.rs   true-shape nesting (no-fit polygons)
src/fold.rs    miterfolds: boards that meet at a miter as one blank with fold lines
src/post.rs    posts: the job's files around the programs, and which post writes them
src/carve.rs   V-carving: recess mouths, their middle lines, depths and flat floors
src/tooling.rs the tools every post cuts with, and the tooling file
src/setup.rs   Machine setup: the settings saved once, and what Write machine files does with them
src/gcode.rs   G-code post (tool offset paths, tabs, pockets, pecked drilling)
src/cix.rs     Biesse CIX post
src/dxf.rs     DXF post: nested sheets for another CAM program
src/camcraft.rs the run's tools as a CamCraft tool library
src/paper.rs   nest_sheets.html and labels.html
cix-export/    older stand-alone CIX exporter plugin (python build_cix.py); Write machine files replaces it.
               It shares src/cix.rs: a zip built before 0.2.1 writes the old, mirrored format
icons/         64x64 SVG icons
wit/           SolidCraft plugin interface
```

## Output fields

For scripting against the commands.

**flatten** returns one entry per panel: `name`, `definition` (the body it is a placing of: its own name unless its cabinet was pasted as an instance), `outline` (CCW polygon, long side on x), `holes` (through cut-outs), `ops` (bores, pockets, countersinks, bevels; z from the face that is up), `flipped`, `other_side_cuts`, `grain` (`"x"`, `"y"` or null), `no_turn`, `banding` (`{cabinet, part, sides x0/x1/y0/y1, notes}`) and `warnings`.

**nest** returns `count`, `sheet` (`{length, width, margin, spacing, grain: "x"}`), `sheets` (each `{index, material, thickness, used, parts}`, each part `{id, x, y, rotation, length, width, origin}`), `unplaced`, `warnings`, `true_shape_groups`, the laid-flat `panels`, and `review` (`{critical, warnings, notes, code}`). With automatic sizing, `sheet` also has `sizing` and `requested`. A laid panel from SlabLabs has `slablabs: true`, a kerfed one has `kerf` (`{count, pitch, width, depth, left, radius, angle, runs}`), a miterfold has `fold` (`{boards, folds: [{label, from, to, angle, depth}], left}`), `members` (its boards, with `turn` and `at` placing each on the piece) and `fold` ops, and a slotted panel has `slots` (`{slots: [{width, depth}], dogboned}`). `(x, y)` is the sheet corner of the part's footprint; `nest::to_sheet` maps part points onto the sheet.

**CIX conventions** (proven on the machine; change them only after a new machine test):
- `CID3 REL=5.0`, mm, `ORLST="5"`, and every macro on corner `CRN="2"`. With these the machine's X/Y is a true top view. Origin 1 / corner 1 mirrored it, which put the cut on the wrong side.
- No `GEO` block, and no TP0 or M-code at the end.
- Bores are `BG`, with `DP` the depth into the panel. A through bore goes 0.1 mm below, with `THR=NO`.
- Routing is `ROUT` with `AZ=90` and `TNM` naming the tool. Each path starts 12.7 mm above the top face (`DP=-12.7`), and each `LINE_EP`'s `ZE` is a change in depth.
- A closed path ramps down at 1:2 onto the middle of its longest side, goes round, runs on one tool width past the middle and ramps back up. An open groove ramps in and back along its first segment, and ramps out back along its last. A through rout goes 0.127 mm below the panel.
- V cuts (not yet cut on the machine) are open `ROUT`s on the line with `CRC=0`, after every hole, groove and other inside cut on the sheet and before the first outline: fold lines first, then mitred edges.
- Outlines run counter-clockwise with `CRC=2` (tool on the right), cut-outs clockwise with `CRC=2`, and pockets counter-clockwise with `CRC=1`. A pocket with a raised shape in it is instead cleared by the smallest router, never closer than its radius to what is left standing.
