# DXF for CamCraft and other CAM programs

Set **Post** to `dxf` in **Write machine files**. You get one DXF per nested sheet (or per panel), laid out as
Cutwork nested it, plus the usual nest sheets, labels and report. It holds shapes only: tools, offsets, tabs and
feeds are set in the CAM program.

![A nested sheet as a DXF, one colour per layer](images/dxf-layers.png)

- Units are mm, X along the sheet's length. 0,0 is the middle of the sheet, where CamCraft centres its stock.
- A DXF has no depths, so each layer's name gives one, in mm.
- `report.txt` gives each file's stock size and a line to tick for every layer: operation, side, depth, and
  whether it goes through, in the order to cut them.

| Layer | What it is | How to cut it |
| --- | --- | --- |
| `HOLE_<dia>_D<depth>` | holes | drill, or pocket with a smaller bit |
| `POCKET_D<depth>` | pockets, grooves, rabbets | pocket |
| `ENGRAVE_D<depth>` | cuts too fine for the router | V-bit |
| `VCARVE` | recesses to V-carve | V-carve |
| `INSIDE_D<thickness>` | cut-outs | contour, **inside** the line |
| `OUTSIDE_D<thickness>` | part outlines | contour, **outside** the line, with tabs |

Cut them in that order. Set each contour's side yourself rather than leaving it automatic, and simulate before cutting.

An open groove end is drawn about half a router past the edge of its part, so it cuts clean through. Set
**Router diameter** to the bit you will pocket with.

Edge drilling, underside cuts, mitres and fold lines are not in the DXF. `report.txt` lists them.

## In CamCraft

Tried with CamCraft 0.34.0 on test parts.

1. Make a sheet job the size on the file's `STOCK` line.
2. Import the DXF and do not move it.
3. Add one operation per layer and pick the whole layer. Use a 2D Contour with side set to inside or outside
   (leaving it automatic does not work where grooves cross part outlines), and a 2D Pocket for `POCKET` layers.
4. CamCraft's Drill and Bore need a solid model, so pocket the `HOLE` layers with a bit smaller than the hole.

`ENGRAVE` and `VCARVE` layers have not been tried there.
