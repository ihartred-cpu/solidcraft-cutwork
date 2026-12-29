# G-code

With `post` set to `gcode`, **Write machine files** writes one `.nc` program per sheet (or per panel) in plain G0/G1/G2/G3, for routers such as a Onefinity (Buildbotics or Masso controller), a Masso-driven machine or a GRBL one. It has not cut parts yet: air-cut a program first (Z0 set well above the stock) and look at it in a G-code viewer.

- X0 Y0 is the sheet's corner, X along its length; Z0 is the top of the stock, or the spoilboard with `gcode_z_zero` `bed`. Set **Sheet length** and **Sheet width** to what your machine can cut.
- The tool offset is in the path (no G41/G42): outlines run outside the parts, cut-outs and pocket walls inside. A notch, slot or groove narrower than the router is left out and listed as `NOT CUT`.
- A nested sheet on which nothing can be cut gets no program: `report.txt` and the nest sheet say `NO PROGRAM`, and parts a program does not cut free are marked `NOT CUT OUT`. A groove narrower than `router_dia` is left out, except a case back groove (below).
- A **case back groove** (in a cabinet's side, top or bottom, as wide as its Back is thick, along the front edge and near the back one) narrower than the router is cut with a groove router from `groove_tools` or the tooling file, as tool T11 (the second named is T12, and so on). No other cut uses a groove router in plain G-code.
- On each sheet: holes smaller than the router are drilled first, a drill per size after `M6 Tn` (or `M0`, or not at all, with `gcode_drills`), pecked `peck_depth` at a time; then the router mills larger holes, clears grooves and pockets, cuts the cut-outs, and cuts every outline last with tabs, `pass_depth` (or `gcode_pass_depth`) a pass. With an onion skin, the outlines and cut-outs it applies to stop that far above the spoilboard instead and get no tabs; the cleanup pass, when on, comes last at its own feed. With `gcode_drills` `m6`, the program also calls the first tool (`M6 Tn`) before it starts cutting, so a controller may pause there for it.
- Set **Router diameter** to your bit and **Part spacing** to at least that. The router plunges straight down, so it must be centre cutting.
- Mitred ends (V cuts), edge bores and cuts on the underside are not written; they are listed in `report.txt`.

Its fields (all in mm, feeds in mm/min): `gcode_units` (`mm` or `inch`, for the program only), `gcode_z_zero`, `gcode_feed` (2500), `gcode_plunge_feed` (600), `gcode_rpm` (18000; 0 writes no M3), `gcode_pass_depth` (5, used when `pass_depth` is 0), `gcode_cut_below` (0.5 into the spoilboard), `gcode_safe_z` (10), `gcode_stepover` (40 % of the router), `gcode_direction` (`climb` or `conventional`), `gcode_tabs` (4 a part, fewer on small parts, up to 2 in a cut-out; 0 for none), `gcode_tab_length` (10), `gcode_tab_height` (3), `gcode_drills` (`m6`, `m0` or `skip`).

![A G-code program drawn from its moves: a sheet with five cabinet parts, each outline routed at full depth with small gaps left as tabs, 5 mm holes drilled, larger holes and two pairs of hinge cups milled, and the rapid moves between them](images/gcode-toolpath.png)

*Sheet 1 of a test base cabinet for a 4 × 2.7 ft router with a 1/4 in bit, drawn from the `.nc` file's own moves: small holes drilled first, then hinge cups and larger holes milled, then every outline with four tabs.*
