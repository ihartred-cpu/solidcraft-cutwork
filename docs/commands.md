# Commands and settings

Every field on every form, with its default.

All sizes are in mm unless the input says otherwise. Sheet sizes default to 4 × 8 ft and tool names default to empty: set them to your own stock and your machine's tool table.

**Section body** (`section`)
- `sketch`: the sketch holding the cut lines, by name. Empty uses the sketch being edited. Each chain of joined lines, arcs or splines cuts right through every body it is drawn over. Construction lines are left out.
- `match`: only cut bodies whose name contains this text.
- `extend` (**Extend lines**), default off: continue each line past its ends so a line that stops short still cuts right across.

The pieces are named after the body they came from (`Worktop 1`, `Worktop 2`, ...) and keep its material. Off by default, a line must reach the edge of a piece (or a line that has already cut it); one that stops short cuts nothing and is reported.

**List panels** (`panels`)
- `match`: only bodies whose name contains this text. Empty lists every body.

**Flatten panels** (`flatten`)
- `match`: as above.
- `tolerance`, default 0.05: how closely curved edges and round holes are followed.
- `face_up`, default `auto`. `auto` puts the face with most of the drilling up, `ref` forces the larger face up, and `back` the other one.
- `up_faces` (**Faces up**), optional: click the face that should lie up, one per board. A picked board ignores `face_up`.

**Nest panels on sheets** (`nest`): the Flatten inputs, plus
- `sheet_length`, default 2438.4 (8 ft): the sheet's side along its grain.
- `sheet_width`, default 1219.2 (4 ft).
- `margin`, default 10: kept clear at every edge.
- `spacing`, default 12.7: the gap between parts. Use your router's diameter or more: **Write machine files** refuses less.
- `rotate`, default on: parts with no locked grain may turn 90°.
- `true_shape`, default on: also nest groups with shaped parts by their outlines. Off nests every part by its box.
- `cut_by` (**Cut sheets by**), default `router`: `saw` lays the sheets out as rip-cut patterns for a beam saw instead (see [Beam saw](beam-saw.md)), with `kerf`, `saw_levels` and `first_cut`.
- `kerf_bend` (**Kerf bent parts**), default off, on **Flatten panels** too: lay bent parts flat with kerfs to bend them by (see [Kerf bending](kerf-bending.md)).
- `miterfold` (**Fold mitered boards**), default off, on **Flatten panels** too: lay boards that meet at a miter flat as one piece with fold lines, when it fits the sheet (see [Miterfolds](miterfolds.md)).

**Nest parts onto sheets in the model** (`nest-model`): the nest inputs, plus
- `gap`, default 300: the distance between the model and the first sheet, and between sheets.

The command refuses to run while an earlier nest is still in the design: delete the `NEST` bodies and sketches first. One run can send at most 256 app commands; each sheet takes 4 and each part 1.

**Machine setup** (`setup`): what you set once for your machine. **Save setup** keeps it in SolidCraft's own settings on this computer, for every design; open it again and the form shows what you saved. **Write machine files** cuts with it, and writes nothing until there is one. A save says what changed since the last one. Each computer has its own setup. Its **Safety limits** are what the programs are checked against before anything is written: see [Safety checks](safety.md).

A script or agent sets it with `cutwork.setup` (settings it leaves out keep their saved values). `cutwork.cix` no longer takes these settings and refuses them.

