//! Grave, the head in the icon of gravify, and the faces he makes. Every drawing comes from the paths of
//! `assets/icon/gravify.svg` and is made once, when it is needed for the first time.

use super::moves::Pose;
use rust_glass::icon::{IconPaths, IconSource, Part};
use rust_glass::paint::Stance;
use rust_glass::prelude::*;
use rust_glass::Painter;
use std::sync::LazyLock;

/// Steps from awake to asleep beside a song that was paused.
pub(crate) const DOZE: usize = 8;
/// How high the head is while he nods. So many that nobody sees steps on the 22 points he has.
pub(crate) const NOD: usize = 24;
/// Steps of an eye of the loading sign.
pub(crate) const BLINK: usize = 8;

/// The units of a play button and of what is drawn on it, and how much wider than the button that is. The head is 8 %
/// wider than the circle whose place it takes, and all usual sizes come out in whole points.
pub(crate) const BUTTON: f32 = 1.25;
const BUTTON_GRID: u16 = 49;
const BUTTON_FROM: Vec2 = vec2(7.1, -0.5);
/// The ring of the keyboard focus needs more room.
pub(crate) const RING: f32 = 2.;
/// The head with his lines, and room for him to rise and to lean.
const WHOLE_GRID: u16 = 56;
const WHOLE_FROM: Vec2 = vec2(4.4, 2.2);
/// The icon is as large as this part of the drawing.
pub(crate) const WHOLE: f32 = 56. / 52.;
const EYE_GRID: u16 = 16;

/// All lines, and the lower edge of the head, are parts of circles around this point.
pub(crate) const AROUND: Vec2 = vec2(24.33, 86.63);
/// What he leans around.
const NECK: Vec2 = vec2(32., 40.);
const EYES: [Vec2; 2] = [vec2(26.02, 25.13), vec2(40.95, 25.76)];
/// The eyes of the icon lean by this many degrees.
const LEAN: f32 = 12.5;
/// The bars of pause.
const BARS: [Vec2; 2] = [vec2(26.2, 23.4), vec2(37.4, 24.6)];
const BAR: Vec2 = vec2(5.6, 16.);
/// The same two on a button to play. The left eye is the triangle, in the middle of his face and alone there, so that
/// nobody takes it for the wink of the song that plays. The right one is inside the triangle, where it is not seen.
/// Without the round edge around them, which is as wide as [`PLAY_ROUND`].
const PLAY_EYES: [[Vec2; 4]; 2] = [
    [vec2(27.6, 15.4), vec2(42.8, 24.2), vec2(42.8, 24.2), vec2(27.6, 33.)],
    [vec2(30., 22.6), vec2(33., 23.4), vec2(33., 25.), vec2(30., 25.8)],
];
const PLAY_ROUND: [f32; 2] = [1.2, 0.45];
const TRIANGLE: &str = "M26.4 16.4 Q26.4 13.6 28.8 15 L43.2 23.3 Q44.8 24.2 43.2 25.1 L28.8 33.4 Q26.4 34.8 26.4 32 Z";

/// A line of the icon, in the units of its drawing.
pub(crate) struct Line {
    pub radius: f32,
    pub width: f32,
    pub from: Vec2,
    pub to: Vec2,
}

pub(crate) const LINES: [Line; 2] = [
    Line { radius: 43.2, width: 4.32, from: vec2(15., 44.45), to: vec2(44.91, 48.65) },
    Line { radius: 35.02, width: 3.32, from: vec2(16.01, 52.61), to: vec2(41.69, 56.21) },
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mood {
    /// Nothing is here. He sleeps, half behind his line.
    Asleep,
    /// He looks around for something that is not there.
    Aside,
    /// Offline. His lines are broken.
    Lost,
    /// Something went wrong.
    Hurt,
}

/// Every drawing of him.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grave {
    /// The icon without its disc, on the same grid.
    Icon,
    /// A play button at rest: the head, and on it the triangle or the eyes. They are the bars of pause until the right
    /// one is closed. Between those [`face`] draws him.
    Head,
    Play,
    Eyes {
        winks: bool,
    },
    /// Around the head, for the keyboard.
    Ring,
    /// The large one beside the song, without his eyes. [`whole`] draws them.
    Whole,
    Lines,
    /// Something plays: from 0, deep down, to [`NOD`].
    Nod(usize),
    /// The same while he stands still.
    Still,
    /// The song is paused, and he falls asleep: from 0, awake, to [`DOZE`].
    Dozes(usize),
    Mood(Mood),
    /// Only the head of the icon, with his eyes shut, and as on the icon with one of them closed.
    Shut,
    Winks,
    /// The same with open eyes. Up to [`BLINK`] the right one closes, down to its negative the left one.
    Looks(i32),
    /// One eye, open at 0 and closed at [`BLINK`].
    Eye(usize),
}

