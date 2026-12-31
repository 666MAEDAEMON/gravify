//! How fast a song goes by: at one speed, or at one after the other.

#[derive(Clone, Copy, Debug, PartialEq)]
struct Leg {
    /// Seconds that were heard until here, and the place in the song.
    at: f64,
    place: f64,
    speed: f64,
}

/// Which place of a song is heard after how many seconds, counted from where it starts to be heard.
#[derive(Clone, Debug, PartialEq)]
pub struct Course(Vec<Leg>);

impl Course {
    pub fn steady(speed: f64) -> Self {
        Self(vec![Leg { at: 0.0, place: 0.0, speed }])
    }

    /// From here on it goes at another speed. `at` has to be later than in the call before.
    pub fn then(mut self, at: f64, speed: f64) -> Self {
        let place = self.place(at);
        self.0.push(Leg { at, place, speed });
        self
    }

    fn leg(&self, at: f64) -> Leg {
        self.0[self.0.partition_point(|l| l.at <= at).max(1) - 1]
    }

    pub fn place(&self, at: f64) -> f64 {
        let leg = self.leg(at);
        leg.place + (at - leg.at) * leg.speed
    }

    /// When a place is heard.
    pub fn at(&self, place: f64) -> f64 {
        let leg = self.0[self.0.partition_point(|l| l.place <= place).max(1) - 1];
        leg.at + (place - leg.place) / leg.speed
    }

    pub fn speed(&self, at: f64) -> f64 {
        self.leg(at).speed
    }

    /// The next change of the speed after a moment, and the new speed.
    pub fn next(&self, at: f64) -> Option<(f64, f64)> {
        self.0.get(self.0.partition_point(|l| l.at <= at)).map(|l| (l.at, l.speed))
    }

    /// The slowest and the fastest it gets.
    pub fn range(&self) -> (f64, f64) {
        self.0.iter().fold((f64::MAX, 0.0), |(low, high), l| (low.min(l.speed), high.max(l.speed)))
    }

    /// The same in other units.
    pub(crate) fn scaled(&self, at: f64, place: f64) -> Self {
        Self(
            self.0.iter().map(|l| Leg { at: l.at * at, place: l.place * place, speed: l.speed * place / at }).collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_leads_there_and_back() {
        let course = Course::steady(1.1).then(2.0, 1.05).then(3.0, 1.0);
        for (at, place) in [(0.0, 0.0), (1.0, 1.1), (2.0, 2.2), (3.0, 3.25), (10.0, 10.25)] {
            assert!((course.place(at) - place).abs() < 1e-12 && (course.at(place) - at).abs() < 1e-12);
        }
        assert_eq!((course.speed(0.0), course.speed(2.5), course.speed(3.0)), (1.1, 1.05, 1.0));
        assert_eq!((course.next(1.0), course.next(3.0), course.range()), (Some((2.0, 1.05)), None, (1.0, 1.1)));
        let frames = course.scaled(100.0, 50.0);
        assert!((frames.place(300.0) - 162.5).abs() < 1e-9 && (frames.speed(0.0) - 0.55).abs() < 1e-12);
    }
}