*Tools* (in plain words: [Set up your tools](tools.md))
- `router_dia`: the main router's diameter, measured off the bit in the machine. There is no default.
- `router_tool`, default empty: the main router's name in your machine's tool table (CIX `TNM`). Empty leaves it out.
- `groove1_tool`, `groove1_dia`, `groove2_tool`, `groove2_dia`: two smaller routers for grooves, a name and a diameter each. A groove narrower than the main router and every groove router is left out and listed as `NOT CUT`. Plain G-code uses them only for case back grooves; everything else it cuts with the main router.
- `groove_tools` (**More groove routers**), default empty: any others, as `NAME:DIA` (for example `T4:4,T3:3`), comma separated. A script that gives this alone gives every groove router.
- `tool_positions` (**Tool positions**), default 0 (not checked): how many tools the machine holds. A job that needs more is written, with a warning listing its tools.
- `has_vbit` (**V-bit**), default on: unticked, the V-bit settings are kept but not used. A setting the form has put away (V-bit unticked, or `tool_positions` 1 or 2) is ignored when a script sends it, so send `has_vbit` or `tool_positions` with it.
- `router_cut_length` (**Router cutting length**), default 0: the router's cutting length, checked like `router=` in `limit_depth`.
- `v_tool`, `v_angle` (90), `v_extra` (0.3): the V-bit for mitred ends, its included angle, and how far its tip goes below the board. Empty `v_tool` writes no V cuts.
- `carve_faces` (**Faces to V-carve**, on the job forms), with `v_dia`, `carve_depth`, `carve_feed` and `carve_motion`: see [V-carving](v-carving.md).
- `saw_tool`, `saw_kerf` (4), `saw_dia` (120): a saw blade for edge-to-edge grooves (Biesse CIX post only). Empty routes every groove.
- `bore_map`, default empty: bore diameters drilled with another bit, as `MODEL=MACHINE` (for example `7=8` drills 7 mm holes with an 8 mm bit). Empty drills every hole as drawn, except that a round hole right through and over 35 mm is routed (see Cut-outs under Flatten).
- `tooling_file`, `use_tooling_file`, `save_tooling`: keep your tools in a file in the output folder (see [Tooling file](#tooling-file)).
- `camcraft_tools`: also write those tools as a CamCraft tool library.
- `fold_tool`, `fold_saw_tool` and their sizes: the folding head and saw for miterfolds (see [Miterfolds](miterfolds.md)).
- `camtools_file`: read bit sizes from a CamCraft library.

*Pecking and passes*
- `pass_depth` (**Router depth per pass**), default 0: how deep each router pass goes. Deeper cuts step down in even passes. 0 leaves it to the post: G-code uses `gcode_pass_depth`, the Biesse CIX post cuts the full depth in one pass.
- `peck_depth` (**Drill peck depth**), default 0: how deep each drill peck goes before the drill comes up to clear chips. 0 leaves it to the post: G-code pecks at the pass depth (at most twice the drill), the Biesse CIX post bores in one plunge.
- `onion_skin` (**Onion skin**), default 0 (off): leave this many mm uncut at the bottom of through cuts, so a thin skin holds each part (and the waste of a cut-out) on the spoilboard while the rest of the sheet is cut. 0.3 to 0.8 mm is usual. A path with a skin gets no tabs: the skin does their job.
- `onion_skin_on` (**Onion skin on**), default `both`: `both` outlines and cut-outs, `outlines` only, or `cutouts` only.
- `onion_skin_under` (**Onion skin only on parts under (m²)**), default 0: leave the skin only on parts smaller than this (their outline's area; 0.1 m² is about 1 sq ft), the ones vacuum holds worst. Larger parts are cut through (with tabs, on G-code). 0 is every part.
- `onion_skin_cleanup` (**Cut the skin away at the end**), default off: after the skinned parts are cut, one more pass at full depth round each skinned path, cut-outs first (in Biesse CIX this comes before the larger, unskinned parts), cuts the skin away. Off, break the parts out and trim the skin with a flush-trim bit or a knife.
- `onion_skin_cleanup_feed` (**Cleanup pass feed (%)**), default 50: the cleanup pass's feed as a share of the cutting feed (G-code only).

A skin no thinner than the board is ignored for that part, which is cut through and listed in `report.txt`.

*G-code*
- The `gcode_*` settings: feeds, tabs, work offset, bit changes and the rest (see [G-code](gcode.md)).

*Biesse worklist*
- `worklist`, `worklist_folder` (see [Biesse CIX](biesse-cix.md)).
- `time_feed` (**Cut time feed**), default 10000 mm/min, `biesse-cix` only: the feed assumed for the cut time.

*Labels and nest sheets*
- `units`, default `in`: units for the paperwork, `in` (to 1/32) or `mm`. The programs are always in mm, unless G-code is set to inch.
- `label_width`, `label_height`, default 2 × 2 in.

**Write machine files** (`cix`): the nest inputs, plus the fields below: what changes from job to job (tools and G-code settings are in **Machine setup**). The form groups them into sections (Output, Review, Parts, Sheet, Cutting, Kerf bending, Miterfolds, Paperwork, Details); the less used ones start closed, and fields that don't apply to the chosen post or cut are hidden.

*Output*
- `post`, default `gcode`: what the files are for. `gcode` writes plain G-code for your router (see [G-code](gcode.md)); `biesse-cix` writes a Biesse CIX per sheet or panel and a worklist (see [Biesse CIX](biesse-cix.md)); `dxf` writes a DXF drawing per sheet or panel for CamCraft or another CAM program (see [DXF](dxf.md)); `none` writes only the nest sheets, labels and report, for a shop that programs its machine some other way.
- `layout`, default `sheets`: `sheets` writes one program per nested sheet with every outline cut; `panels` writes one per panel, cut to size, for a machine that nests on its own.
- `job`, default empty: the job name. It leads every file name and is printed on the paperwork.
- `zip`, default off: write one zip instead of separate files.

*Paperwork*
- `paperwork`, default on: also write `nest_sheets.html` and `labels.html`. Open them in a browser to print.

Each nest sheet and `report.txt` give a rough **cut time**, sheet by sheet (`report.txt` also totals them). G-code is timed from the program's own feeds, with rapids at 5000 mm/min. A CIX carries no feeds, so it is timed at **Cut time feed**, with rapids at 40 m/min, bores plunged at 3 m/min and 1 s for each operation. Acceleration, tool changes and loading are not counted. Sheets cut on the beam saw get no time.

## Which bodies are cut

Some bodies are never boards for the router, so they are always left out: Woodwork's hardware (hinges and slides `HW ...`, joint fasteners `... fastener`, shelf clips `... clip`, pilaster strips `... pilaster front (684 mm)`), aluminium door bars (`... alu stile L`), glass (`... glass`), legs and casters (`... Leg 1`, `... Caster 1`), face frame parts (`... Face frame ...`, which are solid wood for the saw), their copies (`... clip (2)`), and the plugin's own nest copies (`NEST ...`). The names follow Woodwork 0.8.0 and its branches that `src/woodwork.rs` names.

A cabinet pasted with **Paste (Instance)** works like any other. Each placing's boards are parts of their own, under the names SolidCraft gives them (`Base Side L (Base:2)`), with their own grain and banding, and their labels name the cabinet `Base (Base:2)`. Section body leaves a second placing's bodies uncut and says so.

## How it nests and cuts

1. **Flatten.** Each board is laid with its long side along x. By default the face with most of the drilling goes up, and a mitred board's show face goes down for the V-bit. Bores, grooves, pockets, countersinks, cut-outs and mitred ends are read from the board's own shape, and so are cuts that run out of an edge: grooves and dadoes end to end, rabbets, and the shoulders of tongues and tenons (which count in the part's size). An opening right through a board is a cut-out, routed once round its edge: the middle is not cleared away, so turn on the onion skin to hold it. A straight slot no wider than the router is cut down its middle. In Biesse CIX no router cut ramps down steeper than 1 in 2, however short its sides: a short one ramps round its ring, or out along its path and back, and a V-bit run that starts deep is led down along itself. A cut under 1 mm long that would need a ramp is left out and listed. G-code goes straight down at the plunge feed, a pass at a time, so its router must be centre cutting. A round hole right through and over 35 mm, the largest common boring bit, is routed round its edge the same way, in Biesse CIX and G-code; if you do have a bit that size, name it in `bore_map` (`40=40`) and it is drilled. A cut-out whose middle will come loose (no onion skin, or the cleanup pass cuts the skin away) is listed in `report.txt` and in the review before any file is written.
2. **Nest.** Boards are grouped by material and thickness. Plain rectangles are nested by their boxes. A group with a shaped or curved part is also nested by true shape, and the layout with fewer sheets is kept. Grain is kept along the sheet's length. For a beam saw, the same boards can be laid out as rip-cut patterns instead (see [Beam saw](beam-saw.md)).
3. **See the nest.** Each sheet is drawn as a sketch below the model, labelled with its number, material and thickness, and a copy of each part lies on it, face up as it will be cut. The original bodies don't move.
4. **Write files.** One program per sheet (G-code, or CIX with a worklist that loads them in order), printable nest sheets and labels, and a `report.txt` of everything that was left out or could not be written.

The plugin tries to fail safe rather than cut something wrong:

- A groove narrower than the main router is cut with a smaller named router, in side-by-side passes. A groove narrower than every named router is left out as `NOT CUT`, and the review shows it before any file is written. A groove is cut no wider than drawn, with one exception: a **case back groove** no named router is narrow enough for is widened to the next bit up (at most 0.5 mm more, so a 6 mm groove takes a 6.35 mm bit), all of the extra toward the back of the cabinet, the front wall as drawn. `report.txt` lists each one as `WIDENED`. It stays as drawn, and is left out, when Cutwork cannot tell which side is the back, or the wider cut would meet the edge or another cut (`NOT WIDENED`). Drawer bottom grooves are never widened.
- A rabbet or shoulder narrower than the main router is cut with the router hanging over the part's edge, by no more than the part spacing.
- A cut it can't read (a groove or slot in an edge, a biscuit slot, a moulded edge), and a groove or rabbet left on the underside, is a warning in the review.
- A pocket with a raised shape in it (the letters of a sign, a boss, the counter of an engraved `0`) is cleared
  round the shape with your smallest named router, whose edge never crosses it. Gaps narrower than that router are
  left standing. A raised-letter sign's screw holes are drilled from the face that is up, and the margin outside its
  border is cleared as one pocket, without nubs at the corners.
- A shallow cut too fine for any flat tool is engraved with the V-bit (see [V-carving](v-carving.md#fine-numbers-and-lines-engraving)).
- Countersinks are not routed. The hole under one is drilled and the countersink is listed in the report.
- Mitred ends get a V-bit pass before any outline is cut, while the sheet still holds every part. The V-bit cuts through solid board there, so its feed must suit a full-depth V. It runs up to 25.4 mm (1 in) past each corner, or less where it would cut a neighbouring part or the part itself (listed in `report.txt`). Leave about 45 mm beyond a mitre's ends on a 19 mm board for the full run. Without a V tool named, or where the cut would reach a neighbouring part even with no run, the end is routed square and listed.
- With the Biesse CIX post and a saw blade named, a straight top-face groove that runs edge to edge is sawn (a `GEO` line and a `CUT_GEO` per pass, passes side by side when it is wider than the kerf). Stopped grooves, grooves narrower than the kerf or wider than four kerfs, cuts deeper than 0.35 of the blade, and cuts whose run-out would reach a neighbouring part are routed, and the reason is listed. Not yet cut on a machine: check saw cuts in bSolid first.
- Anything it can't place or can't write is listed in `report.txt`.

## Part spacing

Outlines are routed outside the line, so parts on a sheet must be at least the router's diameter apart. When the files are nested sheets (the default) and the post writes programs, the run refuses a `spacing` narrower than the router, whether its size came from Machine setup or the tooling file, and writes nothing: each outline would cut into the part beside it. Equal is fine: neighbouring parts then share one cut. `report.txt` lists the spacing under the tooling. With `post` `none` the run goes ahead and `report.txt` says the spacing is narrower than the router.

It is an `edit` command only because SolidCraft does not let read-only commands write files. It changes nothing in the design. It runs as a job, so its form shows no preview: SolidCraft previews an edit command on a copy of the design without the folder access, so any preview of it would fail on its first file.

## Review before writing

**Write machine files** reviews the job before it writes anything (**Nest panels on sheets** shows the same review in its result):

- **Critical** problems stop the run and nothing is written, whatever else is set: a part on no sheet (too big for it), or a slot narrower than the router.
- **Warnings** stop it too until you enter their **Review code**: a part that could not be laid flat, a cut that was left out, a slot that will not seat. The error lists them with a six-character code. Read them, type the code into **Review code** and write again. The code stands for that exact list, so when the job changes it asks again.
- **Notes** (bent parts left out because **Kerf bent parts** is off, cladding strips, a whole sheet used as it comes) are only reported.

`review` (**Review**), default `acknowledge`; `critical_only` writes warnings into `report.txt` without stopping. `report.txt` opens with the review either way.

## Offcuts

Turn on **Use offcuts** (Write machine files, router nesting) and Cutwork fills your leftover pieces before it opens new
sheets. List them in `offcuts.csv` in the output folder:

```
id,length,width,thickness,material,qty
A,48,24 1/4,3/4,Birch plywood
B,600mm,400mm,18mm,MDF,2
```

- **id** is the mark written on the piece. With `qty` the pieces are `B-1`, `B-2`.
- **length** runs along the grain. Load it along X, from the same stops as a full sheet.
- A bare size is in the **Units** set in Machine setup; `mm` or `in` may follow it, and fractions read as `24 1/4`.
- **material** is the material's name in SolidCraft. `report.txt` lists the job's names and thicknesses to copy from.
- **Offcut edge trim** (12.7 mm) is kept clear at every edge. The **Edge trim** is used when it is larger.

A part goes only on an offcut of its own material and thickness. The smallest pieces are filled first. Each one used
gets its own program (`Offcut01_A_...`), a nest sheet that says which piece to load, and labels marked `OFFCUT A #1`.
Cutwork does not change the list: cross a piece off once it is cut. A line it cannot read stops the run.

Check that the piece is at least as big as you listed it, lies flat and is held. A small piece may not hold on a vacuum
table. The **Nest parts** previews do not read the list, so they show full sheets only, and with offcuts in use the rows
**Show cut paths** draws no longer match the sheets **Nest in model** drew.

## Sheet sizing

`sheet_sizing` (**Sheet sizing**), default `fixed`: the sheet is cut as given, and a part too big for it is left off (a critical problem for **Write machine files**). `automatic` takes the length and width as minimums: a part that may turn is turned first, then the sheet grows just enough to fit the largest part. The result's `sheet` gives `requested` and the size used.

## Cut paths

To see the cuts before anything goes to the machine, it takes two commands:

1. Tick **Show cut paths** on **Write machine files** and run it. Cutwork reads each sheet's program back and writes a
   picture of them to the output folder (`cutwork_cut_paths.glb` and numbered parts).
2. Run **Cutwork > Show cut paths**. It puts that picture beside the model: every move below the top of the stock as a
   solid, as wide as the tool and as deep as the cut, over a see-through board. Each sheet is in its own row, beside
   where **Nest parts onto sheets in the model** draws it.

They are two commands because SolidCraft only puts a plugin's files in the folder when its run ends. **Show cut paths**
always shows the picture from the last run that had the box ticked, so tick it again after a change. A picture that
cannot be drawn is noted in `report.txt`; the machine files are written all the same.

A picture holds up to 40 files and about 2.5 MB of program text. Sheets past that are left out and named in the
message and `report.txt`; put one of their numbers in **Sheet to show** to draw it alone.

If cut paths are already in the design, **Show cut paths** stops rather than draw over them: delete the `TOOLPATH`
components and run it again.

| Setting | Default | |
|---|---|---|
| Show cut paths | off | G-code and Biesse CIX, nested sheets cut by the router. |
| Sheet to show | 0 | 0 draws every sheet; a number draws just that one, as on the nest sheets. |

Colours: blue drilled holes, teal milled holes, green grooves, orange pockets, magenta cut-outs, red outlines, dark
red onion skin cleanup, yellow V cuts, purple saw cuts, pink folds. A rectangular pocket narrow enough to be cut in
straight passes counts as a groove. The bodies are named `TOOLPATH`; delete their component when done. They are never
flattened or nested.

What the picture works out for itself:

- Biesse CIX outlines and pockets are written with tool compensation (`CRC`), so the offset drawn uses the diameter in
  the file. The machine uses its own tool table.
- Saw cuts are as wide as the kerf, without the blade's run out. Folding head cuts are a plain 90 degree V, and the
  tilted saw cuts before them are not drawn.
- It draws the program, not the machine: clamps, tool length and the machine's limits are not checked.

## Tooling file

`tooling_file`, default `tooling.json`, names the file. **Machine setup** already remembers your tools on this computer; the file is for carrying them to another one, or for keeping them beside the job files. Turn on **Also save tooling.json** in Machine setup to write it, or write it yourself, then turn on **Use tooling file** there and every write reads it. Every key is optional; a missing one keeps the setup's value. Sizes are in mm.

```json
{
  "router":   {"name": "R12", "dia": 12.7},
  "grooves":  [{"name": "R6", "dia": 6.35}],
  "v_bit":    {"name": "V90", "angle": 90, "below": 0.3},
  "saw":      {"name": "SAW", "kerf": 4.0, "dia": 120},
  "folding_head": {"name": "FOLD", "dia": 181.8, "width": 61, "rpm": 4000, "feed": 4000, "passes": 4},
  "folding_saw": {"name": "SAW300", "dia": 300, "kerf": 3.2},
  "bore_map": [{"model": 7, "machine": 8}],
  "steps":    {"pass_depth": 6, "peck_depth": 10},
  "onion_skin": {"thickness": 0.5, "on": "both", "under_area": 0, "cleanup": true, "cleanup_feed": 50}
}
```

**Save CamCraft tool library** (`camcraft_tools`) also writes `cutwork.camtools`, the run's tools as a [CamCraft](https://github.com/NeoTech/Camcraft) library: import it there once instead of typing the bits again. It holds the routers, the V-bit (when it has a name) and a drill for each machine size in the bore map. Saws and the folding head are left out. Speeds and feeds are the G-code fields' (the V-bit takes the carve feed); **flute, shank and holder sizes are not yours**, because Cutwork has none. The stand-ins are short and wide on purpose (flute one diameter or the V cone, holder right above it), so CamCraft flags deep cuts until you type in the real sizes. Each tool is named `… - SET LENGTHS` until you rename it.

**CamCraft library to read** (`camtools_file`) goes the other way: keep your bits in [CamCraft](https://github.com/NeoTech/Camcraft), export the library as a `.camtools` file into the output folder, and give its name here. The file doesn't say which bit does what, so you still name the router, the groove routers and the V-bit, in Machine setup or the tooling file, exactly as CamCraft lists them (` - SET LENGTHS` may be left off). Their diameters, and the V-bit's angle, then come from the library, and a groove router needs only its name (`R6, R3`). Machine setup remembers the names, so you only choose the bits once.

The run stops, and says why, on a name that isn't in the library or is there twice, on the wrong kind of tool (routers must be end mills, the V-bit a sharp-tipped taper), and on a library from a newer CamCraft than Cutwork knows. Flute, shank and holder lengths are not read, and neither are speeds and feeds: G-code keeps Machine setup's, and `report.txt` notes where the library's differ. Saws, the folding head and drill sizes (bore map) work as before. The **Cutwork CIX** exporter doesn't read libraries.

`report.txt` says which tooling each run used, and the part spacing. The output folder is asked for with read access as well as write so the plugin can read this file. It is read only with **Use tooling file** on or a library named: SolidCraft stops the whole run, preview included, on a read the folder's access doesn't allow, so an install that granted write only still works with the tools in Machine setup.
