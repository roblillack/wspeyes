//! The dudes and how speyes draws them, from its `update()`.
//!
//! Everything happens in speyes' 64x64 pixel art: a face from an XPM, cut
//! out by its mask; its eyes, white or covered by skin-colored eyelids as
//! far as the current eyelid bitmap says; and a 3x4 pupil in each eye,
//! looking at the pointer, as long as the eyes are fully open. speyes'
//! dudes keep their mouths shut; wspeyes opens them while the icon is
//! selected.

use iconlets::{Image, OPAQUE, include_xpm};

/// Width and height of the faces.
pub const SIZE: usize = 64;
/// How many timer ticks without the pointer moving until the dude dozes off
/// (a minute at the default interval).
pub const DOZE_TICKS: u32 = 480;

const SKIN: u32 = 0xFFF7_DEA5;
const WHITE: u32 = 0xFFFF_FFFF;
const BLACK: u32 = 0xFF00_0000;
const THROAT: u32 = 0xFF6B_0F10;
const TONGUE: u32 = 0xFFE0_6A74;

/// An open mouth: an ellipse around (`x`, `y`) with radii `rx` and `ry`, in
/// the face's pixels, cut flat at `y` for the usual South Park "D", or whole
/// for an "O". Drawn over the closed mouth: outlined in black, dark inside,
/// with a tongue at the bottom.
struct Mouth {
    x: f64,
    y: f64,
    rx: f64,
    ry: f64,
    round: bool,
}

impl Mouth {
    fn contains(&self, x: i32, y: i32) -> bool {
        let (dx, dy) = ((x as f64 - self.x) / self.rx, (y as f64 - self.y) / self.ry);
        (self.round || dy >= 0.0) && dx * dx + dy * dy <= 1.0
    }

    /// The color of the open mouth at (`x`, `y`), if it is there.
    fn pixel(&self, x: i32, y: i32) -> Option<u32> {
        if !self.contains(x, y) {
            return None;
        }
        let edge = [(-1, 0), (1, 0), (0, -1), (0, 1)]
            .iter()
            .any(|(dx, dy)| !self.contains(x + dx, y + dy));
        // The tongue fills the lower part, away from the corners.
        let low = (y as f64 - self.y) / self.ry > if self.round { 0.0 } else { 0.4 };
        let middle = (x as f64 - self.x).abs() < self.rx * 0.6;
        Some(if edge {
            BLACK
        } else if low && middle && self.ry > 2.0 {
            TONGUE
        } else {
            THROAT
        })
    }
}

/// An X11 bitmap.
struct Bitmap {
    width: usize,
    height: usize,
    bits: Vec<bool>,
}

impl Bitmap {
    /// Parses an XBM file: `#define`s of the size and the bits as C bytes,
    /// least significant bit first, each row starting at a new byte.
    fn from_xbm(src: &str) -> Bitmap {
        let define = |suffix: &str| -> usize {
            src.lines()
                .filter_map(|l| l.strip_prefix("#define "))
                .find_map(|l| {
                    let (name, value) = l.split_once(char::is_whitespace)?;
                    name.ends_with(suffix).then(|| value.trim().parse().ok())?
                })
                .unwrap_or_else(|| panic!("XBM without {suffix}"))
        };
        let (width, height) = (define("_width"), define("_height"));
        let (_, data) = src.split_once('{').expect("XBM without bits");
        let bytes: Vec<u8> = data
            .split(|c: char| c == ',' || c == '}' || c.is_whitespace())
            .filter_map(|t| t.strip_prefix("0x"))
            .map(|t| u8::from_str_radix(t, 16).expect("bad XBM byte"))
            .collect();
        let stride = width.div_ceil(8);
        assert!(bytes.len() >= stride * height, "short XBM");
        let bits = (0..height)
            .flat_map(|y| (0..width).map(move |x| (y, x)))
            .map(|(y, x)| bytes[y * stride + x / 8] >> (x % 8) & 1 != 0)
            .collect();
        Bitmap {
            width,
            height,
            bits,
        }
    }

