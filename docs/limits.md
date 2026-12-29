# What it can't do yet

**G-code.** Not yet cut on a machine: air-cut first. V cuts, edge bores and underside cuts are not written, only listed.

**DXF and CamCraft.** Not yet cut. A DXF holds no depths, sides or feeds: you set them in the CAM program from the layer names and `report.txt`. Edge bores, underside cuts and mitres are not in it. CamCraft's simulator does not check part sizes, and does not flag a cut that runs too deep. More in [DXF](dxf.md).

**Biesse CIX post.** The format is matched to programs that cut parts on a Biesse Rover, and 0.2.1's files have cut outlines and bores on it (see [CIX conventions](building.md#output-fields)). Still to prove:

- **Grooves** (cut as centreline passes), **V cuts** and **stepped passes and pecks** (`VTR`) have not been cut on a machine yet.
- **V cuts come before the outlines**, while the sheet holds the parts. They go right through, so a part mitred on every side comes loose at its last V cut; `report.txt` lists it. Only straight mitred edges are V-cut; a curved one is not.
- **Parts turned 180° or 270°** on the sheet (only true-shape nesting does this) have not been checked in the CIX output.
- **Edge bores and underside cuts are not written at all.** They are listed in `report.txt` and must be done another way.
- **Countersinks** are not cut, only the hole under them.
- Another machine may be set up with a different origin or corner. If your parts come out mirrored or cut on the wrong side, compare with a CIX your machine already runs well.

**Nesting**
- Parts are not nested inside another part's cut-outs.
- True-shape nesting fills notches 25 mm deep or less (finger joint teeth), so nothing is nested into them. A part that is still complicated but nearly fills its hull is nested as its hull.
- True-shape nesting thins curved outlines by up to 0.25 mm for speed and adds that much to the gap. Each layout is checked for clearance before it is used; if the check fails it falls back to boxes, with a warning.
- Every material is treated as grained, so in practice parts keep their grain along the sheet and `rotate` rarely turns anything.

**Flattening**
- Grooves, slots and mortises in a board's edge are not cut, only warned about. A cut that runs out of the edge but is not a rectangle keeps the router's round corners at the edge, with a warning.
- A board with grooves or rabbets on both faces (a tongue, a tenon, a partition dadoed on both sides) gets only the ones on the face that is up, with a warning.
- When only one face of a drawer side has a groove, `auto` puts the groove side up and warns. Use `face_up` or **Faces up** if you want the other side.
- Grain and edge banding are taken from Woodwork's part names. Bodies from elsewhere get their grain along their longest side and no banding.
- A cabinet pasted as an instance and turned another way from the first is told apart by where its boards lie. Where that can't be told, its front edges are left unbanded rather than banded on the wrong edge.
- SolidCraft limits how big a mesh a plugin may read. Very detailed curved bodies (sculpted or textured tops) are meshed coarser than `tolerance` to fit, with a warning saying how coarse; an imported mesh body over the limit is listed as failed: use Reduce Mesh on it first.
- Woodwork's settings (sheet size, router) can't be read by a plugin, so they are inputs here.

**V-carving**
- Not yet run on a machine or opened in bSolid, as native `ROUT` or as ISO lines. More in [V-carving](v-carving.md#limits).

**Kerf bending**
- Not yet cut or bent for real. The flat length is the outside face's; how much a board stretches or shrinks as it bends is found on a scrap.
- **Nest parts onto sheets in the model** keeps a kerfed part's place on its sheet but can't draw a flat copy of it.

**SlabLabs parts**
- The sliced body, working copies and older outputs are found by name and place, because SolidCraft doesn't tell a plugin what is hidden. A body you hid yourself is still laid flat: leave it out with **Name contains**.
- Dogbones are cut only in slots: narrow, square-bottomed notches open to an edge. Angled slots (from a slice set turned off square) are not recognised yet and stay square.
- The chain has been tested on a model built to match SlabLabs' output, not on a physical dry fit.

**Paperwork**
- The nest sheet and label layouts (Letter landscape sheets, 2 × 2 in labels, sizes given length first along the grain, sheet origin lower left, program number = CIX file name) are a first pass and may change.