impl IconSource for Grave {
    fn paths(self, size: f32) -> &'static IconPaths {
        let d = &*DRAWN;
        match self {
            Grave::Icon => &d.icon,
            Grave::Head => &d.head,
            Grave::Play => &d.play,
            Grave::Whole => &d.whole,
            Grave::Lines => &d.lines,
            Grave::Eyes { winks } => &d.eyes[usize::from(winks)],
            // As far from the head, and as thick, on a small button as on a large one.
            Grave::Ring => &d.rings[usize::from(size > 44. * BUTTON * RING) + usize::from(size > 52. * BUTTON * RING)],
            Grave::Nod(step) => &d.nods[step.min(NOD)],
            Grave::Still => &d.dozes[0],
            Grave::Dozes(step) => &d.dozes[step.min(DOZE)],
            Grave::Mood(mood) => &d.moods[mood as usize],
            Grave::Shut => &d.shut,
            Grave::Winks => &d.winks,
            Grave::Looks(step) => &d.looks[(step + BLINK as i32).clamp(0, 2 * BLINK as i32) as usize],
            Grave::Eye(step) => &d.blinks[step.min(BLINK)],
        }
    }
}

struct Drawn {
    icon: IconPaths,
    head: IconPaths,
    play: IconPaths,
    whole: IconPaths,
    lines: IconPaths,
    eyes: [IconPaths; 2],
    rings: [IconPaths; 3],
    nods: [IconPaths; NOD + 1],
    dozes: [IconPaths; DOZE + 1],
    moods: [IconPaths; 4],
    shut: IconPaths,
    winks: IconPaths,
    looks: [IconPaths; 2 * BLINK + 1],
    blinks: [IconPaths; BLINK + 1],
}

static DRAWN: LazyLock<Drawn> = LazyLock::new(draw);

