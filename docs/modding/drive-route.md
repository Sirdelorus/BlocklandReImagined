# Draft a drive route from a recording

Save one continuous run as UTF-8 JSON in travel order. Use engine world
coordinates `[x, y, z]` with Y up. Include wheel contact on every sample
when available. For example, save this as `run.json`.

```json
[
  {"xyz": [0, 0, 0], "grounded": true},
  {"xyz": [4, 0, 0], "grounded": true},
  {"xyz": [8, 0, 0], "grounded": true},
  {"xyz": [8, 0, 8], "grounded": true},
  {"xyz": [16, 2, 8], "grounded": true}
]
```

```sh
python tools/drive_route.py run.json > draft.json
```

Plain points such as `[[0,0,0],[8,0,0],[8,0,8]]` also work. Without
contact data the tool treats the entire run as one section. Check for
gaps yourself. Keep different vehicles, resets and teleports in separate
files.

For an existing probe log, use `python tools/drive_route.py run.log --driver 8 > draft.json`.
This selects numeric driver 8 from `F<tick> racing` JSON frames. It uses
the mounted player's recorded `xyz` and any-wheel contact flag `on`.
Check the height against the road surface. The player position can be
above it, and the final racing sample can precede the finish.

## Review before use

The output is an ordered array of sections. Each road has a `start`
and an array of `directions`. The example starts at the origin and
the first direction is

```json
{"at": [8,0,0], "exit": [8,0,8], "lookahead": [[16,2,8]]}
```

- The tool compares each sample with the same fraction of distance along
  a proposed straight segment in 3D. Lower `--tolerance` from the default
  0.5 world units to retain finer bends. Inspect clearances between samples,
  particularly at crossings, crests and inside corners.
- Each `airborne` section keeps the observed flight for review. Directions
  end before it and restart from the next contact. Even a short bounce
  can cause this split. Inspect both ends before joining the roads. A
  contact change alone cannot locate a lip or establish a safe landing.
  Only for a verified straight jump, set `launch` manually at the actual
  lip and place `at` on the receiving road with room to stop. On the
  preceding direction, use that lip as `next_launch` and that receiving
  point as `exit` so the driver can prepare for the jump.
- After edits, update `exit` to the next point and `lookahead` to at most
  three consecutive points beyond it. Omit both at a stopping destination.
  Supply one direction at a time through the mode's
  [drive objective](bot-objectives.md#drive-a-vehicle-to-a-place).
  The mode still owns vehicle selection, observed progress and the finish.
  Test the route under the usual driving and collision rules.