    fn get(&self, x: usize, y: usize) -> bool {
        self.bits[y * self.width + x]
    }
}

macro_rules! xbm {
    ($name:literal) => {
        Bitmap::from_xbm(include_str!(concat!("../icons/", $name, ".xbm")))
    };
}

/// A South Park character's face.
struct Dude {
    name: &'static str,
    /// What he's known for saying.
    phrase: &'static str,
    face: Image,
    /// Where the face is.
    mask: Bitmap,
    /// Where its eyes are, which the eyelids cover.
    eyes: Bitmap,
    /// The eyes' height and the centers of the left and right eye.
    height: f64,
    left: f64,
    right: f64,
    /// How far the pupils go towards the pointer, horizontally; twice as
    /// far vertically.
    reach: f64,
    mouth: Mouth,
}

/// What's needed for drawing faces.
pub struct Faces {
    dudes: [Dude; 4],
    /// Eyelids from open (0) to closed (7), the same for every dude.
    eyelids: [Bitmap; 8],
    pupil: Bitmap,
}

/// The pupils' positions: where speyes draws them, 3 and 4 pixels to the
/// bottom right of the actual pupil.
pub type Pupils = [(i32, i32); 2];

impl Faces {
    pub fn new() -> Faces {
        let dude = |(name, phrase), face, mask, eyes, height, mouth| Dude {
            name,
            phrase,
            face,
            mask,
            eyes,
            height,
            left: 27.5,
            right: 40.5,
            reach: 3.0,
            mouth,
        };
        let mouth = |x, y, rx, ry, round| Mouth {
            x,
            y,
            rx,
            ry,
            round,
        };
        Faces {
            dudes: [
                dude(
                    ("Kenny", "Mmmph mmph mmmph!"),
                    include_xpm!("../icons/kenny.xpm"),
                    xbm!("kenny_mask"),
                    xbm!("kenny_eyemask"),
                    35.5,
                    // Behind the parka there's only room for an "O".
                    mouth(28.5, 43.5, 3.6, 2.4, true),
                ),
                dude(
                    ("Kyle", "You bastards!"),
                    include_xpm!("../icons/kyle.xpm"),
                    xbm!("kyle_mask"),
                    xbm!("kyle_eyemask"),
                    36.5,
                    mouth(33.0, 47.0, 5.5, 5.5, false),
                ),
                dude(
                    ("Stan", "Oh my God,\nthey killed Kenny!"),
                    include_xpm!("../icons/stan.xpm"),
                    xbm!("stan_mask"),
                    xbm!("stan_eyemask"),
                    41.5,
                    mouth(32.0, 53.0, 5.5, 5.5, false),
                ),
                dude(
                    ("Cartman", "Screw you guys,\nI’m going home!"),
                    include_xpm!("../icons/cartman.xpm"),
                    xbm!("cartman_mask"),
                    xbm!("cartman_eyemask"),
                    35.5,
                    mouth(31.5, 46.0, 12.0, 6.5, false),
                ),
            ],
            eyelids: [
                xbm!("kyle_out0"),
                xbm!("kyle_out1"),
                xbm!("kyle_out2"),
                xbm!("kyle_out3"),
                xbm!("kyle_out4"),
                xbm!("kyle_out5"),
                xbm!("kyle_out6"),
                xbm!("kyle_out7"),
            ],
            pupil: xbm!("pup3"),
        }
    }

    /// How many dudes there are.
    pub fn len(&self) -> usize {
        self.dudes.len()
    }