fn draw() -> Drawn {
    let body = include_str!("../../../../assets/icon/gravify.svg").split(" d=\"").nth(1).unwrap_or_default();
    let body = body.split('"').next().unwrap_or_default();
    let (head, eyes) = body.split_at(body.find('Z').map_or(0, |at| at + 1));
    let icon = |name, grid, parts: Vec<Part>| IconPaths { name, grid, parts: parts.leak() };
    let whole = |p: Vec2| p - WHOLE_FROM;
    let button = |p: Vec2| p - BUTTON_FROM;
    let lines = |at: &dyn Fn(Vec2) -> Vec2, long: [f32; 2]| -> Vec<Part> {
        LINES
            .iter()
            .zip(long)
            .map(|(l, long)| Part::Stroke(l.width, moved(&l.path((1. - long) / 2., (1. + long) / 2.), at)))
            .collect()
    };
    let nod = |name, eyes: &str, lean: f32, up: f32, long: [f32; 2]| {
        let at = |p: Vec2| whole(turn(p, NECK, lean) - vec2(0., up));
        let mut parts = vec![Part::Fill(moved(head, at)), Part::Cut(moved(eyes, at))];
        parts.extend(lines(&whole, long));
        icon(name, WHOLE_GRID, parts)
    };
    let bars = |bars: [Bar; 2]| bars.iter().map(Bar::path).collect::<String>();
    let shut = bars(EYES.map(|p| Bar { at: p + vec2(0., 2.), size: vec2(8.6, 2.8), lean: 7., round: 1.2 }));
    let eye = |at, closed: f32| Bar { at, size: vec2(5.2, 11.6 - 7.2 * closed), lean: LEAN, round: 0.9 };
    let face = |eyes: &str| icon("gravify", 64, vec![Part::Fill(moved(head, |p| p)), Part::Cut(moved(eyes, |p| p))]);
    Drawn {
        icon: {
            let mut parts = vec![Part::Fill(moved(head, |p| p)), Part::Cut(moved(eyes, |p| p))];
            parts.extend(lines(&|p| p, [1.; 2]));
            icon("gravify", 64, parts)
        },
        head: icon("Grave", BUTTON_GRID, vec![Part::Fill(moved(head, button))]),
        play: icon("Play", BUTTON_GRID, vec![Part::Fill(moved(TRIANGLE, button))]),
        whole: icon("Dancer", WHOLE_GRID, vec![Part::Fill(moved(head, whole))]),
        lines: icon("Lines", WHOLE_GRID, lines(&whole, [1.; 2])),
        eyes: [
            bars(BARS.map(|at| Bar { at, size: BAR, lean: LEAN, round: 1.5 })),
            corners(eyes).map(|eye| rounded(eye, 0.5)).concat(),
        ]
        .map(|path| icon("Pause", BUTTON_GRID, vec![Part::Fill(moved(&path, button))])),
        rings: [32., 48., 56.].map(|across: f32| {
            // Two points thick, three points away.
            let unit = f32::from(BUTTON_GRID) / (across * BUTTON);
            let half = f32::from(BUTTON_GRID) / 2.;
            let around = moved(head, |p| button(p) + Vec2::splat(half));
            let parts = vec![Part::Stroke(10. * unit, around), Part::CutStroke(6. * unit, around), Part::Cut(around)];
            icon("Focus", BUTTON_GRID * RING as u16, parts)
        }),
        nods: std::array::from_fn(|step| {
            let up = step as f32 / NOD as f32;
            nod("Nodding", eyes, 4. - 9. * up, 3.2 * up - 0.6, [1. - 0.3 * up, 0.62 + 0.3 * up])
        }),
        dozes: std::array::from_fn(|step| {
            let part = step as f32 / DOZE as f32;
            // Thicker than on a large face: this one is 22 points wide.
            let shut = EYES.map(|p| Bar { at: p + vec2(0., 2.), size: vec2(9.4, 4.), lean: 7., round: 0.9 }.corners());
            let eyes: String = corners(eyes)
                .into_iter()
                .zip(shut)
                .map(|(eye, shut)| rounded(std::array::from_fn(|i| eye[i].lerp(shut[i], part)), 0.5 + 0.4 * part))
                .collect();
            let name = match step {
                0 => "Standing still",
                DOZE => "Dozing",
                _ => "Falling asleep",
            };
            // Any lower, and on a small screen he would stick to his lines.
            nod(name, &eyes, 2. * part, -0.8 * part, [1.; 2])
        }),
        moods: [Mood::Asleep, Mood::Aside, Mood::Lost, Mood::Hurt].map(|mood| {
            // How far he is behind the line, and how far his eyes went with him.
            let (behind, down) = match mood {
                Mood::Asleep => (7., 5.),
                Mood::Aside => (9., 7.),
                Mood::Lost | Mood::Hurt => (0., 0.),
            };
            let at = |p: Vec2| match mood {
                Mood::Hurt => whole(turn(p, NECK, 6.) - vec2(0., 2.4)),
                _ => whole(p),
            };
            let look = match mood {
                Mood::Asleep | Mood::Lost => shut.clone(),
                Mood::Aside => bars([EYES[0] + vec2(5., -1.4), EYES[1] + vec2(3.6, -0.6)].map(|at| Bar {
                    at,
                    size: vec2(4.8, 7.6),
                    lean: LEAN,
                    round: 0.9,
                })),
                Mood::Hurt => bars([(EYES[0], -20.), (EYES[1], 32.)].map(|(at, lean)| Bar {
                    at,
                    size: vec2(9.6, 3.6),
                    lean,
                    round: 0.9,
                })),
            };
            let mut parts = vec![
                Part::Fill(moved(&short(head, behind), at)),
                Part::Cut(moved(&look, |p| at(p + vec2(-0.18, 1.) * down))),
            ];
            if mood == Mood::Lost {
                // Where each piece begins and ends on its line.
                for (line, pieces) in LINES.iter().zip([[(0., 0.294), (0.57, 1.)], [(0., 0.268), (0.536, 1.)]]) {
                    parts.extend(pieces.map(|(a, b)| Part::Stroke(line.width, moved(&line.path(a, b), whole))));
                }
            } else {
                parts.extend(lines(&whole, [1.; 2]));
            }
            let name = match mood {
                Mood::Asleep => "Asleep",
                Mood::Aside => "Looking aside",
                Mood::Lost => "Lost",
                Mood::Hurt => "Hurt",
            };
            icon(name, WHOLE_GRID, parts)
        }),
        shut: face(&shut),
        winks: face(eyes),
        looks: std::array::from_fn(|step| {
            let right = step as f32 / BLINK as f32 - 1.;
            face(&bars([eye(EYES[0], (-right).max(0.)), eye(EYES[1], right.max(0.))]))
        }),
        blinks: std::array::from_fn(|step| {
            let eye = eye(Vec2::splat(8.), step as f32 / BLINK as f32);
            icon("Loading", EYE_GRID, vec![Part::Fill(eye.path().leak())])
        }),
    }
}

