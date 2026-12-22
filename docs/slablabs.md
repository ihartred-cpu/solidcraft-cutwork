# SlabLabs slices

[SlabLabs](https://github.com/GcodeGearHead/SlabLabs) is a separate SolidCraft plugin that slices a solid or mesh into flat parts: a single stack (optionally dowelled) or two interlocking sets joined with half-laps. It nests for a laser and writes DXF, SVG or PDF, but has no CNC post. Cutwork can take its parts from there to G-code or CIX for a router.

Section body and SlabLabs do different jobs. Section body splits a body along lines you draw, as for a worktop cut into boards, or layers for stacking. SlabLabs slices a whole shape into plates and cuts the joints between them.

**Running the chain**

1. Install SlabLabs (it needs SolidCraft 0.55 or later and **Max plugin host calls** of at least 5,000 in Preferences › Plugins).
2. In SlabLabs, under **Manufacturing**, set **Kerf handling** to **External**. Cutwork's posts already route outside each outline, so a kerf offset from SlabLabs as well would make every part and slot loose by that much. Set the stock thickness to the sheet you will cut.
3. Run SlabLabs with its file outputs off (the editable sheet layout can stay on or off). It makes a `SlabLabs Output` component holding the slices `A-1`, `A-2` ... `B-1` ...
4. Run **Nest panels on sheets** to see the layout and the review, then **Write machine files**. Use **Name contains** if the design holds other bodies you don't want cut.
5. Set **Part spacing** (or the tooling file's router) to the bit that will cut the slots. A slot narrower than that router can't be cut, and stops the files (see [Review before writing](commands.md#review-before-writing)).

**What happens to SlabLabs parts**

- Only the newest `SlabLabs Output` is cut. SlabLabs hides the body it sliced, and "Generate as new" hides earlier outputs, but SolidCraft doesn't tell a plugin what is hidden. So the sliced body (the solid round the middle of the slices), any `SlabLabs working copy` and older `SlabLabs Output (n)` components are left out by name and place, and listed in the result.
- Slices have no grain rule and no edge banding, so they turn freely to fit the sheet.
- **Dogbones.** A router can't cut a square inside corner. Cut as drawn, a half-lap slot keeps a radius the size of the bit at its bottom, and the mating part stops short. `dogbones` (**Dogbones in slots**), default `slablabs`, cuts a round relief, just bigger than the router, into both inner corners of each slot. `all` does this for any part's slots (narrow notches no wider than 2.5 times the stock), and `off` leaves them square, with a warning for each slotted part.
- **Slot check.** Each slot is checked against the router: one narrower than the router is critical, and one narrower than the stock it takes is a warning (the mating part won't go in without force).
- SlabLabs' own insertion-path checks and printable assembly guide still apply. Cutwork doesn't repeat them, so build from SlabLabs' guide and use the part labels to match.
