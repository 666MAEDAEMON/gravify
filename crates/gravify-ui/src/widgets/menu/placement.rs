//! Desktop layout V2. Both panels stay reachable in a short window.
use rust_glass::{rect, Rect, Vec2};

pub(crate) fn root(at: Vec2, size: Vec2, screen: Rect) -> Rect {
    let size = size.min(screen.size());
    let fits_below = at.y + size.y <= screen.max.y;
    let above = at.y - screen.min.y;
    let below = screen.max.y - at.y;
    let y = if fits_below || below >= above { at.y } else { at.y - size.y };
    rect(at.x, y, size.x, size.y).clamp_inside(screen)
}

/// Beside the parent and level with the trigger: from its top down in the upper half of the window, from its bottom
/// up in the lower half. It never starts higher than 12 px below the top of the parent, unless the window is too short.
pub(crate) fn child(parent: Rect, trigger: Rect, size: Vec2, screen: Rect) -> Rect {
    let size = size.min(screen.size());
    let right = parent.max.x - 4.;
    let left = parent.min.x - size.x;
    let x = if right + size.x <= screen.max.x || left < screen.min.x && parent.center().x <= screen.center().x {
        right
    } else {
        left
    };
    let y = if trigger.center().y < screen.center().y { trigger.min.y } else { trigger.max.y - size.y };
    rect(x, y.max(parent.min.y + 12.), size.x, size.y).clamp_inside(screen)
}

/// Does the pointer's trajectory cross the near edge of the submenu?
pub(crate) fn towards(from: Vec2, to: Vec2, child: Rect) -> bool {
    let edge = if from.x < child.min.x { child.min.x } else { child.max.x };
    let dx = to.x - from.x;
    if dx.abs() < 0.01 {
        return false;
    }
    let factor = (edge - from.x) / dx;
    let y = from.y + factor * (to.y - from.y);
    factor >= 1. && (child.min.y..=child.max.y).contains(&y)
}

/// A pointer on its way from the row that opened a menu into that menu. Rows it passes over do not take over as long as
/// it aims at the menu and comes closer.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Crossing {
    /// The last point inside the row.
    from: Option<Vec2>,
    /// How far from the menu the pointer was at its closest, and when it came there.
    closest: Option<(f32, f64)>,
}

impl Crossing {
    /// How long the menu stays if the pointer does not move on. Nothing if it is not on its way there.
    pub fn left(&mut self, p: Vec2, trigger: Rect, child: Rect, now: f64) -> Option<f64> {
        if trigger.contains(p) {
            *self = Self { from: Some(p), closest: None };
            return None;
        }
        if child.contains(p) {
            // On the way back out the rows count at once.
            *self = Self::default();
            return None;
        }
        self.from.filter(|&from| towards(from, p, child))?;
        let away = if p.x < child.min.x { child.min.x - p.x } else { p.x - child.max.x };
        let since = match self.closest {
            Some((closest, since)) if away >= closest => since,
            _ => {
                self.closest = Some((away, now));
                now
            }
        };
        Some(crate::motion::MENU_CROSSING - (now - since)).filter(|&left| left > 0.)
    }

    /// The pointer was on its way at least once, so the row it stopped on counts although it does not move.
    pub fn begun(&self) -> bool {
        self.closest.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_glass::vec2;

    #[test]
    fn a_menu_waits_for_a_pointer_that_comes_closer() {
        let (trigger, child) = (rect(100., 100., 200., 32.), rect(300., 92., 200., 300.));
        let mut way = Crossing::default();
        assert_eq!(way.left(vec2(240., 150.), trigger, child, 0.), None, "it did not come from the row");
        assert_eq!(way.left(vec2(200., 120.), trigger, child, 0.), None);
        for n in 1..9 {
            let p = vec2(200. + 11. * n as f32, 120. + 13. * n as f32);
            let left = way.left(p, trigger, child, f64::from(n) * 0.1);
            assert_eq!(left.is_some(), !trigger.contains(p), "{n}");
        }
        let still = vec2(288., 224.);
        assert!(way.left(still, trigger, child, 0.8 + crate::motion::MENU_CROSSING * 0.9).is_some());
        assert_eq!(way.left(still, trigger, child, 0.8 + crate::motion::MENU_CROSSING * 1.1), None);
        way.left(vec2(200., 120.), trigger, child, 2.);
        assert_eq!(way.left(vec2(195., 150.), trigger, child, 2.1), None, "straight down is another row");
    }

    #[test]
    fn submenus_stand_where_the_captures_show_them() {
        let screen = rect(0., 0., 1440., 900.).shrink(12.);
        let small = rect(0., 0., 800., 600.).shrink(12.);
        let row = |parent: Rect, y: f32| rect(parent.min.x + 8., parent.min.y + 8. + y, parent.width() - 16., 32.);
        for (parent, y, size, screen, expected) in [
            // Share of an album: level with the bottom of the trigger.
            (rect(762., 422., 233., 242.), 194., vec2(176., 80.), screen, vec2(991., 576.)),
            // Sleep timer of a song: level with the top.
            (rect(914., 164., 277., 434.), 192., vec2(176., 240.), screen, vec2(1187., 364.)),
            // Share of a show: held back by the top of the parent.
            (rect(559., 421., 173., 80.), 32., vec2(176., 80.), screen, vec2(728., 433.)),
            // The playlist search: held back by the parent, and by the window.
            (rect(914., 164., 277., 434.), 0., vec2(250., 490.), screen, vec2(664., 176.)),
            (rect(762., 422., 233., 242.), 113., vec2(250., 490.), screen, vec2(991., 398.)),
            // No room at the right.
            (rect(406., 247., 246., 225.), 177., vec2(176., 80.), small, vec2(230., 384.)),
        ] {
            assert_eq!(child(parent, row(parent, y), size, screen).min, expected);
        }
    }

    #[test]
    fn a_menu_larger_than_the_window_fills_it() {
        let screen = rect(0., 0., 1440., 900.).shrink(10.);
        assert_eq!(root(Vec2::ZERO, vec2(1500., 950.), screen), screen);
        assert_eq!(root(vec2(1435., 850.), vec2(262., 434.), screen).max.x, screen.max.x);
    }

    #[test]
    fn crossing_a_sibling_only_protects_motion_toward_the_child() {
        let child = rect(300., 100., 200., 300.);
        let at = vec2(220., 160.);
        assert!(towards(at, vec2(250., 190.), child));
        assert!(!towards(at, vec2(215., 190.), child));
        assert!(!towards(at, vec2(225., 210.), child));
        assert!(towards(vec2(580., 160.), vec2(550., 190.), child));
    }
}