    /// The dude with this (lowercase) name.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.dudes
            .iter()
            .position(|d| d.name.eq_ignore_ascii_case(name))
    }

    pub fn name(&self, who: usize) -> &'static str {
        self.dudes[who].name
    }

    /// What `who` is known for saying.
    pub fn phrase(&self, who: usize) -> &'static str {
        self.dudes[who].phrase
    }

    /// Where `who`'s pupils are when looking at `target`, in the face's
    /// pixels, or straight ahead without one.
    pub fn look(&self, who: usize, target: Option<(i32, i32)>) -> Pupils {
        let dude = &self.dudes[who];
        [dude.left, dude.right].map(|center| {
            let (x, y) = target.unwrap_or((center as i32, dude.height as i32));
            let (dx, dy) = (x as f64 - center, y as f64 - dude.height);
            // speyes' distance is an int and squeezes the vertical, so that
            // the pupils move in an upright oval and stay put within a few
            // pixels of the eye's center. (Its right eye used the eye's x
            // instead of its height for the vertical direction, which made
            // that eye look up more than the left one.)
            let len = (dx * dx + dy * dy / 4.0).sqrt() as i32;
            if len as f64 > dude.reach {
                let len = len as f64;
                (
                    (center + dude.reach * dx / len) as i32,
                    (dude.height + dude.reach * dy / len) as i32,
                )
            } else {
                (x, y)
            }
        })
    }

    /// `who`'s face with the eyelids in state `eyelid` (0 open, 7 closed),
    /// if they're open the pupils at `pupils`, in color `pupil`, and the
    /// mouth open or not.
    pub fn draw(
        &self,
        who: usize,
        eyelid: usize,
        pupils: &Pupils,
        pupil: u32,
        mouth_open: bool,
    ) -> Image {
        let dude = &self.dudes[who];
        let lid = &self.eyelids[eyelid];
        let mut img = dude.face.clone();
        for y in 0..SIZE {
            for x in 0..SIZE {
                let px = &mut img.pixels[y * SIZE + x];
                if !dude.mask.get(x, y) {
                    *px = 0;
                } else if dude.eyes.get(x, y) {
                    *px = if lid.get(x, y) { SKIN } else { WHITE };
                } else if let Some(mouth) =
                    dude.mouth.pixel(x as i32, y as i32).filter(|_| mouth_open)
                {
                    *px = mouth;
                }
            }
        }
        if eyelid == 0 {
            // Unclipped, with the bitmap's clear bits white as well.
            for &(ex, ey) in pupils {
                for py in 0..self.pupil.height {
                    for px in 0..self.pupil.width {
                        let (x, y) = (ex - 3 + px as i32, ey - 4 + py as i32);
                        if (0..SIZE as i32).contains(&x) && (0..SIZE as i32).contains(&y) {
                            img.pixels[y as usize * SIZE + x as usize] = if self.pupil.get(px, py) {
                                pupil | OPAQUE
                            } else {
                                WHITE
                            };
                        }
                    }
                }
            }
        }
        img
    }
}

/// Dozing off when the pointer doesn't move, like speyes since 1.1.0.
#[derive(Debug, Default)]
pub struct Doze {
    /// Ticks the pointer has been where it is.
    idle: u32,
    last: Option<(i32, i32)>,
    /// 0 for open eyes to 7 for closed ones.
    pub eyelid: usize,
}

impl Doze {
    /// Counts a timer tick with the pointer at `target`: the eyes close a
    /// bit further once it hasn't moved for [`DOZE_TICKS`], and otherwise
    /// open a bit further. Returns whether the eyelids moved.
    pub fn tick(&mut self, target: Option<(i32, i32)>) -> bool {
        if target == self.last {
            self.idle = self.idle.saturating_add(1);
        } else {
            self.idle = 0;
            self.last = target;
        }
        let eyelid = if self.idle > DOZE_TICKS {
            (self.eyelid + 1).min(7)
        } else {
            self.eyelid.saturating_sub(1)
        };
        std::mem::replace(&mut self.eyelid, eyelid) != eyelid
    }