/// Grave on a button, `size` points wide with the room around him. At rest he is a drawing. On his way his head is the
/// same drawing, leaning, and his eyes are shapes of four points, so nothing has to be drawn for the way.
pub(crate) fn face(p: &mut Painter, center: Vec2, size: f32, pose: &Pose, back: Color, ink: Color) {
    let still = Pose { triangle: pose.triangle, wink: pose.wink, ..Default::default() };
    let rests = match (pose.triangle, pose.wink) {
        _ if *pose != still => None,
        (1., _) => Some(Grave::Play),
        (0., 0.) => Some(Grave::Eyes { winks: false }),
        (0., 1.) => Some(Grave::Eyes { winks: true }),
        _ => None,
    };
    if let Some(sign) = rests {
        p.icon(center, size, Grave::Head, back);
        return p.icon(center, size, sign, ink);
    }
    let unit = size / f32::from(BUTTON_GRID);
    let corner = p.icon_center(center, size) - Vec2::splat(size / 2.);
    let on = |at: Vec2| corner + (at - BUTTON_FROM) * unit;
    let stance = Stance {
        around: on(NECK),
        stretch: vec2(1. + 0.05 * pose.squash, 1. - 0.1 * pose.squash),
        turn: pose.lean.to_radians(),
        shift: vec2(0., -pose.up * unit),
    };
    p.posed(center, size, stance, Grave::Head, back);
    for (i, at) in BARS.into_iter().enumerate() {
        let at = at + vec2(pose.look, 0.);
        let on = |at| stance.at(on(at));
        if pose.smile > 0. {
            smile(p, at + vec2([-2.4, 2.4][i] * pose.smile, 2.2 * pose.smile), pose, unit, on, ink);
            continue;
        }
        // The corners of the drawing are curves. A circle of this size takes away as much.
        let bar = (BAR, LEAN, 1.3);
        let eye = [(vec2(5.2, 11.6), LEAN, 0.45), (vec2(10.1, 5.1), 7.1, 0.45)][i];
        let to = |a: f32, b: f32| a + (b - a) * pose.wink;
        let round = to(bar.2, eye.2);
        let size = bar.0.lerp(eye.0, pose.wink) - Vec2::splat(2. * round);
        let eye = Bar {
            at: at.lerp(EYES[i], pose.wink),
            size: vec2(size.x, size.y * (1. - 0.86 * pose.shut)),
            lean: to(bar.1, eye.1),
            round,
        };
        let corners = eye.corners();
        let points = std::array::from_fn(|n| on(corners[n].lerp(PLAY_EYES[i][n], pose.triangle)));
        p.quad(points, (round + (PLAY_ROUND[i] - round) * pose.triangle) * unit, ink);
    }
}

