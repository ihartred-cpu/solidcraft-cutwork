# Layflat Nest

A SolidCraft plugin that takes cabinet panels from the design to CNC files. It lays each board flat, nests the boards on sheets (by their boxes or by their true shape), draws the nest under the model, and writes G-code for your router, with nest sheets and part labels. A built-in Biesse CIX post writes CIX programs and a worklist for a Biesse Rover instead.

It is built around cabinets made with the [Woodwork](https://workshop.solidcraft.io/plugin/tomasdjo/woodwork) plugin, but any flat, even-thickness body works. Thick blocks such as worktops can first be cut into boards along section lines. Interlocking or stacked slices made with [SlabLabs](#slablabs-interlocking-and-stacked-slices) can be nested and cut too.

![Three Woodwork cabinets, and below them the seven sheets their boards are nested on, each part drawn where it will be cut](docs/images/cabinets-to-sheets.png)

> **Status: laying flat and nesting work on a full run of test cabinets.**
>
> **G-code:** new and not yet cut on a machine. Air-cut the first program (Z0 set well above the stock) and look at it in a G-code viewer before you cut.
>
> **Kerf bending:** new, off by default, and not yet cut or bent for real. Bend a scrap of the same board first (see [Kerf bending](#kerf-bending)).
>
> **Biesse CIX post:** has cut parts on a Biesse Rover since 0.2.1. Outlines and bores are proven on that machine; grooves, V cuts and stepped passes are not yet (see [Known limitations](#known-limitations)). Open each new kind of job in your Biesse simulation (bSuite / bSolid) first, and set the tool names to your own tool table. CIX files from 0.2.0 and earlier mirror the layout and cut outlines on the inside of the parts: don't run them.

![The Layflat dropdown on the ribbon](docs/images/ribbon.png)

## Commands

Everything is under **Plugins › Layflat Nest**, and in one **Layflat** dropdown on the ribbon.

| Command | What it does |
|---|---|
| **Section body** | Splits a body into boards along the lines of a sketch. |
| **List panels** | Lists the boards it would work with. |
| **Lay panels flat** | Lays each board flat and reads its holes, grooves, pockets and mitred ends. |
| **Nest panels on sheets** | Groups boards by material and thickness and nests them on sheets. |
| **Nest parts onto sheets in the model** | Draws each sheet below the model, with a copy of every part where it will be cut. |
| **Write machine files** | Writes one G-code program per sheet (or, with the Biesse CIX post, one CIX per sheet and a worklist), nest sheets, labels and a report. |

Some bodies are never boards for the router, so they are always left out: Woodwork's hardware (hinges and slides `HW ...`, joint fasteners `... fastener`, shelf clips `... clip`, pilaster strips `... pilaster front (684 mm)`), aluminium door bars (`... alu stile L`), glass (`... glass`), legs and casters (`... Leg 1`, `... Caster 1`), face frame parts (`... Face frame ...`, which are solid wood for the saw), their copies (`... clip (2)`), and the plugin's own nest copies (`NEST ...`). The names follow Woodwork 0.8.0 and its branches that `src/woodwork.rs` names.

A cabinet pasted with **Paste (Instance)** works like any other. Each placing's boards are parts of their own, under the names SolidCraft gives them (`Base Side L (Base:2)`), with their own grain and banding, and their labels name the cabinet `Base (Base:2)`. Section body leaves a second placing's bodies uncut and says so.

![Section body: a sculpted bench top with three section lines drawn over it (an S-curve, a straight line and an arc), and the four boards it is cut into](docs/images/section-body.png)

*Section body cuts a body along the lines of a sketch: straight lines, arcs and chains of them. Here a wave-topped bench top, made with the Curve Generator plugin, is cut into four boards.*

![A small boat model cut into twenty 18 mm layers, shown spread apart, and the twenty layers nested on one sheet beside it](docs/images/boat-slices.png)

*Section body works on any solid, not just cabinets. Draw lines across a side view and it slices the model into layers you can cut, stack and glue. Here a 360 mm boat becomes twenty 18 mm layers, all nested on one 1400 × 1000 sheet.*

## How it works

1. **Lay flat.** Each board is laid with its long side along x. By default the face with most of the drilling goes up, and a mitred board's show face goes down for the V-bit. Bores, grooves, pockets, countersinks, cut-outs and mitred ends are read from the board's own shape, and so are cuts that run out of an edge: grooves and dadoes end to end, rabbets, and the shoulders of tongues and tenons (which count in the part's size).
2. **Nest.** Boards are grouped by material and thickness. Plain rectangles are nested by their boxes. A group with a shaped or curved part is also nested by true shape, and the layout with fewer sheets is kept. Grain is kept along the sheet's length. For a beam saw, the same boards can be laid out as rip-cut patterns instead (see **Beam saw** below).
3. **See the nest.** Each sheet is drawn as a sketch below the model, labelled with its number, material and thickness, and a copy of each part lies on it, face up as it will be cut. The original bodies don't move.
4. **Write files.** One program per sheet (G-code, or CIX with a worklist that loads them in order), printable nest sheets and labels, and a `report.txt` of everything that was left out or could not be written.

![True-shape nesting: twelve tapered panels, turned 180 degrees so each pair shares a sloped edge, nine of them on one sheet](docs/images/true-shape.png)

*True-shape nesting turns shaped parts end for end so their slopes and curves tuck into each other. Grain still runs along the sheet.*

![A printed nest sheet: program number, job, material and sheet size, the layout with each part numbered, and a parts table with size, cabinet and edge banding](docs/images/nest-sheet.png)

![Six 2 × 2 in part labels, each with the part and cabinet name, size, material, grain, banding, a face-down note where it applies, and the program and sheet number](docs/images/labels.png)

*The nest sheet for the operator and a label per part, written beside the programs. Sizes print in inches or mm.*

The plugin tries to fail safe rather than cut something wrong:

- A groove narrower than the main router is cut with a smaller named router, in side-by-side passes. A groove narrower than every named router is left out as `NOT CUT`, and the review shows it before any file is written. A groove is never cut wider than drawn.
- A rabbet or shoulder narrower than the main router is cut with the router hanging over the part's edge, by no more than the part spacing.
- A cut it can't read (a groove or slot in an edge, a biscuit slot, a moulded edge), and a groove or rabbet left on the underside, is a warning in the review.
- Countersinks are not routed. The hole under one is drilled and the countersink is listed in the report.
- Mitred ends get a V-bit pass, before the outlines, only when a V tool is named and the cut would not reach a neighbouring part. Otherwise the end is routed square and listed.
- With the Biesse CIX post and a saw blade named, a straight top-face groove that runs edge to edge is sawn (a `GEO` line and a `CUT_GEO` per pass, passes side by side when it is wider than the kerf). Stopped grooves, grooves narrower than the kerf or wider than four kerfs, cuts deeper than 0.35 of the blade, and cuts whose run-out would reach a neighbouring part are routed, and the reason is listed. Not yet cut on a machine: check saw cuts in bSolid first.
- Anything it can't place or can't write is listed in `report.txt`.

## Install

Install **Layflat Nest** from the SolidCraft Workshop, or `layflat-nest-<version>.zip` from the [latest release](https://github.com/ihartred-cpu/solidcraft-layflat-nest/releases/latest). It works best with [Woodwork](https://workshop.solidcraft.io/plugin/tomasdjo/woodwork) installed too: Layflat reads grain and edge banding from Woodwork's part names, and leaves out its hardware, glass, legs and face frame parts. Woodwork isn't required. When it asks, choose an **output** folder: that is where **Write machine files** writes. You can change it later in Preferences › Plugins.

## Inputs

All sizes are in mm unless the input says otherwise. Sheet sizes default to 4 × 8 ft and tool names default to empty: set them to your own stock and your machine's tool table.

**Section body** (`section`)
- `sketch`: the sketch holding the section lines, by name. Empty uses the sketch being edited. Each chain of joined lines, arcs or splines cuts right through every body it is drawn over. Construction lines are left out.
- `match`: only cut bodies whose name contains this text.
- `extend` (**Extend lines**), default off: continue each line past its ends so a line that stops short still cuts right across.

The pieces are named after the body they came from (`Worktop 1`, `Worktop 2`, ...) and keep its material. Off by default, a line must reach the edge of a piece (or a line that has already cut it); one that stops short cuts nothing and is reported.

**List panels** (`panels`)
- `match`: only bodies whose name contains this text. Empty lists every body.

**Lay panels flat** (`layflat`)
- `match`: as above.
- `tolerance`, default 0.05: how closely curved edges and round holes are followed.
- `face_up`, default `auto`. `auto` puts the face with most of the drilling up, `ref` forces the larger face up, and `back` the other one.
- `up_faces` (**Faces up**), optional: click the face that should lie up, one per board. A picked board ignores `face_up`.

**Nest panels on sheets** (`nest`): the layflat inputs, plus
- `sheet_length`, default 2438.4 (8 ft): the sheet's side along its grain.
- `sheet_width`, default 1219.2 (4 ft).
- `margin`, default 10: kept clear at every edge.
- `spacing`, default 12.7: the gap between parts. Use your router's diameter or more: **Write machine files** refuses less.
- `rotate`, default on: parts with no locked grain may turn 90°.
- `true_shape`, default on: also nest groups with shaped parts by their outlines. Off nests every part by its box.
- `cut_by` (**Cut sheets by**), default `router`: `saw` lays the sheets out as rip-cut patterns for a beam saw instead (see **Beam saw** below), with `kerf`, `saw_levels` and `first_cut`.
- `kerf_bend` (**Kerf bent parts**), default off, on **Lay panels flat** too: lay bent parts flat with kerfs to bend them by (see **Kerf bending** below).

**Nest parts onto sheets in the model** (`nest-model`): the nest inputs, plus
- `gap`, default 300: the distance between the model and the first sheet, and between sheets.

The command refuses to run while an earlier nest is still in the design: delete the `NEST` bodies and sketches first. One run can send at most 256 app commands; each sheet takes 4 and each part 1.

**Write machine files** (`cix`): the nest inputs, plus the fields below. The form groups them into sections (Output, Parts, Sheet, Cutting, Kerf bending, Tools, Pecking and passes, G-code, Paperwork, Details); the less used ones start closed, and fields that don't apply to the chosen post or cut are hidden.

*Output*
- `post`, default `gcode`: what the files are for. `gcode` writes plain G-code for your router (see **G-code** below); `biesse-cix` writes a Biesse CIX per sheet or panel and a worklist (see **Biesse CIX post** below); `none` writes only the nest sheets, labels and report, for a shop that programs its machine some other way.
- `layout`, default `sheets`: `sheets` writes one program per nested sheet with every outline cut; `panels` writes one per panel, cut to size, for a machine that nests on its own.
- `job`, default empty: the job name. It leads every file name and is printed on the paperwork.
- `zip`, default off: write one zip instead of separate files.

*Tools*
- `router_dia`, default 12.7: the main router's diameter.
- `router_tool`, default empty: the main router's name in your machine's tool table (CIX `TNM`). Empty leaves it out.
- `groove_tools`, default empty: smaller routers for grooves, as `NAME:DIA` (for example `T6:6.35`), comma separated. A groove narrower than the main router and every named one is left out and listed as `NOT CUT`.
- `v_tool`, `v_angle` (90), `v_extra` (0.3): the V-bit for mitred ends, its included angle, and how far its tip goes below the board. Empty `v_tool` writes no V cuts.
- `saw_tool`, `saw_kerf` (4), `saw_dia` (120): a saw blade for edge-to-edge grooves (Biesse CIX post only). Empty routes every groove.
- `bore_map`, default empty: bore diameters drilled with another bit, as `MODEL=MACHINE` (for example `7=8` drills 7 mm holes with an 8 mm bit). Empty drills every hole as drawn.
- `tooling_file`, `use_tooling_file`, `save_tooling`: keep your tools in a file in the output folder (see **Tooling file** below).

*Pecking and passes*
- `pass_depth` (**Router depth per pass**), default 0: how deep each router pass goes. Deeper cuts step down in even passes. 0 leaves it to the post: G-code uses `gcode_pass_depth`, the Biesse CIX post cuts the full depth in one pass.
- `peck_depth` (**Drill peck depth**), default 0: how deep each drill peck goes before the drill comes up to clear chips. 0 leaves it to the post: G-code pecks at the pass depth (at most twice the drill), the Biesse CIX post bores in one plunge.
- `onion_skin` (**Onion skin**), default 0 (off): leave this many mm uncut at the bottom of through cuts, so a thin skin holds each part (and the waste of a cut-out) on the spoilboard while the rest of the sheet is cut. 0.3 to 0.8 mm is usual. A path with a skin gets no tabs: the skin does their job.
- `onion_skin_on` (**Onion skin on**), default `both`: `both` outlines and cut-outs, `outlines` only, or `cutouts` only.
- `onion_skin_under` (**Onion skin only on parts under (m²)**), default 0: leave the skin only on parts smaller than this (their outline's area; 0.1 m² is about 1 sq ft), the ones vacuum holds worst. Larger parts are cut through (with tabs, on G-code). 0 is every part.
- `onion_skin_cleanup` (**Cut the skin away at the end**), default off: after every part on the sheet is cut, one more pass at full depth round each skinned path, cut-outs first, cuts the skin away. Off, break the parts out and trim the skin with a flush-trim bit or a knife.
- `onion_skin_cleanup_feed` (**Cleanup pass feed (%)**), default 50: the cleanup pass's feed as a share of the cutting feed (G-code only).

A skin no thinner than the board is ignored for that part, which is cut through and listed in `report.txt`.

*Paperwork*
- `paperwork`, default on: also write `nest_sheets.html` and `labels.html`. Open them in a browser to print.
- `units`, default `in`: units for the paperwork, `in` (to 1/32) or `mm`. The programs are always in mm, unless G-code is set to inch.
- `label_width`, `label_height`, default 2 × 2 in.

### G-code

With `post` set to `gcode`, **Write machine files** writes one `.nc` program per sheet (or per panel) in plain G0/G1/G2/G3, for routers such as a Onefinity (Buildbotics or Masso controller), a Masso-driven machine or a GRBL one. It has not cut parts yet: air-cut a program first (Z0 set well above the stock) and look at it in a G-code viewer.

- X0 Y0 is the sheet's corner, X along its length; Z0 is the top of the stock, or the spoilboard with `gcode_z_zero` `bed`. Set **Sheet length** and **Sheet width** to what your machine can cut.
- The tool offset is in the path (no G41/G42): outlines run outside the parts, cut-outs and pocket walls inside. A notch, slot or groove narrower than the router is left out and listed as `NOT CUT`.
- On each sheet: holes smaller than the router are drilled first, a drill per size after `M6 Tn` (or `M0`, or not at all, with `gcode_drills`), pecked `peck_depth` at a time; then the router mills larger holes, clears grooves and pockets, cuts the cut-outs, and cuts every outline last with tabs, `pass_depth` (or `gcode_pass_depth`) a pass. With an onion skin, the outlines and cut-outs it applies to stop that far above the spoilboard instead and get no tabs; the cleanup pass, when on, comes last at its own feed.
- Set **Router diameter** to your bit and **Part spacing** to at least that. The router plunges straight down, so it must be centre cutting.
- Mitred ends (V cuts), edge bores and cuts on the underside are not written; they are listed in `report.txt`.

Its fields (all in mm, feeds in mm/min): `gcode_units` (`mm` or `inch`, for the program only), `gcode_z_zero`, `gcode_feed` (2500), `gcode_plunge_feed` (600), `gcode_rpm` (18000; 0 writes no M3), `gcode_pass_depth` (5, used when `pass_depth` is 0), `gcode_cut_below` (0.5 into the spoilboard), `gcode_safe_z` (10), `gcode_stepover` (40 % of the router), `gcode_direction` (`climb` or `conventional`), `gcode_tabs` (4 a part, fewer on small parts, up to 2 in a cut-out; 0 for none), `gcode_tab_length` (10), `gcode_tab_height` (3), `gcode_drills` (`m6`, `m0` or `skip`).

![A G-code program drawn from its moves: a sheet with five cabinet parts, each outline routed at full depth with small gaps left as tabs, 5 mm holes drilled, larger holes and two pairs of hinge cups milled, and the rapid moves between them](docs/images/gcode-toolpath.png)

*Sheet 1 of a test base cabinet for a 4 × 2.7 ft router with a 1/4 in bit, drawn from the `.nc` file's own moves: small holes drilled first, then hinge cups and larger holes milled, then every outline with four tabs.*

### Biesse CIX post

With `post` set to `biesse-cix`, **Write machine files** writes one Biesse CIX program per sheet (or per panel) for a Biesse Rover, and a worklist that loads them in order. This output has cut parts on a Rover (see **CIX conventions** under [Output fields](#output-fields)); check each new kind of job in bSuite / bSolid first.

- Set `router_tool` and every other tool name to your machine's tool table. With no router name, the `ROUT` macros carry no `TNM`.
- Bores are the Rover's own `BG` macros, routing is `ROUT`. With `pass_depth` or `peck_depth` set, the post writes the macro's own pass count (`VTR`) and lets the machine step down, rather than writing each pass itself. Stepped passes have not been cut on a machine yet: check them in bSolid.
- With an onion skin, a skinned `ROUT` goes to the board's thickness less the skin (not 0.127 below). With the cleanup on, a second `ROUT` round each skinned path, at full depth in one pass (no `VTR`), comes after every part in the file. Its feed is the tool's own. Not yet cut on a machine: check the depths in bSolid.
- With a saw blade named, straight edge-to-edge grooves are sawn (see the list above).
- `worklist`, default `bwkl`: `bwkl` writes a bSuite worklist and `wlist` the Rover's own format, each loading every CIX in order; `none` writes none.
- `worklist_folder`, default `C:/WNC/home/d_xnc/P_P/` (bSuite's usual program folder): where the CIX files will sit on the machine's PC. Each worklist item points there.

### Part spacing

Outlines are routed outside the line, so parts on a sheet must be at least the router's diameter apart. When the files are nested sheets (the default) and the post writes programs, the run refuses a `spacing` narrower than the router, whether its size came from the form or the tooling file, and writes nothing: each outline would cut into the part beside it. Equal is fine: neighbouring parts then share one cut. `report.txt` lists the spacing under the tooling. With `post` `none` the run goes ahead and `report.txt` says the spacing is narrower than the router.

It is an `edit` command only because SolidCraft does not let read-only commands write files. It changes nothing in the design. It runs as a job, so its form shows no preview: SolidCraft previews an edit command on a copy of the design without the folder access, so any preview of it would fail on its first file.

### Review before writing

**Write machine files** reviews the job before it writes anything (**Nest panels on sheets** shows the same review in its result):

- **Critical** problems stop the run and nothing is written, whatever else is set: a part on no sheet (too big for it), or a slot narrower than the router.
- **Warnings** stop it too until you enter their **Review code**: a part that could not be laid flat, a cut that was left out, a slot that will not seat. The error lists them with a six-character code. Read them, type the code into **Review code** and write again. The code stands for that exact list, so when the job changes it asks again.
- **Notes** (bent parts left out because **Kerf bent parts** is off, cladding strips, a whole sheet used as it comes) are only reported.

`review` (**Review**), default `acknowledge`; `critical_only` writes warnings into `report.txt` without stopping. `report.txt` opens with the review either way.

### Sheet sizing

`sheet_sizing` (**Sheet sizing**), default `fixed`: the sheet is cut as given, and a part too big for it is left off (a critical problem for **Write machine files**). `automatic` takes the length and width as minimums: a part that may turn is turned first, then the sheet grows just enough to fit the largest part. The result's `sheet` gives `requested` and the size used.

### SlabLabs: interlocking and stacked slices

[SlabLabs](https://github.com/GcodeGearHead/SlabLabs) is a separate SolidCraft plugin that slices a solid or mesh into flat parts: a single stack (optionally dowelled) or two interlocking sets joined with half-laps. It nests for a laser and writes DXF, SVG or PDF, but has no CNC post. Layflat Nest can take its parts from there to G-code or CIX for a router.

Section body and SlabLabs do different jobs. Section body splits a body along lines you draw, as for a worktop cut into boards, or layers for stacking. SlabLabs slices a whole shape into plates and cuts the joints between them.

**Running the chain**

1. Install SlabLabs (it needs SolidCraft 0.55 or later and **Max plugin host calls** of at least 5,000 in Preferences › Plugins).
2. In SlabLabs, under **Manufacturing**, set **Kerf handling** to **External**. Layflat Nest's posts already route outside each outline, so a kerf offset from SlabLabs as well would make every part and slot loose by that much. Set the stock thickness to the sheet you will cut.
3. Run SlabLabs with its file outputs off (the editable sheet layout can stay on or off). It makes a `SlabLabs Output` component holding the slices `A-1`, `A-2` ... `B-1` ...
4. Run **Nest panels on sheets** to see the layout and the review, then **Write machine files**. Use **Name contains** if the design holds other bodies you don't want cut.
5. Set **Part spacing** (or the tooling file's router) to the bit that will cut the slots. A slot narrower than that router can't be cut, and stops the files (see [Review before writing](#review-before-writing)).

**What happens to SlabLabs parts**

- Only the newest `SlabLabs Output` is cut. SlabLabs hides the body it sliced, and "Generate as new" hides earlier outputs, but SolidCraft doesn't tell a plugin what is hidden. So the sliced body (the solid round the middle of the slices), any `SlabLabs working copy` and older `SlabLabs Output (n)` components are left out by name and place, and listed in the result.
- Slices have no grain rule and no edge banding, so they turn freely to fit the sheet.
- **Dogbones.** A router can't cut a square inside corner. Cut as drawn, a half-lap slot keeps a radius the size of the bit at its bottom, and the mating part stops short. `dogbones` (**Dogbones in slots**), default `slablabs`, cuts a round relief, just bigger than the router, into both inner corners of each slot. `all` does this for any part's slots (narrow notches no wider than 2.5 times the stock), and `off` leaves them square, with a warning for each slotted part.
- **Slot check.** Each slot is checked against the router: one narrower than the router is critical, and one narrower than the stock it takes is a warning (the mating part won't go in without force).
- SlabLabs' own insertion-path checks and printable assembly guide still apply. Layflat Nest doesn't repeat them, so build from SlabLabs' guide and use the part labels to match.

### Kerf bending

A bent part (a bowed door or drawer front, a rounded corner panel with flat legs) is left out by default, because it is made on a form or bought. Turn on **Kerf bent parts** and it is laid flat instead, with cuts (kerfs) across the inside of its bend so the shop can bend it to shape. **This has not been cut on a machine or bent yet: cut and bend a scrap of the same board, with the same settings, before a real part.**

![A rounded corner panel standing up, 18 mm thick with two flat legs, and beside it the same panel as a flat board with thirteen kerfs across the middle, where it bends](docs/images/kerf-bend.png)

*Right: the part as designed. Left: the same part as it is cut, inside face up, modelled here from the plugin's own sizes: thirteen kerfs, 4 mm wide and 15 mm deep in an 18 mm board, only where it bends.*

![A cutting program drawn from its moves: one MDF sheet with two corner panels and two bowed doors, their kerfs in orange running edge to edge, two plain shelves, and every outline in blue](docs/images/kerf-sheet.png)

*Kerfed parts nest with the flat ones. This is a test sheet drawn from its G-code: kerfs in orange, cut first, then the outlines in blue. Nothing shown here has been cut or bent yet.*

- **Which way up.** The kerfs go in the inside of the bend, so that face is always up. Its outside face stays whole. The printed nest sheet draws the kerfs on the part and marks it *kerf bend, inside up*. **Face up** and **Faces up** don't apply to these parts.
- **Size.** The flat length is the length of the outside face. Woodwork's cut list gives a bent part's length at the middle of its thickness, which is shorter (4 mm shorter on a 600 mm door, 19 mm thick, bent to a 1500 mm radius).
- **How many.** The inside of a bend is shorter than the outside, and the kerfs take up the difference as they close. The farthest apart they can be is kerf width × radius ÷ thickness. **Most kerf spacing** puts them closer than that for a smoother bend. Flat legs get none.

| Field | Default | |
|---|---|---|
| `kerf_bend` (**Kerf bent parts**) | off | |
| `kerf_bend_width` (**Bend kerf width**) | 4 | The blade's kerf or the router's diameter. |
| `kerf_bend_left` (**Material left under kerfs**) | 3 | Less bends easier and breaks sooner. |
| `kerf_bend_spacing` (**Most kerf spacing**) | 25 | Centre to centre. |
| `kerf_bend_min_radius` (**Tightest radius to kerf**) | 150 | At the outside face. |

The last three defaults are cautious guesses, not tested values.

The kerfs are cut like any other groove, so a tool that fits must be named: with the Biesse CIX post a **Saw blade** or a **Groove router** no wider than the kerf, and with plain G-code the one router, no wider than the kerf. Otherwise they are listed as `NOT CUT` and the review stops for it. A saw blade runs out past the ends of its cut (41 mm for a 16 mm deep kerf and a 120 mm blade) and will not cut into a neighbour, so on a nested sheet set **Part spacing** wider than that, or set **Files** to `panels`.

Left out, with a warning in the review: a bend tighter than the limit, one whose kerfs would leave less than 3 mm of wood between them, an S (it would need kerfs in both faces), a part bent two ways (a cone, a dome, a twist) or not one thickness. Also warned about: grain that runs along the kerfs, where the thin wood left can split (not for MDF, particleboard and the like), and holes, grooves or cut-outs in the part, which are **not cut** because they would weaken the bend and move with it. Machine those after bending.

### Beam saw

With `cut_by` set to `saw`, **Nest panels on sheets** and **Write machine files** lay each sheet out for a beam saw instead of the router: straight cuts right across the sheet or the piece cut from it. Rips come first, then cross-cuts across each strip, then recuts that split a piece into parts of the same width. Parts are a kerf apart and each is cut to its box; a shaped part is listed with a warning, to be shaped after the saw.

- `kerf` (**Beam saw kerf**), default 4.4: the blade's cut width, mm. It is separate from `saw_kerf`, the CNC's groove saw.
- `margin` (**Edge trim**) is cut off the two edges the saw starts from.
- `saw_levels`, default 3: rip, cross-cut, recut. 4 also trims a part narrower than the piece it is stacked in, which fills sheets better but takes more handling.
- `first_cut`, default `auto`: which way the rips run, `along` the sheet, `across` it, or whichever uses fewer sheets.

**Write machine files** then writes, for each sheet, a saw pattern in `nest_sheets.html` with every cut numbered in order, and `saw_cuts.csv` (every cut, its level and size) and `saw_parts.csv` (one row a part, for a cutting optimiser's import). The router no longer cuts the sheets, so the spacing check is skipped, and a post that writes programs writes one per part, for its drilling and shaping after the saw.

![A beam saw pattern for a 96 × 48 in sheet: four red rips across the sheet, blue cross-cuts and green recuts, each part numbered, the cut sequence in order, and the parts table](docs/images/saw-pattern.png)

*The saw pattern for the same test cabinet's 18 mm parts: rip 1, then its cross-cuts 1.1 and 1.2, and so on. Every cut runs edge to edge of its piece.*

### Tooling file

`tooling_file`, default `tooling.json`, names the file. Type your tools into the form once and run with **Save tooling** on, or write the file yourself, then turn on **Use tooling file** to cut with it. Every key is optional; a missing one keeps the form's value. Sizes are in mm.

```json
{
  "router":   {"name": "R12", "dia": 12.7},
  "grooves":  [{"name": "R6", "dia": 6.35}],
  "v_bit":    {"name": "V90", "angle": 90, "below": 0.3},
  "saw":      {"name": "SAW", "kerf": 4.0, "dia": 120},
  "bore_map": [{"model": 7, "machine": 8}],
  "steps":    {"pass_depth": 6, "peck_depth": 10},
  "onion_skin": {"thickness": 0.5, "on": "both", "under_area": 0, "cleanup": true, "cleanup_feed": 50}
}
```

`report.txt` says which tooling each run used, and the part spacing. The output folder is asked for with read access as well as write so the plugin can read this file. It is read only with **Use tooling file** on: SolidCraft stops the whole run, preview included, on a read the folder's access doesn't allow, so an install that granted write only still works with the tools on the form.

## Known limitations

**G-code.** Not yet cut on a machine: air-cut first. V cuts, edge bores and underside cuts are not written, only listed.

**Biesse CIX post.** The format is matched to programs that cut parts on a Biesse Rover, and 0.2.1's files have cut outlines and bores on it (see **CIX conventions** below). Still to prove:

- **Grooves** (cut as centreline passes), **V cuts** and **stepped passes and pecks** (`VTR`) have not been cut on a machine yet.
- **Open runs beside a V cut** (an outline broken by a mitred end) plunge straight to depth instead of ramping, because turning back along a compensated run would cut into the part.
- **Parts turned 180° or 270°** on the sheet (only true-shape nesting does this) have not been checked in the CIX output.
- **Edge bores and underside cuts are not written at all.** They are listed in `report.txt` and must be done another way.
- **Countersinks** are not cut, only the hole under them.
- Another machine may be set up with a different origin or corner. If your parts come out mirrored or cut on the wrong side, compare with a CIX your machine already runs well.

**Nesting**
- Parts are not nested inside another part's cut-outs.
- True-shape nesting thins curved outlines by up to 0.25 mm for speed and adds that much to the gap. Each layout is checked for clearance before it is used; if the check fails it falls back to boxes, with a warning.
- Every material is treated as grained, so in practice parts keep their grain along the sheet and `rotate` rarely turns anything.

**Laying flat**
- Grooves, slots and mortises in a board's edge are not cut, only warned about. A cut that runs out of the edge but is not a rectangle keeps the router's round corners at the edge, with a warning.
- A board with grooves or rabbets on both faces (a tongue, a tenon, a partition dadoed on both sides) gets only the ones on the face that is up, with a warning.
- When only one face of a drawer side has a groove, `auto` puts the groove side up and warns. Use `face_up` or **Faces up** if you want the other side.
- Grain and edge banding are taken from Woodwork's part names. Bodies from elsewhere get their grain along their longest side and no banding.
- A cabinet pasted as an instance and turned another way from the first is told apart by where its boards lie. Where that can't be told, its front edges are left unbanded rather than banded on the wrong edge.
- SolidCraft limits how big a mesh a plugin may read. Very detailed curved bodies (sculpted or textured tops) are meshed coarser than `tolerance` to fit, with a warning saying how coarse; an imported mesh body over the limit is listed as failed: use Reduce Mesh on it first.
- Woodwork's settings (sheet size, router) can't be read by a plugin, so they are inputs here.

**Kerf bending**
- Not yet cut or bent for real. The flat length is the outside face's; how much a board stretches or shrinks as it bends is found on a scrap.
- **Nest parts onto sheets in the model** keeps a kerfed part's place on its sheet but can't draw a flat copy of it.

**SlabLabs parts**
- The sliced body, working copies and older outputs are found by name and place, because SolidCraft doesn't tell a plugin what is hidden. A body you hid yourself is still laid flat: leave it out with **Name contains**.
- Dogbones are cut only in slots: narrow, square-bottomed notches open to an edge. Angled slots (from a slice set turned off square) are not recognised yet and stay square.
- The chain has been tested on a model built to match SlabLabs' output, not on a physical dry fit.

**Paperwork**
- The nest sheet and label layouts (Letter landscape sheets, 2 × 2 in labels, sizes given length first along the grain, sheet origin lower left, program number = CIX file name) are a first pass and may change.

## Output fields

For scripting against the commands.

**layflat** returns one entry per panel: `name`, `definition` (the body it is a placing of: its own name unless its cabinet was pasted as an instance), `outline` (CCW polygon, long side on x), `holes` (through cut-outs), `ops` (bores, pockets, countersinks, bevels; z from the face that is up), `flipped`, `other_side_cuts`, `grain` (`"x"`, `"y"` or null), `no_turn`, `banding` (`{cabinet, part, sides x0/x1/y0/y1, notes}`) and `warnings`.

**nest** returns `count`, `sheet` (`{length, width, margin, spacing, grain: "x"}`), `sheets` (each `{index, material, thickness, used, parts}`, each part `{id, x, y, rotation, length, width, origin}`), `unplaced`, `warnings`, `true_shape_groups`, the laid-flat `panels`, and `review` (`{critical, warnings, notes, code}`). With automatic sizing, `sheet` also has `sizing` and `requested`. A laid panel from SlabLabs has `slablabs: true`, a kerfed one has `kerf` (`{count, pitch, width, depth, left, radius, angle, runs}`), and a slotted panel has `slots` (`{slots: [{width, depth}], dogboned}`). `(x, y)` is the sheet corner of the part's footprint; `nest::to_sheet` maps part points onto the sheet.

**CIX conventions** (proven on the machine; change them only after a new machine test):
- `CID3 REL=5.0`, mm, `ORLST="5"`, and every macro on corner `CRN="2"`. With these the machine's X/Y is a true top view. Origin 1 / corner 1 mirrored it, which put the cut on the wrong side.
- No `GEO` block, and no TP0 or M-code at the end.
- Bores are `BG`, with `DP` the depth into the panel. A through bore goes 0.1 mm below, with `THR=NO`.
- Routing is `ROUT` with `AZ=90` and `TNM` naming the tool. Each path starts 12.7 mm above the top face (`DP=-12.7`), and each `LINE_EP`'s `ZE` is a change in depth.
- A closed path ramps down at 1:2 onto the middle of its longest side, goes round, runs on one tool width past the middle and ramps back up. An open groove ramps in and back along its first segment, and ramps out back along its last. A through rout goes 0.127 mm below the panel.
- Outlines run counter-clockwise with `CRC=2` (tool on the right), cut-outs clockwise with `CRC=2`, and pockets counter-clockwise with `CRC=1`.

## Build

You need `cargo` with the `wasm32-unknown-unknown` target, `wasm-tools`, and `solidcraft-cli` (on your PATH or in `SOLIDCRAFT_CLI`).

```
rustup target add wasm32-unknown-unknown
python build.py        # cargo test, wasm build, dist/layflat-nest-<version>.zip, plugin check,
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
src/post.rs    posts: the job's files around the programs, and which post writes them
src/tooling.rs the tools every post cuts with, and the tooling file
src/gcode.rs   G-code post (tool offset paths, tabs, pockets, pecked drilling)
src/cix.rs     Biesse CIX post
src/paper.rs   nest_sheets.html and labels.html
cix-export/    older stand-alone CIX exporter plugin (python build_cix.py); Write machine files replaces it.
               It shares src/cix.rs: a zip built before 0.2.1 writes the old, mirrored format
icons/         64x64 SVG icons
wit/           SolidCraft plugin interface
```

Issues and pull requests are welcome, above all from anyone who can cut the G-code on their router, try the CIX post on another Biesse, or cut grooves with it.

## Licence

MIT, see `LICENSE`. The icons in `icons/` are original to this repository and under the same licence.
