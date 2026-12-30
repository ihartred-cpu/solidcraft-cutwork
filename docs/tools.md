# Set up your tools

**Cutwork > Machine setup** is where you tell Cutwork which bits are in your machine. You do it once, press **Save setup**, and it is remembered on this computer. Change it when you change a bit.

Every size on the form is in **millimetres**, even when your design is in inches. A 1/4 in bit is 6.35, a 1/2 in bit is 12.7.

## Measure the bit

Measure the bit that is in the machine with calipers, and type that number. Don't go by the name or the box: a reground bit is smaller than it was sold as, and it gets smaller again at each regrind. A bit sold as 12 mm might measure 11.2. Type 12 and grooves come out narrow and parts come out a little big.

Type the number as measured, decimals and all. After saving, read the message: it names the router's size (`Router: Ø11.2 mm`) and lists anything that changed since the last save.

## The V-bit

**V-bit** starts ticked, with the name, angle, size and V-carving boxes under it. No V-bit? Untick it: the boxes are put away, what was in them is kept, but nothing is V-cut: mitred ends are routed square, and a job with faces to V-carve stops and tells you why.

## Router cutting length

Type the length of the router's cutting edge in **Router cutting length**, beside its name. A job that would cut deeper writes no files (see [Safety checks](safety.md)). This is not the tool's overall length: that lives on the machine, in its tool table, or comes from setting Z0.

## Tool names

- **Biesse:** the machine picks a tool by its name, so type each name exactly as the machine's own tool table (in bSolid) spells it.
- **G-code (hobby routers):** the machine never sees the names. They only appear in the report and in comments in the program, so any short name will do.

Which names can stay empty:

| Box | Empty means |
|---|---|
| Router tool | No name is written. Fine for G-code. For Biesse, type it. |
| Groove router 1 and 2 | No such router. A groove router needs both a name and a size. |
| V tool | For Biesse, no V cuts: type the name. Fine for G-code. |
| Saw blade | No sawing: every groove is routed. |

## The groove routers

The main router cuts the outlines, and any groove at least as wide as itself. A groove router is a smaller bit for narrower grooves. There are two pairs of boxes. If you have more than two, list the others in **More groove routers**, as `NAME:SIZE`, with commas between: `GR4:4,GR3:3`.

**G-code uses a groove router only for case back grooves** (the groove that holds a cabinet's back). Any other groove narrower than the main router is not cut. Biesse uses them for any groove.

## Example: a Biesse

The names here are made up. Use the ones in your own tool table.

| Box | Type |
|---|---|
| Router diameter | 11.2 (a 12 mm bit after regrinding) |
| Router tool | `D12COMP` |
| Groove router 1: name, diameter | `D6DOWN`, 6 |
| V tool | `VB90`, and V-bit angle 90 |

An 18 mm dado is cut with `D12COMP` in two passes side by side. A 6 mm groove is cut with `D6DOWN`.

## Example: a hobby router (G-code)

| Box | Type |
|---|---|
| Router diameter | 6.35 (a 1/4 in end mill, measured) |
| Router tool | `quarter` |
| Groove router 1: name, diameter | `eighth`, 3.175 |

Parts are cut out with the 1/4 in bit. A 1/8 in back fits in a case back groove cut with the 1/8 in bit. When a job needs both bits, choose **G-code bit changes** too, so the second bit is never run with the first one's height (see [G-code](gcode.md)).

## Tool positions

**Tool positions** is how many tools your machine can hold: 1 for a single spindle, or the number of places in your tool changer. Leave it at 0 and nothing is checked.

The count also tidies the form. At 1 the groove router boxes are put away, and at 2 the second one. What you had typed in them is kept, but not used. If you have one spindle and still want a groove bit for case backs, which you change by hand, set the count to 2 or leave it at 0.

When a job needs more tools than that, the files are still written, and the message and `report.txt` open with `TOOLS:` and the list, so you know what to load or swap. On G-code every bit counts, drills too. On Biesse the drill block is not counted, but a saw blade and a folding head are, even if yours live outside the changer. DXF files name no tools, so they are not counted.

## A groove narrower than every bit

Cutwork does not cut a groove wider than you drew it. If no bit fits (on G-code, remember, only the main router fits an ordinary groove), the groove is left out. **Write machine files** stops first and shows it with a review code. If you type the code to go on, the other cuts are written and `report.txt` lists the groove as `NOT CUT`, for you to cut another way.

**The one exception is a case back groove.** If it is a little narrower than every bit that could cut it, it is cut with the next bit up, at most 0.5 mm wider: a 6 mm back groove takes a 6.35 mm bit. All the extra goes toward the back of the cabinet, so the inside face stays where you drew it. `report.txt` lists it as `WIDENED`. If Cutwork can't tell which side is the back, or the wider cut would run into something, it is left out (`NOT WIDENED`). Drawer bottom grooves are never widened.

## A hole size you have no drill for

**Drill size swaps (bore map)** drills one size with another. Write the size in the drawing, then `=`, then your drill: `7=8` drills every 7 mm hole with your 8 mm drill. For more than one, use commas: `7=8, 10=12`. Leave it empty to drill every hole as drawn.
