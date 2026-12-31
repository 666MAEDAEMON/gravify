//! Icons of the thumbnail toolbar, drawn from shapes on a grid of 16 so that they are sharp in every size.

use super::icon::Handle;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Glyph {
    Add,
    Added,
    Previous,
    Play,
    Pause,
    Next,
}

impl Glyph {
    fn covers(self, x: f32, y: f32) -> bool {
        let boxed = |x0: f32, x1: f32, y0: f32, y1: f32| (x0..x1).contains(&x) && (y0..y1).contains(&y);
        // A triangle with an upright side at `from` and its tip at `to`.
        let arrow = |from: f32, to: f32, half: f32| {
            let t = (x - from) / (to - from);
            (0.0..=1.0).contains(&t) && (y - 8.0).abs() <= half * (1.0 - t)
        };
        let middle = (x - 8.0).hypot(y - 8.0);
        match self {
            Self::Add => {
                let plus = boxed(4.8, 11.2, 7.3, 8.7) || boxed(7.3, 8.7, 4.8, 11.2);
                (5.6..=7.0).contains(&middle) || plus
            }
            Self::Added => {
                let check = near((x, y), (4.8, 8.3), (7.0, 10.5)) || near((x, y), (7.0, 10.5), (11.3, 5.9));
                middle <= 7.0 && !check
            }
            Self::Previous => boxed(2.6, 4.2, 2.6, 13.4) || arrow(13.4, 4.2, 5.4),
            Self::Next => boxed(11.8, 13.4, 2.6, 13.4) || arrow(2.6, 11.8, 5.4),
            Self::Play => arrow(3.6, 13.8, 6.0),
            Self::Pause => boxed(3.2, 6.4, 2.4, 13.6) || boxed(9.6, 12.8, 2.4, 13.6),
        }
    }

    /// How much of each pixel is covered, 0 to 255.
    pub fn draw(self, size: u32) -> Vec<u8> {
        const FINE: u32 = 6;
        let place = |pixel: u32, part: u32| (pixel as f32 + (part as f32 + 0.5) / FINE as f32) * 16.0 / size as f32;
        let mut out = Vec::with_capacity((size * size) as usize);
        for y in 0..size {
            for x in 0..size {
                let hits = (0..FINE * FINE).filter(|i| self.covers(place(x, i % FINE), place(y, i / FINE))).count();
                out.push((hits as u32 * 255 / (FINE * FINE)) as u8);
            }
        }
        out
    }

    /// White, as the taskbar's preview is dark in both themes.
    pub fn icon(self, size: u32, enabled: bool) -> Option<Handle> {
        let bgra = self.draw(size).into_iter().flat_map(|a| [255, 255, 255, if enabled { a } else { a / 3 }]);
        Handle::from_bgra(size, &bgra.collect::<Vec<u8>>())
    }
}

fn near(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> bool {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (p.0 - a.0 - t * dx).hypot(p.1 - a.1 - t * dy) <= 0.8
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Glyph; 6] = [Glyph::Add, Glyph::Added, Glyph::Previous, Glyph::Play, Glyph::Pause, Glyph::Next];

    #[test]
    fn every_glyph_is_there_in_every_size_and_leaves_the_corners_free() {
        for size in [16, 20, 24, 25, 32, 64] {
            for glyph in ALL {
                let image = glyph.draw(size);
                assert_eq!(image.len(), (size * size) as usize);
                assert!(image.iter().filter(|a| **a > 200).count() as u32 > size * size / 10, "{glyph:?} at {size}");
                assert_eq!((image[0], image[image.len() - 1]), (0, 0), "{glyph:?} at {size}");
            }
        }
    }

    #[test]
    fn next_mirrors_previous() {
        let (next, previous) = (Glyph::Next.draw(32), Glyph::Previous.draw(32));
        let mirrored = previous.chunks(32).flat_map(|row| row.iter().rev().copied());
        // Up to rounding at the slanted edges.
        assert!(next.iter().zip(mirrored).all(|(a, b)| a.abs_diff(b) <= 30));
    }
}