/// One unit of the drawing of a large one, in points.
pub(crate) fn whole_unit(size: f32) -> f32 {
    size / f32::from(WHOLE_GRID)
}

/// The large Grave with his lines, as on the icon. `nap` is how deep he sleeps, from 0 to 1.
pub(crate) fn whole(p: &mut Painter, center: Vec2, size: f32, pose: &Pose, nap: f32, green: Color, ink: Color) {
    let unit = whole_unit(size);
    let corner = p.icon_center(center, size) - Vec2::splat(size / 2.);
    let on = |at: Vec2| corner + (at - WHOLE_FROM) * unit;
    let stance = Stance {
        around: on(NECK),
        stretch: vec2(1. + 0.05 * pose.squash, 1. - 0.1 * pose.squash),
        turn: (pose.lean + 2. * nap).to_radians(),
        // Any lower, and he would stick to his lines.
        shift: vec2(0., (0.8 * nap - pose.up) * unit),
    };
    if pose.lines == 0. {
        p.icon(center, size, Grave::Lines, green);
    } else {
        let follow = Stance { around: on(NECK), stretch: vec2(1., 1.), turn: 0., shift: vec2(0., pose.lines * unit) };
        p.posed(center, size, follow, Grave::Lines, green);
    }
    p.posed(center, size, stance, Grave::Whole, green);
    let shut = pose.shut.max(nap);
    for (i, at) in EYES.into_iter().enumerate() {
        let at = at + vec2(pose.look, pose.nod);
        let on = |at| stance.at(on(at));
        if pose.smile > 0. {
            smile(p, at + vec2(0., 2.2 * pose.smile), pose, unit, on, ink);
            continue;
        }
        let (open, lean) = [(vec2(5.2, 11.6), LEAN), (vec2(10.1, 5.1), 7.1)][i];
        let closed = (vec2(9., 2.8), 7.);
        let size = open.lerp(closed.0, shut);
        let round = 0.45 + 0.5 * shut;
        let eye = Bar {
            at: at + vec2(0., 2. * shut),
            size: size - Vec2::splat(2. * round),
            lean: lean + (closed.1 - lean) * shut,
            round,
        };
        p.quad(eye.corners().map(on), round * unit, ink);
    }
}

/// An eye that smiles, from the line of a closed one to an arch.
fn smile(p: &mut Painter, middle: Vec2, pose: &Pose, unit: f32, on: impl Fn(Vec2) -> Vec2, ink: Color) {
    let to = |a: f32, b: f32| a + (b - a) * pose.smile;
    let (half, high) = (to(1., 4.5), 4.6 * pose.smile.max(0.02));
    let radius = (half * half + high * high) / (2. * high);
    let open = half.atan2(radius - high);
    let lean = to(LEAN, 0.).to_radians();
    let around = on(middle + vec2(-lean.sin(), lean.cos()) * (radius - high));
    let start = -std::f32::consts::FRAC_PI_2 - open + lean + pose.lean.to_radians();
    p.arc(around, radius * unit, to(4., 2.7) * unit, start, 2. * open, ink, ink);
}

/// The eyes that close in turn while something is on its way, `time` seconds after they appeared: as for
/// [`Grave::Looks`], and how long that stays, if it does. The right one begins at once.
pub(crate) fn blink(time: f64) -> (i32, Option<f64>) {
    use crate::motion::{BLINK_CLOSED, BLINK_SECONDS};
    let half = BLINK_SECONDS / 2.;
    let (turn, part) = ((time.max(0.) / half) as u64, time.max(0.) % half / half);
    if part >= BLINK_CLOSED {
        return (0, Some((1. - part) * half));
    }
    let closed = (part / BLINK_CLOSED * std::f64::consts::PI).sin().powi(2);
    let step = (closed * BLINK as f64).round() as i32;
    (if turn % 2 == 0 { step } else { -step }, None)
}