    /// Wakes up as if the pointer had just moved.
    pub fn wake(&mut self) {
        self.idle = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_match_the_faces() {
        let faces = Faces::new();
        for dude in &faces.dudes {
            assert_eq!((dude.face.width, dude.face.height), (SIZE, SIZE));
            assert_eq!((dude.mask.width, dude.mask.height), (SIZE, SIZE));
            assert_eq!((dude.eyes.width, dude.eyes.height), (SIZE, SIZE));
            // The eyes are within the face.
            for y in 0..SIZE {
                for x in 0..SIZE {
                    assert!(!dude.eyes.get(x, y) || dude.mask.get(x, y), "{}", dude.name);
                }
            }
        }
        assert_eq!((faces.pupil.width, faces.pupil.height), (3, 4));
    }

    #[test]
    fn eyelids_close_progressively() {
        let faces = Faces::new();
        let closed = |lid: &Bitmap| lid.bits.iter().filter(|&&b| b).count();
        assert_eq!(closed(&faces.eyelids[0]), 0);
        for dude in &faces.dudes {
            // Fully closed covers every eye pixel.
            for y in 0..SIZE {
                for x in 0..SIZE {
                    assert!(!dude.eyes.get(x, y) || faces.eyelids[7].get(x, y));
                }
            }
        }
    }

    #[test]
    fn pupils_follow_the_pointer_within_reach() {
        let faces = Faces::new();
        // Kenny looking ahead, at himself, and far to the right and down.
        assert_eq!(faces.look(0, None), [(27, 35), (40, 35)]);
        assert_eq!(faces.look(0, Some((28, 36))), [(28, 36), (37, 35)]);
        assert_eq!(faces.look(0, Some((1000, 35))), [(30, 35), (43, 35)]);
        // Twice the reach vertically.
        assert_eq!(faces.look(0, Some((27, 1000))), [(27, 41), (40, 41)]);
        assert_eq!(faces.look(0, Some((27, -1000))), [(27, 29), (40, 29)]);
    }

    #[test]
    fn pupils_only_show_with_open_eyes() {
        let faces = Faces::new();
        let pupils = faces.look(0, None);
        let black =
            |img: &Image, (x, y): (i32, i32)| img.pixels[y as usize * SIZE + x as usize - 2];
        let open = faces.draw(0, 0, &pupils, 0xFF00_0000, false);
        let closed = faces.draw(0, 7, &pupils, 0xFF00_0000, false);
        // The pupil's center column, a row up from the bottom.
        let at = (pupils[0].0, pupils[0].1 - 2);
        assert_eq!(black(&open, at), 0xFF00_0000);
        assert_eq!(black(&closed, at), SKIN);
        // Outside the mask is transparent.
        assert_eq!(open.pixels[0], 0);
    }

    #[test]
    fn mouths_open_inside_the_faces_below_the_eyes() {
        let faces = Faces::new();
        for (who, dude) in faces.dudes.iter().enumerate() {
            let pupils = faces.look(who, None);
            let shut = faces.draw(who, 0, &pupils, BLACK, false);
            let open = faces.draw(who, 0, &pupils, BLACK, true);
            let changed: Vec<(usize, usize)> = (0..SIZE * SIZE)
                .filter(|&i| shut.pixels[i] != open.pixels[i])
                .map(|i| (i % SIZE, i / SIZE))
                .collect();
            assert!(changed.len() > 5, "{}", dude.name);
            for &(x, y) in &changed {
                assert!(dude.mask.get(x, y) && !dude.eyes.get(x, y), "{}", dude.name);
                assert!(y as f64 > dude.height + 4.0, "{}", dude.name);
            }
            // Dark inside, outlined.
            assert!(
                changed
                    .iter()
                    .any(|&(x, y)| open.pixels[y * SIZE + x] == THROAT)
            );
        }
    }

    #[test]
    fn dozes_off_and_wakes_up() {
        let mut doze = Doze::default();
        for _ in 0..=DOZE_TICKS {
            doze.tick(Some((1, 1)));
        }
        assert_eq!(doze.eyelid, 0);
        for i in 1..=7 {
            assert!(doze.tick(Some((1, 1))));
            assert_eq!(doze.eyelid, i);
        }
        assert!(!doze.tick(Some((1, 1))));
        assert!(doze.tick(Some((2, 1))));
        assert_eq!(doze.eyelid, 6);
        for _ in 0..6 {
            doze.tick(Some((2, 1)));
        }
        assert_eq!(doze.eyelid, 0);
    }
}
