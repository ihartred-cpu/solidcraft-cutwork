# 3D parts in CamCraft (carved doors, signs, shaped parts)

Cutwork cuts flat work. For a curved surface, use [CamCraft](https://github.com/NeoTech/Camcraft). No plugin is needed: the part goes over as a STEP file.

Tried once, headless, with SolidCraft 0.71.0 and CamCraft 0.34.0 on a test door (450 x 600 x 19 mm, a shallow dish and three flutes). **Nothing has been cut.** The CamCraft window itself was not tried.

1. In SolidCraft, export **one body per file** as STEP (`file.export_step` with `bodies`).
2. Import it in CamCraft. Lay it on the carved face, carved side up (G17).
3. Fit the stock to the part with no margin. Put the work origin on the top, front-left corner. Start from a blank already cut to the door's size: this route does not cut the outline.
4. Rough first. 3D Pocket, 6 mm end mill: stepdown 1.5, stepover 2.4, leave 0.5, feed 800, plunge 150.
5. Finish twice. 3D Finish, 1/4 in ball nose: stepover 0.6, feed 900, plunge 150, ramp entry on. Run it at 0 degrees, then again at 90.
6. Run Verify and read every finding. Do not post past a blocking one.
7. Post one program per tool (Grbl 1.1 refuses a tool change on the Shapeoko 5 Pro).

On the test door: no gouges, three programs posted, about 29 + 67 + 52 minutes (CamCraft's estimate, without acceleration).

These are cautious starting numbers, not proven ones. Set feeds and spindle speed for your material and machine.

![The test door in CamCraft's simulation, seen from above; orange marks are material the finish left](images/camcraft-3d.png)

*Orange is what the finish passes left uncut on the test door.*

## What does not work

- **A design with several bodies:** `.sc` import is refused. A STEP of several bodies imports as one lump.
- **The finish still leaves small spots uncut** (CamCraft reports them; up to 3 mm deep at the flute ends and walls). One finish pass leaves whole strips. Plan on hand work, and look at the simulation first.
- **Vertical flute ends** can't be made square with a ball nose.
- **Scallop warnings** (up to 0.45 mm) remain at this stepover: sand it.
- **Flute length:** the 1/4 in ball nose reaches 22 mm. Deeper parts need a longer tool.
- **Biesse:** CamCraft has no Biesse or CIX output that we found. Keep Biesse work in Cutwork.
- **Not tried:** a real Woodwork or Sign Maker part, lettering, mesh textures, any real machine.
