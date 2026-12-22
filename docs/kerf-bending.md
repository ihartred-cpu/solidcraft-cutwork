# Kerf bending

A bent part (a bowed door or drawer front, a rounded corner panel with flat legs) is left out by default, because it is made on a form or bought. Turn on **Kerf bent parts** and it is laid flat instead, with cuts (kerfs) across the inside of its bend so the shop can bend it to shape. **This has not been cut on a machine or bent yet: cut and bend a scrap of the same board, with the same settings, before a real part.**

![A rounded corner panel standing up, 18 mm thick with two flat legs, and beside it the same panel as a flat board with thirteen kerfs across the middle, where it bends](images/kerf-bend.png)

*Right: the part as designed. Left: the same part as it is cut, inside face up, modelled here from the plugin's own sizes: thirteen kerfs, 4 mm wide and 15 mm deep in an 18 mm board, only where it bends.*

![A cutting program drawn from its moves: one MDF sheet with two corner panels and two bowed doors, their kerfs in orange running edge to edge, two plain shelves, and every outline in blue](images/kerf-sheet.png)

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
