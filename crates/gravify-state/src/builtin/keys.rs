//! Keys of the user's own for the player. They work in the window, beside those everybody has.

use serde::{Deserialize, Serialize};

macro_rules! orders {
    ($($item:ident, $key:literal, $name:literal;)+) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Order { $($item),+ }
        impl Order {
            pub const ALL: &'static [Self] = &[$(Self::$item),+];
            /// As it is written in the settings.
            fn key(self) -> &'static str { match self { $(Self::$item => $key),+ } }
            pub fn name(self) -> &'static str { match self { $(Self::$item => $name),+ } }
        }
    };
}

orders! {
    Play, "play", "Play / Pause";
    Next, "next", "Skip to next";
    Previous, "previous", "Skip to previous";
    Back, "back", "Seek backward";
    Forward, "forward", "Seek forward";
    Louder, "louder", "Raise volume";
    Quieter, "quieter", "Lower volume";
    Mute, "mute", "Mute";
    Like, "like", "Like";
    Shuffle, "shuffle", "Shuffle";
    Repeat, "repeat", "Repeat";
    Lyrics, "lyrics", "Lyrics";
}

/// What is done and the keys for it, such as "Ctrl+Shift+N".
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct OwnKeys(Vec<(String, String)>);

impl OwnKeys {
    pub fn of(&self, order: Order) -> Option<&str> {
        self.0.iter().find(|(what, _)| what == order.key()).map(|(_, keys)| &**keys)
    }

    pub fn order(&self, keys: &str) -> Option<Order> {
        Order::ALL.iter().copied().find(|order| self.of(*order) == Some(keys))
    }

    /// The same keys cannot do two things, so the other one loses them.
    pub(super) fn set(&mut self, order: Order, keys: Option<&str>) {
        self.0.retain(|(what, had)| what != order.key() && Some(&**had) != keys);
        self.0.extend(keys.map(|keys| (order.key().to_owned(), keys.to_owned())));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_do_one_thing_and_unknown_ones_of_a_newer_version_stay() {
        let mut keys: OwnKeys = serde_json::from_str(r#"[["dance","D"],["next","N"]]"#).unwrap();
        assert_eq!((keys.order("N"), keys.order("D")), (Some(Order::Next), None));
        keys.set(Order::Mute, Some("N"));
        assert_eq!((keys.order("N"), keys.of(Order::Next)), (Some(Order::Mute), None));
        keys.set(Order::Mute, None);
        assert_eq!(serde_json::to_string(&keys).unwrap(), r#"[["dance","D"]]"#);
    }
}
