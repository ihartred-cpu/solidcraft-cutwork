# Miterfolds

Boards that meet at a miter in the model (a waterfall end, a boxed post) can be cut as one piece and folded. Turn on **Fold mitered boards** and Cutwork finds them by themselves, lays them out as one flat piece with fold lines, and nests that piece when it fits the sheet. **No fold from Cutwork has been cut on a machine yet: fold a scrap of the same board first.**

- **What is joined.** Two boards whose mitered faces lie on each other in the model (within 0.2 mm, both edges of the miter), of the same material and thickness. Any angle, and boards of different lengths.
- **What stays apart.** Boards stay separate mitered parts when the one piece would be bigger than the sheet inside its edge trim, would overlap itself, would leave two boards too close for the router to cut apart, would turn the grain at the fold, or would need a fold cut from the other face. As many boards as fit are still joined, longest miters first. The report says why each of the others was left.
- **Boxes.** A closed box has one corner that cannot be folded. Its shortest corner is left open, and both its edges stay mitered.
- **Size.** The piece is as big as the outside faces, and it lies inside face up. Holes, grooves and openings land where they were, an opening across a fold as one opening.
- **Sheet sizing.** The piece must fit the sheet as entered, also with automatic sizing.

The nest sheet draws each fold line dashed, then draws the piece by itself with each fold named (F1, F2) and dimensioned from edge to fold to edge.

| Field | Default | |
|---|---|---|
| `miterfold` (**Fold mitered boards**) | off | |
| `miterfold_cut` (**Fold lines**) | `mark` | `mark`: the lines are only drawn. A Biesse CIX carries each as a `GEO` line with no cut on it, for the shop to program. `v-bit`: the V tool cuts them. `folding-head`: a folding head cuts them (unproven). `saw-and-folding-head`: a tilted saw first, then the folding head (unproven). `saw`: the tilted saw alone (unproven). |
| `miterfold_left` (**Material left under folds**) | 0.1 | The skin the piece folds on, for `mark` and `v-bit`. |
| `miterfold_head_left` (**Folding head stops above bottom**) | 0.1 | The same for the folding head. What a shop's daily programs use on 19 mm board. |
| `miterfold_saw_left` (**Folding head stops above bottom**) | 0.1 | The same for the folding head after the saw. From a shop's own program for 19 mm board. |
| `miterfold_saw_only_left` (**Tilting saw stops above bottom**) | 0.2 | The same for the saw alone. From a shop's own program for 19 mm board. |

With `v-bit`, a Biesse CIX cuts each fold with one V-bit pass on the line, before the mitered edges and the outlines, while the sheet is whole. The bit's included angle must match the fold (90° for a square corner). It runs up to 25.4 mm past each end, less where it would cut a part. A fold it cannot cut is listed as `NOT CUT` and the review stops for it. The fold's `v_extra` is not used: the tip stops short of the bottom.

## Folding head

> **Unproven.** The folding head's cuts copy the settings of programs a shop runs every day on 19 mm board, but no file written by Cutwork has been cut. Simulate it, then cut and fold a scrap of the same board, and set **Folding head stops above bottom** from that.

With `folding-head`, a Biesse CIX cuts each fold as a `GEO` line and a `CUT_GEO` with the head named under **Tools** (`fold_tool`, and its `fold_dia`, `fold_width`, `fold_rpm`, `fold_feed`, `fold_passes` and `fold_two_way`). A speed or feed of 0, the default, leaves it to the machine's tool table. `fold_two_way` (**Folding head cuts both ways**) cuts the passes there and back instead of all one way: the shop's programs make four passes one way or six both ways. The folds are cut first, while the sheet is whole and held. Only 90 degree folds, no deeper than half the head's width. The program also has `BTT=0.1`, copied as it was: what it does to the skin is not known. Mitered outer edges are still cut by the V tool.

The head's cut runs out past the end of a fold, as a round blade's does: about 55 mm for a 181.8 mm head in 19 mm board. Its centre also runs up to 50 mm past the end, less where a part is near. If it would still cut into another part, or another board of the same piece, the fold is listed as `NOT CUT`, the review stops, and the report says what **Part spacing** clears it (56 mm there).

## Saw and folding head

> **Unproven.** The cuts copy a shop's own program for 19 mm board, but no file written by Cutwork has been cut. Simulate it, then cut and fold a scrap of the same board.

> **Loose strips.** The two saw cuts free a strip along each fold (about 28 mm wide and 14 mm thick in 19 mm board). All the saw cuts on a sheet come first, so the strips can be taken out at the change to the folding head, once the tools have stopped and the machine is safe to reach into. The program has no stop of its own. If your machine does not pause and guard that change, add a stop or do not run it. The report and the nest sheet say so too.

With `saw-and-folding-head`, a Biesse CIX cuts each fold in three passes: a big saw tilted 45° down each side of the V, then one pass of the folding head down the middle. The saw stops 1.4 mm higher than the head and keeps about 0.3 mm off each finished face, so the head only cleans up. Name both tools under **Tools**: the head as above, and `fold_saw_tool` with its `fold_saw_dia` (300) and `fold_saw_kerf` (3.2). Feeds, speeds and the kerf the machine corrects for come from its own tool table, so `fold_rpm`, `fold_feed`, `fold_passes` and `fold_two_way` are not used.

The saw runs out further than the head: about 83 mm past the end of a fold for a 300 mm blade in 19 mm board, so that much **Part spacing** always clears it. Everything else is as for the folding head alone: 90 degree folds only, folds first, and `NOT CUT` where it would reach another part.

## Saw alone

> **Unproven, with loose strips.** As for the saw and folding head. The strips are a little bigger here (about 29 mm wide and 14.5 mm thick in 19 mm board) and there is no change to the folding head to take them out at: do it before the next tool starts, once the machine is safe to reach into.

With `saw`, a Biesse CIX cuts each fold with the tilted saw and nothing else, for a shop without a folding head. The two 45° cuts meet on the fold line and stop 0.2 mm above the bottom. Only `fold_saw_tool`, `fold_saw_dia` and `fold_saw_kerf` are needed. On a fold that runs across the sheet, check in the simulation that the blade leans the right way: the program it copies has its fold along the sheet's length.

## Room round the piece

The router spacing is not enough for a V. In 19 mm board a 90° V is 19 mm wide each side of its line at the top, and it runs past the ends of the piece. With `v-bit`, `folding-head`, `saw-and-folding-head` and `saw` Cutwork checks the parts beside it. With `mark` it can't, because it doesn't know the tool, so set **Part spacing** for it or run the piece on its own.

Plain G-code never cuts folds. A miterfold can't be modeled as one bent body: model it as separate boards.
