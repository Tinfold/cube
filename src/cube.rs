//! Cube geometry, lighting and the projection that lands it on the pixel grid.

use crate::math::{Mat3, Vec3, vec3};
use crate::raster::{Framebuffer, Rgb, Vertex};

/// Unit cube centred on the origin, corners at ±1.
const CORNERS: [Vec3; 8] = [
    vec3(-1.0, -1.0, -1.0),
    vec3(1.0, -1.0, -1.0),
    vec3(1.0, 1.0, -1.0),
    vec3(-1.0, 1.0, -1.0),
    vec3(-1.0, -1.0, 1.0),
    vec3(1.0, -1.0, 1.0),
    vec3(1.0, 1.0, 1.0),
    vec3(-1.0, 1.0, 1.0),
];

/// Faces as corner indices, wound counter-clockwise seen from outside.
const FACES: [[usize; 4]; 6] = [
    [4, 5, 6, 7], // +z front
    [1, 0, 3, 2], // -z back
    [5, 1, 2, 6], // +x right
    [0, 4, 7, 3], // -x left
    [3, 7, 6, 2], // +y top
    [0, 1, 5, 4], // -y bottom
];

const EDGES: [(usize, usize); 12] = [
    (0, 1),
    (1, 2),
    (2, 3),
    (3, 0), // back ring
    (4, 5),
    (5, 6),
    (6, 7),
    (7, 4), // front ring
    (0, 4),
    (1, 5),
    (2, 6),
    (3, 7), // connectors
];

/// Named face palettes, cycled with `c`.
pub struct Palette {
    pub name: &'static str,
    pub faces: [Rgb; 6],
}

pub const PALETTES: [Palette; 4] = [
    Palette {
        name: "prism",
        faces: [
            Rgb(255, 92, 87),
            Rgb(255, 181, 71),
            Rgb(90, 214, 143),
            Rgb(87, 173, 255),
            Rgb(186, 128, 255),
            Rgb(255, 121, 198),
        ],
    },
    Palette {
        name: "ember",
        faces: [
            Rgb(255, 138, 48),
            Rgb(232, 74, 39),
            Rgb(255, 196, 84),
            Rgb(178, 40, 60),
            Rgb(255, 233, 160),
            Rgb(126, 30, 58),
        ],
    },
    Palette {
        name: "ocean",
        faces: [
            Rgb(46, 196, 214),
            Rgb(28, 122, 196),
            Rgb(120, 226, 200),
            Rgb(20, 72, 148),
            Rgb(180, 244, 236),
            Rgb(14, 44, 96),
        ],
    },
    Palette {
        name: "mono",
        faces: [
            Rgb(236, 236, 236),
            Rgb(196, 196, 196),
            Rgb(216, 216, 216),
            Rgb(160, 160, 160),
            Rgb(246, 246, 246),
            Rgb(130, 130, 130),
        ],
    },
];

/// Key light direction (toward the light) and a dim fill from the other side.
const KEY_LIGHT: Vec3 = vec3(-0.45, 0.72, 0.65);
const FILL_LIGHT: Vec3 = vec3(0.6, -0.3, 0.4);
/// Enough ambient that a face turned away still reads as its own colour
/// rather than collapsing into the background.
const AMBIENT: f32 = 0.34;

pub struct Camera {
    /// Distance from the eye to the cube's centre, in cube units.
    pub distance: f32,
    /// Field-of-view scale; larger means a longer lens (less perspective).
    pub focal: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            distance: 4.2,
            focal: 1.9,
        }
    }
}

pub struct RenderOptions {
    pub palette: usize,
    pub wireframe_only: bool,
    pub show_edges: bool,
    /// Extra shrink/grow applied to the fitted size (1.0 = fill the viewport).
    pub zoom: f32,
}

