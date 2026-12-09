use gpui::{
    canvas, div, fill, point, prelude::*, rgb, size, Animation, AnimationExt, Bounds, ElementId,
    IntoElement, Pixels,
};
use serde::Deserialize;
use std::{collections::HashMap, sync::OnceLock, time::Duration};

#[derive(Deserialize)]
struct Assets {
    shared: HashMap<char, String>,
    sprites: HashMap<String, Sprite>,
}

#[derive(Deserialize)]
struct Sprite {
    colors: HashMap<char, String>,
    rows: Vec<String>,
}

fn assets() -> &'static Assets {
    static ASSETS: OnceLock<Assets> = OnceLock::new();
    ASSETS.get_or_init(|| {
        serde_json::from_str(include_str!("../../src/lib/pixel-avatars.json"))
            .expect("shared Reka Bytes avatars must be valid")
    })
}

/// The idle loop is the least common multiple of the two phases so they stay in
/// step, the same pair of `steps()` keyframes the account page uses: a body that
/// dips once every 1.2s and eyes that blink once every 4.2s.
const CYCLE: Duration = Duration::from_millis(8400);
/// One dip is 1200ms; the body is down for its second half (the `50%` keyframe).
const DIP_PERIOD: f32 = 1200.;
/// A blink is 4200ms; the eyes are shut between 94% and 97% of it.
const BLINK_PERIOD: f32 = 4200.;
const BLINK_ON: f32 = 3948.;
const BLINK_OFF: f32 = 4074.;

/// A painted sprite cell in the 16×16 grid, offset by the one-cell margin that
/// matches the `viewBox="-1 -1 18 18"` of the web avatar. `top` and `height` are
/// grid units, so the painter scales them by the pixel size.
struct Cell {
    left: f32,
    top: f32,
    height: f32,
    color: u32,
    /// Kept only so the tests can assert the dip and blink rules per sprite key.
    #[cfg(test)]
    key: char,
}

/// Where every visible pixel sits at `time_ms`. Feet (`K`/`F`) stay planted while
/// the body dips; `e` eyes squash during the blink. Frame 0 is the still image, so
/// reduced motion (GPUI renders the start of a repeating animation) matches the web.
fn frame(assets: &Assets, sprite: &Sprite, time_ms: f32) -> Vec<Cell> {
    let dip = time_ms % DIP_PERIOD >= DIP_PERIOD / 2.;
    let blink = (BLINK_ON..BLINK_OFF).contains(&(time_ms % BLINK_PERIOD));
    let mut cells = Vec::new();
    for (y, row) in sprite.rows.iter().enumerate() {
        for (x, key) in row.chars().enumerate() {
            let Some(color) = sprite.colors.get(&key).or_else(|| assets.shared.get(&key)) else {
                continue;
            };
            let Ok(color) = u32::from_str_radix(color.trim_start_matches('#'), 16) else {
                continue;
            };
            let body = if dip && !matches!(key, 'K' | 'F') {
                1.
            } else {
                0.
            };
            let (eye, height) = if blink && key == 'e' {
                (0.425, 0.15)
            } else {
                (0., 1.)
            };
            cells.push(Cell {
                left: 1. + x as f32,
                top: 1. + y as f32 + body + eye,
                height,
                color,
                #[cfg(test)]
                key,
            });
        }
    }
    cells
}

