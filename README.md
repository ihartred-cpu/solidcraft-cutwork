# Cutwork

**Turn a SolidCraft cabinet design into cut sheets.** Cutwork takes the boards out of your model, nests them
on sheets, and writes the files your router runs: G-code or Biesse CIX, with a nest sheet for the operator and
a label for every part. It can also write DXF sheets for another CAM program.

![Three cabinets with their boards nested on sheets beside them, and below, a nest sheet, a cutting program and part labels](docs/images/hero.jpg)

*The G-code picture is from a second test cabinet.*

## What it does

- **Flattens the boards.** Finds each board in the design, lays it down, and reads its holes, grooves, rabbets,
  pockets and mitred ends from its shape.
- **Cuts sign work.** Pick a face to V-carve its lettering in 3 axes (as `ROUT` paths or ISO lines on a
  Biesse). Fine shallow numbers and lines are engraved with the V-bit on their own, and pockets are cleared round
  raised letters. See [V-carving and engraving](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/v-carving.md), and how to cut a
  [raised-letter sign](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/v-carving.md#raised-letter-signs).
- **Nests them on sheets.** Groups boards by material and thickness and keeps the grain running the right way.
  Curved and angled parts tuck into each other.
- **Shows you the sheets.** Draws them beside the model, with a copy of every part where it will be cut.
- **Uses up offcuts.** List your leftover pieces and it fills them first, each with its own program and labels.
- **Writes the machine files.** One program per sheet, for a G-code router or a Biesse Rover. For a beam saw, it
  makes rip patterns instead. For another CAM program, it writes each sheet as a DXF.
- **Prints the paperwork.** A nest sheet per program, a label per part, and a report of anything it left out.
- **Stops before a bad cut.** If a part doesn't fit or a cut can't be made, it tells you before it writes a file.
  It also reads each program back for [safety problems](docs/safety.md), and says what it could not check.

It works best with [Woodwork](https://workshop.solidcraft.io/plugin/tomasdjo/woodwork), SolidCraft's free cabinet
plugin, because Woodwork names each part and Cutwork reads the grain and edge banding from those names. Any other
flat board of even thickness works too.

It also cuts parts from [SlabLabs](https://github.com/GcodeGearHead/SlabLabs), a plugin that slices a solid into
flat, interlocking parts. [How to use the two together](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/slablabs.md).

> **Before you cut:** the Biesse CIX has cut outlines and holes on a real Rover. The G-code, grooves, V cuts, saw
> cuts, miterfolds, kerf bending, V-carving, engraving and the DXF and CamCraft files have **not** been run on a machine yet. Check every new kind of job in a viewer or bSolid, and air-cut it first.
> Small CIX test programs from 0.15.1, including grooves, saw cuts, V-carving and miterfolds, have passed bSolid's
> simulation. They have not been cut ([details](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/TESTING.md)).
> **Release 0.14.1 and earlier can plunge too steeply in CIX files on small, curved or carved parts.**
> [What it can't do yet](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/limits.md)
>
> The G-code is written for LinuxCNC, Buildbotics (Onefinity), Masso, Mach3, Mach4 and GRBL. None of them has cut
> with it yet. A program that needs more than one bit is not written until you choose how bit changes work:
> see [G-code bit changes](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/gcode.md#bit-changes).

## Install

Install **Cutwork** from the SolidCraft Workshop, or download `cutwork-<version>.zip` from the
[latest release](https://github.com/ihartred-cpu/solidcraft-cutwork/releases/latest) and use **Preferences > Plugins >
Install plugin…**. When it asks for an **output** folder, pick where you want the machine files to go.

**Coming from Layflat Nest?** This is the same plugin under a new name, and SolidCraft sees it as a new one. Remove
Layflat Nest, install Cutwork, and choose the same output folder: your saved `tooling.json` still works: turn on **Use
tooling file** in **Machine setup**. Settings you typed into the old forms need typing in again.

## From design to cut sheets

Everything is in the **Cutwork** dropdown on the ribbon.

![The open Cutwork menu, from Section body to Show cut paths](docs/images/menu.png)

1. **Look at the nest.** Run **Nest parts onto sheets in the model** and set your sheet size, edge trim and part
   spacing. The sheets appear beside the model.
2. **Clear it.** Undo, or delete the `NEST` bodies and sketches, before you nest again.
3. **Set up your machine, once.** Run **Machine setup** (see [Set up your tools](docs/tools.md)): your router's
   diameter (measure the bit), tool names and, for G-code, **G-code bit changes** (without it, a program that needs a second bit is not written).
   **Save setup** remembers it on this computer.
4. **Write the files.** Run **Write machine files** and choose G-code, Biesse CIX or DXF. To see every sheet's cuts as
   coloured solids first, tick **Show cut paths**, then run **Cutwork > Show cut paths**.
5. **Read the review.** If anything needs a look, it stops and lists it with a short code. Type the code into
   **Review code** to go ahead.
6. **Check and cut.** Open `report.txt` first, then print `nest_sheets.html` and `labels.html` from a browser.

Sheets start at 4 × 8 ft. Part spacing must be at least your router's diameter.

![A cabinet, its two nested sheets, and beside them the same sheets with their cuts drawn](docs/images/cut-paths.png)

*A cabinet, its parts nested on two sheets, and **Show cut paths** of the same job.*

![The Machine setup form, with fields for the router, the groove routers and the V-bit](docs/images/machine-setup.png)

***Machine setup** holds your tools and settings.*

## More than boxes

| | |
|---|---|
| ![Tapered panels nested end for end](docs/images/true-shape.png) | ![A curved corner panel, and the same panel flat with kerfs across the bend](docs/images/kerf-bend.png) |
| **Shaped parts** are nested by their real outline. | **Bent parts** can be laid flat with kerfs, so you can bend them to shape. |
| ![A nest sheet with a top and two end panels laid out as one piece, with two dashed fold lines and the distances between them](docs/images/miterfold.png) | ![A beam saw pattern with its cuts in order](docs/images/saw-pattern.png) |
| **Mitered boards** can be laid out as one piece and folded. | **Beam saws** get rip patterns with every cut numbered. |

## Signs

![Two signs: EXIT in raised letters on birch plywood, and SHOP V-carved into MDF](docs/images/signs.jpg)

**Raised letters** (top, plywood) are pocketed round with the router. **V-carving** (bottom, MDF) cuts the lettering
of a face you pick with a V-bit.

*Rendered in Blender from the G-code Cutwork wrote for two test signs. Neither has been cut.*

## Section body

**Section body** splits a thick top or block into boards, along lines you draw in a sketch, and slices a solid
shape into layers.

![A bench top with three lines drawn over it, and the four boards it is cut into](docs/images/section-body.png)

## With CamCraft

[CamCraft](https://github.com/NeoTech/Camcraft) is a free, open-source CAM program. Cutwork can hand it:

- **Nested sheets.** Set **Post** to `dxf` and make the tool paths in CamCraft. See [DXF](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/dxf.md).
- **Your tools.** Turn on **Save CamCraft tool library** in **Machine setup** and import `cutwork.camtools`. Set the real tool lengths
  there before you cut. See [Tooling file](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/commands.md#tooling-file).
- **Your tool library.** Or keep your bits in CamCraft and name its `.camtools` file under **CamCraft library to
  read** in **Machine setup**: the router, groove router and V-bit sizes come from it.
- **G-code to check.** With G-code drilling set to `m6`, Cutwork's programs load in CamCraft's simulator.
- **3D parts.** Cutwork cuts flat work. For a carved or curved surface, export a STEP file and use CamCraft, no
  Cutwork needed. See [3D parts in CamCraft](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/camcraft-3d.md).

![A nested sheet as a DXF, with holes, grooves, a cut-out and part outlines each on its own layer](docs/images/dxf-layers.png)

*A DXF from Cutwork, drawn from the file.* Tried with CamCraft 0.34.0 on test parts. Nothing made this way has been cut.

## Guides

- [Commands and settings](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/commands.md): every field, the
  review, sheet sizing and the tooling file.
- [G-code](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/gcode.md): zero, feeds, tabs and drills.
- [DXF](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/dxf.md): nested sheets for CamCraft or another CAM program.
- [3D parts in CamCraft](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/camcraft-3d.md): carved doors and other curved surfaces.
- [Biesse CIX](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/biesse-cix.md): tool names, worklists and
  what has been proven on a machine.
- [Beam saw](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/beam-saw.md): rip patterns and cut lists.
- [Miterfolds](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/miterfolds.md): boards that meet at a
  miter cut as one piece and folded, when it fits the sheet.
- [V-carving and engraving](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/v-carving.md): lettering,
  logos and fine lines with a V-bit.
- [Kerf bending](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/kerf-bending.md): settings, and why to try a
  scrap first.
- [Safety checks](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/safety.md): what is read back before
  anything is written, and the limits to enter.
- [What it can't do yet](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/limits.md)
- [Testing](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/TESTING.md): what has been cut, what has only been simulated, and what to test next.
- [Working on the code](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/docs/building.md): building it, and the
  output fields for scripts.

If you cut something with it, good or bad, please
[open an issue](https://github.com/ihartred-cpu/solidcraft-cutwork/issues) and say which machine. That helps most.

## License

[MIT](https://github.com/ihartred-cpu/solidcraft-cutwork/blob/main/LICENSE). This is an independent project. It isn't made or
endorsed by SolidCraft, Biesse, Woodwork or CamCraft.