/// Project a rotated cube into `fb`, shading each visible face.
pub fn render(fb: &mut Framebuffer, rotation: Mat3, camera: &Camera, opts: &RenderOptions) {
    let (w, h) = (fb.width() as f32, fb.height() as f32);
    if w < 2.0 || h < 2.0 {
        return;
    }
    let (cx, cy) = (w * 0.5, h * 0.5);

    // Size the cube so it clears the viewport at *any* orientation. Its
    // corners sit at radius sqrt(3); the widest that bounding sphere can ever
    // project to is its tangent-cone radius, r / sqrt(d^2 - r^2) -- noticeably
    // tighter than assuming a corner sits at both max offset and min depth.
    let radius = 3.0f32.sqrt();
    let d2 = camera.distance * camera.distance;
    let silhouette = radius / (d2 - radius * radius).max(0.01).sqrt();
    // The margin covers the outline stroke, which reaches a pixel past the
    // corners it joins, and keeps the silhouette off the surrounding border.
    let fit = (w.min(h) * 0.5) * 0.95 / (camera.focal * silhouette);
    let scale = fit * opts.zoom;

    let world: Vec<Vec3> = CORNERS.iter().map(|&c| rotation.apply(c)).collect();
    let screen: Vec<Vertex> = world
        .iter()
        .map(|&p| {
            let depth = (camera.distance - p.z).max(0.05);
            let k = camera.focal * scale / depth;
            Vertex {
                x: cx + p.x * k,
                y: cy - p.y * k,
                inv_z: 1.0 / depth,
            }
        })
        .collect();

    let palette = &PALETTES[opts.palette % PALETTES.len()];
    let key = KEY_LIGHT.normalize();
    let fill = FILL_LIGHT.normalize();
    let eye = vec3(0.0, 0.0, camera.distance);

    for (i, face) in FACES.iter().enumerate() {
        let center = (world[face[0]] + world[face[1]] + world[face[2]] + world[face[3]]) * 0.25;
        let normal = (world[face[1]] - world[face[0]])
            .cross(world[face[3]] - world[face[0]])
            .normalize();

        // Backface cull: skip faces whose outward normal points away from us.
        let view = (center - eye).normalize();
        if normal.dot(view) >= 0.0 {
            continue;
        }

        if opts.wireframe_only {
            continue;
        }

        let color = palette.faces[i].shade(lighting(normal, key, fill, view));
        let (a, b, c, d) = (
            screen[face[0]],
            screen[face[1]],
            screen[face[2]],
            screen[face[3]],
        );
        fb.triangle(a, b, c, color);
        fb.triangle(a, c, d, color);
    }

    if opts.show_edges || opts.wireframe_only {
        let ink = if opts.wireframe_only {
            Rgb(220, 235, 255)
        } else {
            Rgb(18, 20, 30)
        };
        // Wireframe-only mode has no faces to hide edges, so draw them flat.
        let bias = if opts.wireframe_only { 0.0 } else { 0.02 };
        for &(a, b) in &EDGES {
            fb.line(screen[a], screen[b], ink, bias);
        }
    }
}

