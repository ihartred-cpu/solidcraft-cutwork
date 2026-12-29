# Biesse CIX

With `post` set to `biesse-cix`, **Write machine files** writes one Biesse CIX program per sheet (or per panel) for a Biesse Rover, and a worklist that loads them in order. This output has cut parts on a Rover (see [CIX conventions](building.md#output-fields)); check each new kind of job in bSuite / bSolid first.

- Set `router_tool` and every other tool name to your machine's tool table. With no router name, the `ROUT` macros carry no `TNM`.
- Bores are the Rover's own `BG` macros, routing is `ROUT`. With `pass_depth` or `peck_depth` set, the post writes the macro's own pass count (`VTR`) and lets the machine step down, rather than writing each pass itself. Stepped passes have not been cut on a machine yet: check them in bSolid.
- With an onion skin, a skinned `ROUT` goes to the board's thickness less the skin (not 0.127 below). With the cleanup on, a second `ROUT` round each skinned path, at full depth in one pass (no `VTR`), comes once the skinned parts are cut, before the larger ones without a skin. Its feed is the tool's own. Not yet cut on a machine: check the depths in bSolid.
- With a saw blade named, straight edge-to-edge grooves are sawn (see [how it nests and cuts](commands.md#how-it-nests-and-cuts)).
- `worklist`, default `bwkl`: `bwkl` writes a bSuite worklist and `wlist` the Rover's own format, each loading every CIX in order; `none` writes none.
- `worklist_folder`, default `C:/WNC/home/d_xnc/P_P/` (bSuite's usual program folder): where the CIX files will sit on the machine's PC. Each worklist item points there.
- Order on a sheet: every hole, then every groove for the saw or a smaller bit, then the main router's work, then V cuts, then outlines. The saw-and-head fold cuts still come first.
- A groove at least 0.2 mm wider than its bit, and no more than 1.75 bits wide, is cut as a closed loop with the machine's own tool offset (`CRC` 2), so a reground bit still cuts the drawn width. Narrower and wider grooves, and rabbets, are cut on the line by the diameter you type. Not yet cut on a machine: check the grooves in bSolid.

Programs written by the first public version of this plugin (0.2.0, under its old name) mirror the layout and cut outlines on the inside of the parts. Don't run them.