impl Line {
    /// The piece between two parts of it, as a path.
    fn path(&self, from: f32, to: f32) -> String {
        let angle = |p: Vec2| (p.y - AROUND.y).atan2(p.x - AROUND.x);
        let (a, b) = (angle(self.from), angle(self.to));
        let at = |part: f32| {
            let angle = a + (b - a) * part;
            AROUND + vec2(angle.cos(), angle.sin()) * self.radius
        };
        let (from, to) = (at(from), at(to));
        format!("M{} {} A{r} {r} 0 0 1 {} {}", from.x, from.y, to.x, to.y, r = self.radius)
    }
}

/// An eye: a leaning bar with round corners.
struct Bar {
    at: Vec2,
    size: Vec2,
    lean: f32,
    round: f32,
}

impl Bar {
    fn corners(&self) -> [Vec2; 4] {
        let half = self.size * 0.5;
        [vec2(-half.x, -half.y), vec2(half.x, -half.y), vec2(half.x, half.y), vec2(-half.x, half.y)]
            .map(|p| turn(self.at + p, self.at, self.lean))
    }

    fn path(&self) -> String {
        rounded(self.corners(), self.round)
    }
}

/// The four corners of each eye of the icon, in the order of [`Bar::corners`].
fn corners(eyes: &str) -> [[Vec2; 4]; 2] {
    let numbers: Vec<f32> =
        eyes.split(|c: char| c.is_whitespace() || c.is_alphabetic()).filter_map(|n| n.parse().ok()).collect();
    std::array::from_fn(|eye| std::array::from_fn(|i| vec2(numbers[eye * 8 + i * 2], numbers[eye * 8 + i * 2 + 1])))
}

fn rounded(corners: [Vec2; 4], round: f32) -> String {
    let mut path = String::new();
    for i in 0..4 {
        let (before, corner, after) = (corners[(i + 3) % 4], corners[i], corners[(i + 1) % 4]);
        let towards = |to: Vec2| corner + (to - corner) * (round / (to - corner).length().max(0.01)).min(0.5);
        let (a, b) = (towards(before), towards(after));
        let first = if i == 0 { 'M' } else { 'L' };
        path += &format!("{first}{} {} Q{} {} {} {} ", a.x, a.y, corner.x, corner.y, b.x, b.y);
    }
    path + "Z "
}

fn turn(p: Vec2, around: Vec2, degrees: f32) -> Vec2 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let d = p - around;
    around + vec2(d.x * cos - d.y * sin, d.x * sin + d.y * cos)
}

/// The head as far as it stands above the line when he is `by` behind it: its walls are shorter, along their own lean.
/// Both lower corners stay round.
fn short(head: &str, by: f32) -> String {
    let mut point = 0;
    let of = |p: Vec2| {
        point += 1;
        // The outline begins at the lower left. Eight points from there it has come down the other wall.
        match point - 1 {
            i @ 1..=7 => p + vec2(-0.183 + 0.006 * (i as f32 / 7.), 1.) * by,
            _ => p,
        }
    };
    moved(head, of).to_owned()
}

/// The same path with every point somewhere else. Knows what the icon needs: absolute commands and round arcs.
fn moved(path: &str, mut to: impl FnMut(Vec2) -> Vec2) -> &'static str {
    let mut out = String::new();
    let mut rest = path;
    while let Some(at) = rest.find(|c: char| c.is_ascii_alphabetic()) {
        let command = rest.as_bytes()[at] as char;
        rest = &rest[at + 1..];
        let end = rest.find(|c: char| c.is_ascii_alphabetic()).unwrap_or(rest.len());
        let mut numbers = rest[..end].split_whitespace().filter_map(|n| n.parse::<f32>().ok());
        out.push(command);
        if command == 'A' {
            numbers.by_ref().take(5).for_each(|n| out += &format!("{n} "));
        }
        while let (Some(x), Some(y)) = (numbers.next(), numbers.next()) {
            let p = to(vec2(x, y));
            out += &format!("{} {} ", p.x, p.y);
        }
        rest = &rest[end..];
    }
    out.leak()
}