pub(crate) fn pixel(
    id: impl Into<ElementId>,
    avatar: Option<&str>,
    width: Pixels,
) -> impl IntoElement {
    let assets = assets();
    let sprite = assets
        .sprites
        .get(match avatar {
            Some(name) if assets.sprites.contains_key(name) => name,
            _ => "slime",
        })
        .expect("fallback sprite exists");
    div().size(width).flex_none().with_animation(
        id,
        Animation::new(CYCLE).repeat().with_steps(200),
        move |element, progress| {
            let cells = frame(
                assets,
                sprite,
                (progress * CYCLE.as_secs_f32() * 1000.).round(),
            );
            element.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, _| {
                        let pixel = bounds.size.width / 18.;
                        for cell in &cells {
                            let origin = bounds.origin + point(pixel * cell.left, pixel * cell.top);
                            window.paint_quad(fill(
                                Bounds {
                                    origin,
                                    size: size(pixel, pixel * cell.height),
                                },
                                rgb(cell.color),
                            ));
                        }
                    },
                )
                .size_full(),
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sprite(name: &str) -> &'static Sprite {
        &assets().sprites[name]
    }

    #[test]
    fn shared_sprite_rows_and_palettes_are_complete() {
        let assets = assets();
        assert!(assets.sprites.contains_key("slime"));
        for sprite in assets.sprites.values() {
            assert_eq!(sprite.rows.len(), 16);
            for row in &sprite.rows {
                assert_eq!(row.len(), 16);
                assert!(row.chars().all(|key| key == '.'
                    || sprite.colors.contains_key(&key)
                    || assets.shared.contains_key(&key)));
            }
        }
    }

    /// The still frame: every cell is one pixel tall and at its grid row.
    #[test]
    fn still_frame_is_the_plain_sprite() {
        let cells = frame(assets(), sprite("slime"), 0.);
        assert!(!cells.is_empty());
        assert!(cells.iter().all(|cell| cell.height == 1.));
    }

    /// The dip lowers every cell but the planted feet by exactly one pixel.
    #[test]
    fn dip_moves_the_body_and_leaves_the_feet() {
        let cat = sprite("cat");
        let down = frame(assets(), cat, DIP_PERIOD / 2.);
        let up = frame(assets(), cat, 0.);
        assert_eq!(down.len(), up.len(), "same pixels, only shifted");
        let mut body = 0;
        let mut feet = 0;
        for (down, up) in down.iter().zip(&up) {
            assert_eq!(
                (down.key, down.left, down.color),
                (up.key, up.left, up.color)
            );
            assert_eq!(down.height, up.height, "a dip never changes height");
            if matches!(down.key, 'K' | 'F') {
                assert_eq!(down.top, up.top, "feet stay planted");
                feet += 1;
            } else {
                assert_eq!(down.top, up.top + 1., "the body dips one pixel");
                body += 1;
            }
        }
        assert!(body > 0 && feet > 0, "cat has both a body and planted feet");
    }

    /// The blink squashes the eye cells and nothing else.
    #[test]
    fn blink_squashes_only_the_eyes() {
        let slime = sprite("slime");
        let rest = frame(assets(), slime, 0.);
        let blink = frame(assets(), slime, BLINK_ON + 1.);
        assert_eq!(
            blink.len(),
            rest.len(),
            "a blink moves nothing but the eyes"
        );
        let mut eyes = 0;
        for (blink, rest) in blink.iter().zip(&rest) {
            assert_eq!(blink.key, rest.key);
            if blink.key == 'e' {
                assert!(blink.height < 1., "a shut eye is shorter than a pixel");
                assert!(
                    blink.top > rest.top && blink.top < rest.top + 1.,
                    "the eye shrinks toward its row centre"
                );
                eyes += 1;
            } else {
                assert_eq!((blink.top, blink.height), (rest.top, rest.height));
            }
        }
        assert!(eyes > 0, "slime has eyes to blink");
    }

    /// Both phases are periodic, so the frame at one second in equals the frame
    /// one full cycle later — the animation loops without a seam.
    #[test]
    fn frame_loops_on_the_cycle() {
        let cat = sprite("cat");
        let t = 600.;
        let now = frame(assets(), cat, t);
        let later = frame(assets(), cat, t + CYCLE.as_secs_f32() * 1000.);
        assert_eq!(now.len(), later.len());
        assert!(now
            .iter()
            .zip(&later)
            .all(|(a, b)| a.left == b.left && a.top == b.top && a.color == b.color));
    }
}
