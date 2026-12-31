//! Per-window miniplayer choices. Resizing never discards a preference.
#[derive(Default)]
pub struct Miniplayer {
    pub settings: bool,
    pub plain: bool,
    pub queue: bool,
    pub lyrics: bool,
    pub rtl: bool,
    pub split: Option<f32>,
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Layout {
    Strip,
    Compact,
    Cover,
    Queue,
}

impl Miniplayer {
    pub fn layout(&self, height: f32, ad: bool) -> Layout {
        if height <= 132.0 {
            Layout::Strip
        } else if height <= 170.0 {
            Layout::Compact
        } else if self.queue && height >= 499.0 && !ad {
            Layout::Queue
        } else {
            Layout::Cover
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resizing_and_ads_do_not_forget_the_queue() {
        let m = Miniplayer { queue: true, ..Default::default() };
        for (height, layout) in [
            (132., Layout::Strip),
            (133., Layout::Compact),
            (170., Layout::Compact),
            (171., Layout::Cover),
            (498., Layout::Cover),
            (499., Layout::Queue),
        ] {
            assert_eq!(m.layout(height, false), layout);
        }
        assert_eq!(m.layout(500., true), Layout::Cover);
        assert_eq!(m.layout(500., false), Layout::Queue);
    }
}
