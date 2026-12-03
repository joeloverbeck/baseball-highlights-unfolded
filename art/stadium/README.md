# Harbor Arcade

[Editable Blender scene](harbor-arcade.blend) · [Game GLB](../../assets/stadium/harbor-arcade.glb) · [Native view](harbor-arcade-native.png)

The Blender scene uses meters. Home plate is at the origin, first base is on positive X, the center-field direction is positive Y, and Z is up. The glTF export maps Blender's forward field direction to Bevy −Z. The named field datums mark the four bases, nine fence stations, both pole tops and both gate jambs.

The blockout follows the [approved measured plan](https://github.com/joeloverbeck/baseball-highlights-unfolded/blob/6a56cc9e73a0df01ea238e157b81001464f6f6f3/art/manager-review/base-stadium/harbor-modeling-plan.png) and [four elevations](https://github.com/joeloverbeck/baseball-highlights-unfolded/blob/6a56cc9e73a0df01ea238e157b81001464f6f6f3/art/manager-review/base-stadium/harbor-turnaround.png). The editable collections separate the grounds, fair wall and poles, stepped stands, and field datums. The wall cap is 10.6 ft, the poles are 49 ft and the home gate is 68 ft across. The +14° right-center station sits 412 ft from home.

## Export from Blender

Run this from the repository root with Blender 5.3.0. The command writes the GLB the game embeds. The export contains the meshes and materials in the GLB buffer.

```sh
blender --background --factory-startup art/stadium/harbor-arcade.blend \
  --python-expr 'import bpy, pathlib; bpy.ops.export_scene.gltf(filepath=str(pathlib.Path("assets/stadium/harbor-arcade.glb").resolve()), export_format="GLB", export_yup=True, export_extras=True)'
```

## Verification

Card-symbol help uses the approved beside-card placement. Escape closes the popup and restores the full view at the current orbit.

Run `cargo test --locked --bin baseball-highlights-unfolded harbor::tests` to load the actual GLB and exercise the missing-scene diagnostic. Run `scripts/native-stadium` for the two-seat opener and the desktop framing and hand checks. The native view is cropped to the field pane of the 1080 × 720 Expert match capture. The full private match frames stay in the smoke output directory.

For camera changes, use the [focused close-zoom replay](../../README.md#repository-checks).

## Threat shelves and Score discs

[Editable Blender scene](threat-shelves.blend) · [Game GLB](../../assets/stadium/threat-shelves.glb)

The Blender file holds modular scenes for the paired home-gate shelves (`Shelf1`–`Shelf3`), swallowtail club pennants (`PennantSF`, `PennantNY`), beveled Score discs (`Disc1B`, `Disc2B`, `Disc3B`, `DiscHR`, `DiscWalk`), focus ring (`DiscHighlight`), and repeated-box ordinal medallions (`Ordinal1`–`Ordinal3`). Export all scenes together with `use_active_scene=False`:

```sh
blender --background --factory-startup art/stadium/threat-shelves.blend \
  --python-expr 'import bpy, pathlib; bpy.ops.export_scene.gltf(filepath=str(pathlib.Path("assets/stadium/threat-shelves.glb").resolve()), export_format="GLB", export_yup=True, export_extras=True, use_active_scene=False)'
```

Run `cargo test --locked --bin baseball-highlights-unfolded shelves::tests` to verify the embedded GLB scene table and missing-scene diagnostic.
