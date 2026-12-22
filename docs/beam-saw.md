# Beam saw

With `cut_by` set to `saw`, **Nest panels on sheets** and **Write machine files** lay each sheet out for a beam saw instead of the router: straight cuts right across the sheet or the piece cut from it. Rips come first, then cross-cuts across each strip, then recuts that split a piece into parts of the same width. Parts are a kerf apart and each is cut to its box; a shaped part is listed with a warning, to be shaped after the saw.

- `kerf` (**Beam saw kerf**), default 4.4: the blade's cut width, mm. It is separate from `saw_kerf`, the CNC's groove saw.
- `margin` (**Edge trim**) is cut off the two edges the saw starts from.
- `saw_levels`, default 3: rip, cross-cut, recut. 4 also trims a part narrower than the piece it is stacked in, which fills sheets better but takes more handling.
- `first_cut`, default `auto`: which way the rips run, `along` the sheet, `across` it, or whichever uses fewer sheets.

**Write machine files** then writes, for each sheet, a saw pattern in `nest_sheets.html` with every cut numbered in order, and `saw_cuts.csv` (every cut, its level and size) and `saw_parts.csv` (one row a part, for a cutting optimiser's import). The router no longer cuts the sheets, so the spacing check is skipped, and a post that writes programs writes one per part, for its drilling and shaping after the saw.

![A beam saw pattern for a 96 × 48 in sheet: four red rips across the sheet, blue cross-cuts and green recuts, each part numbered, the cut sequence in order, and the parts table](images/saw-pattern.png)

*The saw pattern for the same test cabinet's 18 mm parts: rip 1, then its cross-cuts 1.1 and 1.2, and so on. Every cut runs edge to edge of its piece.*
