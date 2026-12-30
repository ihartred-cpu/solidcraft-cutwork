# Safety checks

Before **Write machine files** writes anything, Cutwork reads each G-code or CIX program back and checks it. It reads
the program itself, not the model, so a fault in Cutwork's own writing is checked too.

**These checks do not make a program safe to run.** Simulate every new kind of job, and air-cut it first.

If a check fails, **no file is written** and no review code gets past it. The message names the program, the tool and
the worst move. Change the job or the setting. If a limit is wrong, correct it in **Machine setup**.

## Always checked

- No rapid move through the stock, and no rapid across the sheet at an unknown height. In a CIX only its ISO lines
  can be checked: the machine makes the other rapids itself.
- No cut deeper than the job asks: the board, plus **G-code through cuts below**, the V-bit's run below the board, or
  the 0.127 mm a CIX through cut takes.

## Checked once you enter a limit

In **Machine setup**, under **Safety limits**. All in mm. Read them off your machine and tools; none has a default.

| Setting | Checks | Enter |
|---|---|---|
| **Travel along X / Y** | Where the tool's centre goes, with lead-ins, run-outs and compensation | How far it can go from the sheet's zero |
| **Room behind X0 / Y0** | The same, the other side of zero | How far past zero it can go. 0 means not at all |
| **Highest above the spoilboard** | The program's heights | With the longest tool in |
| **Deepest into the spoilboard** | How far below the board any cut goes | A little more than your through cuts |
| **Router cutting length** (up beside the router's name) | The main router's, such as 26 | The length of the cutting edge, not of the whole tool |
| **Deepest cut per tool** | Each other tool's depth, such as `drill=30, saw=90` | The tool's cutting length, not its overall length. `router=` still works here; if it and the box above differ, nothing is written |
| **Maximum rpm per tool** | Speeds the program sets, such as `router=18000, foldhead=5000` | Off the tool or blade |

The tools are `router`, `vbit`, `saw`, `foldsaw`, `foldhead`, `drill` and `groove`. Give one size with its diameter,
such as `drill35=30` or `groove6.35=12`. If one blade cuts both grooves and folds under one name, `saw` covers
`foldsaw` too, unless you give `foldsaw` its own. These go by the job the tool does: **change them when you change the tool.**

## Reading report.txt

The **SAFETY CHECKS** section lists what passed, and each thing that was **NOT CHECKED** and why. A limit you have not
entered is never shown as a pass, and the message after writing says how many checks were not done.

## Not checked

- Speeds the program does not set. A CIX takes the router's, drills' and saws' speeds from the machine's tool table.
- Where a 5-axis head, the tool holder or an aggregate has to be. For saw and folding head cuts only the cut line and
  the blade's run-out are checked.
- Clamps, stops, pods and vacuum.
- Feed rates, and whether a pass is too deep for the bit to take at once.
- Beam saw patterns, and DXF sheets, which hold no tool paths.
- The older stand-alone CIX exporter has no limit fields: it gets only the two checks that always run.
