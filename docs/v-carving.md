# V-carving

Lettering and logos for signs, cut with a V-bit that moves in X, Y and Z together: it runs down the
middle of each stroke, deeper where the stroke is wider, and rises into the corners.

![V-bit paths on the letters Shop 08, with and without a depth limit](images/vcarve.png)

*A simulation of the paths, not a photo of a cut.*

1. Cut the lettering into a board in SolidCraft, to any depth.
2. In **Write machine files** (or Flatten or Nest), pick the board's face under **Faces to V-carve**.
3. Name the V-bit (**V tool**, needed for Biesse) and set its **V-bit angle** and **V-bit diameter**.

Every blind recess in a picked face is carved; holes right through are still cut out. The inside of an
O or an 8 is left standing. The depth drawn in the model is not used.

| Field | Default | |
|---|---|---|
| `carve_faces` (**Faces to V-carve**) | none | The faces to carve. A picked face lies up. |
| `v_tool`, `v_angle` | empty, 90 | The V-bit. Signs are often cut with 60 or 90. |
| `v_dia` | 12.7 | With the angle, the deepest the bit reaches. |
| `carve_depth` | 0 | Depth limit, mm. Wider lettering gets a flat floor: the router clears what it fits into, the V-bit does the rest. 0 leaves it to the bit and the board (never closer than 1 mm to the bottom face). |
| `carve_feed` | 2500 | mm/min, G-code and ISO lines. A Biesse `ROUT` runs at the tool's own feed. |
| `carve_motion` | `native` | Biesse only, below. |

## Order in the program

Drilling and the router's inside cuts (with any flat floors), then the V-carving, then cut-outs and
outlines, so the sheet still holds every part while it is carved.

## Biesse: native or ISO

- `native`: each run is a `ROUT` on the line (`CRC=0`); each `LINE_EP`'s `ZE` is the change in depth, as
  the outline ramps are written.
- `iso`: the first run is a `ROUT`, which loads the bit and starts the spindle. The rest follow as `ISO`
  macros: `G179`, then `G00`/`G01` with Z0 on the top face and down negative.

**Neither has been run on a machine or opened in bSolid.** With `iso`, check first that the ISO moves
land on the letters: that the ISO frame matches the macros' corner and origin is assumed, not proven.
Air-cut the first job either way.

## Limits

- Very fine tips and corners blunter than about 140 degrees are not chased.
- A flat floor the router can't fit into is ringed by the V-bit's tip every 0.3 mm, which leaves small
  ridges (about 0.15 mm with a 90 degree bit, 0.26 mm with 60).
- A recess that runs out of the board's edge is not carved.
- Kerf-bent parts are not carved.
- One run can plan only so much carving, because SolidCraft gives a plugin a fixed amount of
  processing. In tests the word SHOP carved with letters 200 mm tall and was refused at 250 mm, with
  G-code. Past the limit nothing is written and the message says so: carve fewer boards at a time, or
  make the lettering smaller.
- SolidCraft lets a plugin write 1 MB to a file, and Biesse programs are long: SHOP fits at 120 mm
  letters and not at 150 mm. Past that nothing is written and the message says which file was too big.
- Very long wording is meshed a little coarser than `tolerance` to stay within SolidCraft's mesh
  limit; the report says how much.

## Raised-letter signs

For lettering that stands up from a recessed background, such as a sign from
[Sign Maker](https://workshop.solidcraft.io/plugin/mrgreen/sign-maker), you don't need **Faces to V-carve**:
Cutwork pockets round the letters.

![EXIT in raised letters on plywood, and SHOP V-carved into MDF](images/signs.jpg)

*Rendered from the G-code, not a photo of a cut.*

1. **Join the text and border to the plate** so the sign is one body. Sign Maker leaves them as two; letters left
   as their own body are not read correctly.
2. **Match your stock.** The body's full thickness, plate plus letters, is the board you cut it from. Sign Maker is
   made for 3D printing, so check its sizes.
3. **Use a router small enough for the lettering.** On a Biesse, add it as a groove router in **Machine setup**: pockets round
   raised shapes are cleared with the smallest one. G-code has one router for the whole job, so set **Router
   diameter** to the small one.
4. Run **Write machine files** and check the paths before cutting. Gaps narrower than the router are left standing.

Screw holes are drilled from the lettered face. Curves in the letters can come out slightly faceted. This has been
checked on a test sign modelled like Sign Maker's, not on Sign Maker's own output, and **no sign has been cut on a
machine**.

## Fine numbers and lines (engraving)

With a V tool named, a shallow cut in the top face (1.5 mm deep or less) that no flat tool gets into
is engraved with the V-bit, with no face to pick: part numbers, assembly lines, small lettering. The
V-bit keeps the cut's width, so a line narrower than twice its depth comes out shallower (a 0.6 mm
line is 0.3 mm deep with a 90 degree bit). Without a V tool they are listed as NOT CUT. Not yet run
on a machine.
