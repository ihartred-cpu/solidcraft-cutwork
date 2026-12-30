# Testing

What has been cut, what has only been simulated, and what hasn't been tried. As of 30 December 2026, version 0.17.0.

The automated tests check the files Cutwork writes. They don't prove a machine cuts them right.
If something isn't listed as cut, treat it as never cut: simulate it, air-cut it, then try scrap.

## Cut on a machine

| What | Notes |
|---|---|
| Biesse CIX part outlines and bores | On a Biesse Rover, from files written by an early version (0.2.1). The CIX writer has changed a lot since, including the cut order, and no file from the current version has been cut. |

## Tried in SolidCraft, not cut

| What | Version | Limits |
|---|---|---|
| Installing, **Machine setup**, writing G-code files, **Show cut paths** on every sheet | 0.14.0, app window (SolidCraft 0.77.0) | Not cut. |
| Installing and running | 0.14.1, app window | Not cut. |
| Writing CIX and G-code files | 0.15.1, SolidCraft's command line | The files were read back. None was simulated or cut. |
| The safety checks, passing and refusing test boards | 0.15.1, SolidCraft's command line | Not compared with a real machine's travel or tool data, or with a real job. |
| **Tool positions**, the **V-bit** tick and the warning about too many tools | 0.17.0, SolidCraft's command line | Boxes showing and hiding was not seen in the app window. |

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
- The ramps into short cuts (round small cut-outs, short pocket passes, deep V-bit starts)
- Saw blade grooves
- V cuts for mitred ends
- Stepped passes and drill pecks (`VTR`)
- Onion skin, with and without the cleanup pass
- Pockets round raised shapes
- V-carving (`ROUT` and ISO) and engraving
- Miterfolds: V-bit, folding head, and saw and folding head
- Kerf bending
- Parts turned 180° or 270° on the sheet
- Cut-outs: rectangular, shaped, and round holes over 35 mm routed round their edge

**Other output**
- Beam saw patterns, and importing `saw_parts.csv` into a cutting optimiser
- G-code pecked drilling, tabs, onion skin and each bit change method on a real controller
- The CamCraft tool library on a machine
- Printed nest sheets and labels on a real job
- Cutting from an offcut: loading it, holding it on the table and the 12.7 mm edge trim. Offcut jobs have only been run in SolidCraft's command line.

**Parts from other plugins**
- A sign with raised letters made by Sign Maker
- Parts from Workshop's Mesh to Panels
- A Millwork Surfaces wall
- A SlabLabs slice set, dry fitted

## How you can help

Try things in this order, and stop at the first one that looks wrong.

1. **Write files for one small job.** Fill in **Machine setup**, then check the report, the nest sheet and **Show cut paths**. Nothing moves yet.
2. **Simulate them** in bSolid (CIX) or your controller's preview (G-code). Worth a look: a groove wider than your router bit should come out the drawn width with no rib left in it, and a cut-out should be cut once, round its edge.
3. **Air-cut**, with Z0 set well above the stock.
4. **Cut scrap:** a small part with a hole, a groove and a cut-out. Turn on the onion skin so the cut-out's middle stays put. Measure it.
5. **Then one thing at a time:** stepped passes, saw grooves, V cuts, V-carving, miterfold, kerf bend.

Good or bad, please [open an issue](https://github.com/ihartred-cpu/solidcraft-cutwork/issues) and say:
- the Cutwork version, your machine and controller, and which post you used;
- how far you got: simulated, air-cut or cut;
- what happened, with measurements, and `report.txt` if you can share it.
