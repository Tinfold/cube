# cube

A 3D spinning cube for the terminal, in Rust with [ratatui](https://ratatui.rs).

Not a braille wireframe — it's a small software rasterizer: perspective
projection, backface culling, a z-buffer, and per-face lighting, drawn with
half-block characters so each cell holds two near-square pixels.

```
cargo run --release
```

## Controls

| Key | |
| --- | --- |
| drag (mouse) | grab and spin it; release to flick |
| scroll / `shift`+`↑``↓` | zoom |
| `←` `→` `↑` `↓` | nudge by hand |
| `space` | pause / resume |
| `+` `-` | spin faster / slower |
| `w` | wireframe |
| `e` | face outlines |
| `c` | cycle palette |
| `r` | reset |
| `q` / `esc` | quit |

Needs a truecolor terminal for the shading to look right.

## How it works

| File | |
| --- | --- |
| `src/math.rs` | `Vec3` / `Mat3` — dot, cross, rotations |
| `src/raster.rs` | framebuffer, z-buffered triangle fill and line draw, tonemap |
| `src/cube.rs` | geometry, palettes, projection, lighting |
| `src/app.rs` | state, input, and the ratatui widget that blits pixels to cells |

The camera sits on +z looking toward −z; each frame the eight corners are
rotated, projected with `focal / (distance − z)`, and the six faces are culled
against the view vector and filled as two triangles each. Face colour comes
from ambient + a two-light diffuse term + a Blinn-Phong glint, with brightness
past 1.0 rolling toward white instead of clipping a channel.

The cube is auto-sized to the viewport using the bounding sphere's
tangent-cone radius, `r / sqrt(d² − r²)`, so it fills the frame without ever
clipping the border, at any orientation.

Rotation is applied by pre-multiplying, which keeps the rotation axes pinned to
the screen — dragging right always spins the cube rightward, however it happens
to be oriented at the time.

## Tests

```
cargo test
```

36 tests covering the math, the rasterizer's fill/depth/clipping rules, the
projection (silhouette stays in frame at every angle, near face wins the depth
test, camera-facing faces are lit), and input handling.