/// Ambient + two-light diffuse, plus a Blinn-Phong specular glint.
fn lighting(normal: Vec3, key: Vec3, fill: Vec3, view: Vec3) -> f32 {
    let diffuse = normal.dot(key).max(0.0) * 0.72 + normal.dot(fill).max(0.0) * 0.34;
    let half = (key - view).normalize();
    let specular = normal.dot(half).max(0.0).powf(24.0) * 0.35;
    AMBIENT + diffuse + specular
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn face_normals_point_outward() {
        for face in FACES {
            let (a, b, d) = (CORNERS[face[0]], CORNERS[face[1]], CORNERS[face[3]]);
            let normal = (b - a).cross(d - a).normalize();
            let center =
                (CORNERS[face[0]] + CORNERS[face[1]] + CORNERS[face[2]] + CORNERS[face[3]]) * 0.25;
            assert!(
                normal.dot(center.normalize()) > 0.9,
                "face {face:?} winds inward: normal {normal:?} vs center {center:?}"
            );
        }
    }

    #[test]
    fn exactly_three_faces_visible_from_a_corner_view() {
        // A generic orientation shows three faces; axis-aligned ones show one.
        let rot = Mat3::rotation_y(0.6) * Mat3::rotation_x(0.5);
        let eye = vec3(0.0, 0.0, 4.2);
        let visible = FACES
            .iter()
            .filter(|face| {
                let world: Vec<Vec3> = face.iter().map(|&i| rot.apply(CORNERS[i])).collect();
                let center = (world[0] + world[1] + world[2] + world[3]) * 0.25;
                let normal = (world[1] - world[0]).cross(world[3] - world[0]).normalize();
                normal.dot((center - eye).normalize()) < 0.0
            })
            .count();
        assert_eq!(visible, 3);
    }

    /// Guards the camera/light handedness: the eye is on +z looking toward
    /// -z, so the key light must be on the near side or every face the viewer
    /// can see falls back to flat ambient.
    #[test]
    fn the_face_turned_toward_the_camera_is_well_lit() {
        let camera = Camera::default();
        let eye = vec3(0.0, 0.0, camera.distance);
        let front = vec3(0.0, 0.0, 1.0); // +z face, square to the viewer
        let view = (front - eye).normalize();
        let intensity = lighting(front, KEY_LIGHT.normalize(), FILL_LIGHT.normalize(), view);
        assert!(
            intensity > 0.7,
            "camera-facing face is unlit (intensity {intensity})"
        );
    }

    /// The identity view must show the +z face, not the one behind the cube.
    #[test]
    fn the_near_face_wins_the_depth_test() {
        let mut fb = Framebuffer::new(40, 40);
        render(
            &mut fb,
            Mat3::IDENTITY,
            &Camera::default(),
            &RenderOptions {
                palette: 0,
                wireframe_only: false,
                show_edges: false,
                zoom: 1.0,
            },
        );
        let center = fb.get(20, 20).expect("nothing drawn at the centre");
        let expected = PALETTES[0].faces[0].shade(lighting(
            vec3(0.0, 0.0, 1.0),
            KEY_LIGHT.normalize(),
            FILL_LIGHT.normalize(),
            vec3(0.0, 0.0, -1.0),
        ));
        assert_eq!(
            center, expected,
            "the far face is being drawn over the near one"
        );
    }

    #[test]
    fn cube_stays_inside_the_viewport_at_any_angle() {
        let camera = Camera::default();
        let opts = RenderOptions {
            palette: 0,
            wireframe_only: false,
            show_edges: true,
            zoom: 1.0,
        };
        let mut fb = Framebuffer::new(80, 80);
        for step in 0..64 {
            let a = step as f32 * 0.31;
            fb.clear();
            render(
                &mut fb,
                Mat3::rotation_x(a) * Mat3::rotation_y(a * 1.7),
                &camera,
                &opts,
            );
            let border_touched = (0..fb.width())
                .any(|x| fb.get(x, 0).is_some() || fb.get(x, fb.height() - 1).is_some())
                || (0..fb.height())
                    .any(|y| fb.get(0, y).is_some() || fb.get(fb.width() - 1, y).is_some());
            assert!(
                !border_touched,
                "cube clipped the viewport edge at angle {a}"
            );
        }
    }

    /// The outline has to cover every fill pixel that reaches the silhouette,
    /// or face colour spills past the border. A stroke that picks the pixel
    /// *nearest* the edge rather than every pixel the fill can reach leaves
    /// gaps on diagonal edges; this caught ~36% of the border leaking.
    #[test]
    fn outlines_seal_the_silhouette() {
        const INK: Rgb = Rgb(18, 20, 30);
        let mut fb = Framebuffer::new(120, 120);
        for zoom in [0.6, 1.0] {
            for step in 0..48 {
                let a = step as f32 * 0.131;
                fb.clear();
                render(
                    &mut fb,
                    Mat3::rotation_x(a * 0.7) * Mat3::rotation_y(a),
                    &Camera::default(),
                    &RenderOptions {
                        palette: 0,
                        wireframe_only: false,
                        show_edges: true,
                        zoom,
                    },
                );
                for y in 1..fb.height() - 1 {
                    for x in 1..fb.width() - 1 {
                        let Some(c) = fb.get(x, y) else { continue };
                        let on_silhouette = [(1, 0), (-1, 0), (0, 1), (0, -1)].iter().any(
                            |&(dx, dy): &(i32, i32)| {
                                fb.get((x as i32 + dx) as usize, (y as i32 + dy) as usize)
                                    .is_none()
                            },
                        );
                        assert!(
                            !on_silhouette || c == INK,
                            "face colour {c:?} spills past the outline at \
                             ({x}, {y}), angle {a}, zoom {zoom}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn something_is_actually_drawn() {
        let mut fb = Framebuffer::new(60, 60);
        render(
            &mut fb,
            Mat3::rotation_x(0.4) * Mat3::rotation_y(0.9),
            &Camera::default(),
            &RenderOptions {
                palette: 0,
                wireframe_only: false,
                show_edges: false,
                zoom: 1.0,
            },
        );
        let painted = (0..fb.height())
            .flat_map(|y| (0..fb.width()).map(move |x| (x, y)))
            .filter(|&(x, y)| fb.get(x, y).is_some())
            .count();
        assert!(
            painted > 500,
            "expected a solid cube, only {painted} pixels painted"
        );
    }

    #[test]
    fn wireframe_only_draws_edges_but_no_fill() {
        let mut fb = Framebuffer::new(60, 60);
        render(
            &mut fb,
            Mat3::rotation_x(0.4) * Mat3::rotation_y(0.9),
            &Camera::default(),
            &RenderOptions {
                palette: 0,
                wireframe_only: true,
                show_edges: false,
                zoom: 1.0,
            },
        );
        let painted: Vec<Rgb> = (0..fb.height())
            .flat_map(|y| (0..fb.width()).map(move |x| (x, y)))
            .filter_map(|(x, y)| fb.get(x, y))
            .collect();
        assert!(!painted.is_empty(), "wireframe drew nothing");
        assert!(
            painted.iter().all(|&c| c == Rgb(220, 235, 255)),
            "unexpected fill in wireframe"
        );
    }

    #[test]
    fn degenerate_viewports_do_not_panic() {
        for (w, h) in [(0usize, 0usize), (1, 1), (1, 40), (40, 1)] {
            let mut fb = Framebuffer::new(w, h);
            render(
                &mut fb,
                Mat3::rotation_y(0.3),
                &Camera::default(),
                &RenderOptions {
                    palette: 0,
                    wireframe_only: false,
                    show_edges: true,
                    zoom: 1.0,
                },
            );
        }
    }

    #[test]
    fn lighting_is_brightest_facing_the_key_light() {
        let key = KEY_LIGHT.normalize();
        let view = vec3(0.0, 0.0, 1.0);
        let facing = lighting(key, key, FILL_LIGHT.normalize(), view);
        let away = lighting(-key, key, FILL_LIGHT.normalize(), view);
        assert!(facing > away);
        assert!(away >= AMBIENT, "unlit faces must keep some ambient light");
    }
}
