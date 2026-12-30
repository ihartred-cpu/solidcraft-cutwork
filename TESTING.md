# Testing

What has been cut, what has only been simulated, and what hasn't been tried. As of 29 December 2026, version 0.14.0.

The automated tests check the files Cutwork writes. They don't prove a machine cuts them right.
If something isn't listed as cut, treat it as never cut: simulate it, air-cut it, then try scrap.

## Cut on a machine

| What | Notes |
|---|---|
| Biesse CIX part outlines and bores | On a Biesse Rover, from files written by an early version (0.2.1). The CIX writer has changed since, including cut order in 0.13.0, and 0.13.0's files have not been cut. |

## Simulated or tried in other software, not cut

| What | Where | Limits |
|---|---|---|
| G-code | CamCraft 0.34.0 simulator, sample sheets | It doesn't check part sizes or flag a cut that runs too deep. No G-code controller has run a program. |
| DXF sheets | CamCraft 0.34.0, test parts | Tool paths were made and posted for outlines, cut-outs, pockets and grooves. `ENGRAVE` and `VCARVE` layers were not tried. |
| 3D parts (a STEP export, not a Cutwork file) | CamCraft 0.34.0, one test door | See [3D parts in CamCraft](docs/camcraft-3d.md). |

## Not tested

Nothing below has been cut. None of the Biesse items has been recorded as simulated in bSolid either.

**Biesse CIX**
- Grooves, cut as centreline passes
- Saw blade grooves
- V cuts for mitred ends
- Stepped passes and drill pecks (`VTR`)
- Onion skin, with and without the cleanup pass
- Pockets round raised shapes
- V-carving (`ROUT` and ISO) and engraving
- Miterfolds: V-bit, folding head, and saw and folding head
- Kerf bending
- Parts turned 180° or 270° on the sheet

**Other output**
- Beam saw patterns, and importing `saw_parts.csv` into a cutting optimiser
- G-code pecked drilling, tabs, onion skin and each bit change method on a real controller
- The CamCraft tool library on a machine
- Printed nest sheets and labels on a real job

**In SolidCraft**
- 0.14.0 installs. In the app window (SolidCraft 0.77.0), **Machine setup** opened with its saved settings, G-code files were written and **Show cut paths** drew every sheet.
- Writing CIX files with the final 0.14.0 ran only in SolidCraft's command line. Its G-code, CIX and DXF files were byte for byte the same as 0.13.0's on test boards.
- A sign with raised letters made by Sign Maker
- Parts from Workshop's Mesh to Panels
- A Millwork Surfaces wall
- A SlabLabs slice set, dry fitted

## What to test next

1. **0.14.0 on your own setup:** fill in **Machine setup**, run one small job and check the files, report, nest sheet and **Show cut paths**.
2. **Grooves in bSolid:** set **Router diameter** to the real bit, then check an edge-to-edge and a stopped groove wider than it. The passes run down the groove with no tool compensation, so each groove should come out the drawn width, with no rib left between passes.
3. **First G-code cut:** air-cut with Z0 set well above the stock, then cut a small part with a hole and a groove in scrap and measure it.
4. **First 0.13.0 CIX cut:** outlines, holes and grooves in scrap. Measure them.
5. **The rest in bSolid:** V cuts, saw grooves, stepped passes, onion skin, V-carving.
6. **Scrap trials:** V-carve, miterfold and kerf bend, one at a time, to settle depths and material left.

If you try any of these, good or bad, please
[open an issue](https://github.com/ihartred-cpu/solidcraft-cutwork/issues) with the version and the machine.
