//! Optional capabilities reported by Connect.
use crate::{store::Text, Device};
use std::collections::HashMap;

/// A device can advertise an explicit reason why it cannot play this item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceStatus {
    PremiumRequired,
    NotInstalled,
    UnsupportedUri,
    MediaDisallow,
    Incompatible,
    NotAuthorized,
    Unavailable,
    AdPlaying,
    Narration,
    WakingUp,
    TimedOutWakeup,
    ManagedAccount,
    UnsupportedVersion,
    Unknown,
}

/// A device with both protocols can let Spotify choose or prefer one protocol.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Incarnation {
    #[default]
    Auto,
    Connect,
    Cast,
}

/// Extra flags from discovery are keyed by the original Connect device identifier.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceFeatures {
    pub status: Option<DeviceStatus>,
    pub supports_logout: bool,
    /// None when the device does not support both protocols.
    pub preferred: Option<Incarnation>,
}

/// A validated device action for the host to deliver to Connect.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceRequest {
    Logout(Text),
    Prefer { device: Text, incarnation: Incarnation },
}

/// Requests wait for the host to consume them, while reports remain authoritative.
#[derive(Default)]
pub struct DeviceControls {
    pub features: HashMap<Text, DeviceFeatures>,
    pending: std::collections::VecDeque<DeviceRequest>,
}

impl DeviceControls {
    pub fn take_request(&mut self) -> Option<DeviceRequest> {
        self.pending.pop_front()
    }

    pub(crate) fn request(&mut self, mut request: DeviceRequest, devices: &[Device]) {
        match &mut request {
            DeviceRequest::Logout(id) => {
                if !devices.iter().any(|d| d.id == *id && !d.local && d.other_network)
                    || !self.features.get(id).is_some_and(|f| f.supports_logout)
                {
                    return;
                }
            }
            DeviceRequest::Prefer { device, incarnation } => {
                let Some(features) = self.features.get_mut(device) else { return };
                if !devices.iter().any(|d| d.id == *device && !d.local && !d.offline && !d.restricted && !d.connecting)
                    || features.status.is_some()
                    || features.preferred.is_none_or(|old| old == *incarnation)
                {
                    return;
                }
                features.preferred = Some(*incarnation);
                if let Some(id) = device.strip_prefix("cluster_") {
                    *device = id.into();
                }
            }
        }
        self.pending.push_back(request);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        jam::{Intent, Notice},
        Action, App, Effect, Event, Message, SavedPanels,
    };
    #[test]
    fn stale_device_menu_cannot_control_another_device() {
        let mut app = App::new(1440, &Default::default());
        app.handle(Event::SignedIn, 0.);
        let id: Text = "cluster_room".into();
        app.handle(
            Event::DeviceFeatures(
                [(
                    id.clone(),
                    DeviceFeatures { supports_logout: true, preferred: Some(Incarnation::Auto), ..Default::default() },
                )]
                .into(),
            ),
            0.,
        );
        app.act(Action::Device(DeviceRequest::Logout(id.clone())), 0.);
        assert_eq!(app.device_controls.take_request(), None);
        app.handle(Event::Devices([Device { id: id.clone(), ..Default::default() }].into()), 0.);
        let prefer = Action::Device(DeviceRequest::Prefer { device: id, incarnation: Incarnation::Cast });
        app.act(prefer.clone(), 0.);
        app.act(prefer, 0.);
        assert_eq!(
            app.device_controls.take_request(),
            Some(DeviceRequest::Prefer { device: "room".into(), incarnation: Incarnation::Cast })
        );
        assert_eq!(app.device_controls.take_request(), None);
    }

    #[test]
    fn connect_features_enable_logout_only_for_other_networks_and_clear_on_sign_out() {
        let mut app = App::new(1440, &Default::default());
        app.handle(Event::SignedIn, 0.);
        let far = DeviceFeatures { supports_logout: true, ..Default::default() };
        app.handle(Event::DeviceFeatures([("far".into(), far)].into()), 0.);
        app.handle(Event::Devices([Device { id: "far".into(), other_network: true, ..Default::default() }].into()), 0.);
        app.act(Action::Device(DeviceRequest::Logout("far".into())), 0.);
        assert_eq!(app.device_controls.take_request(), Some(DeviceRequest::Logout("far".into())));
        app.handle(Event::SignedOut, 0.);
        assert!(app.device_controls.features.is_empty());
    }

    #[test]
    fn queue_dismissal_is_saved_and_reminder_lasts_five_seconds() {
        let mut app = App::new(1440, &SavedPanels::default());
        app.handle(Event::SignedIn, 0.);
        assert_eq!(app.act(Action::Jam(Intent::DismissBanner(true)), 2.), [Effect::SavePanels]);
        let toast = &app.toasts.shown()[0];
        assert_eq!(toast.text, Message::Jam(Notice::Dismissed));
        assert_eq!(toast.leaves_at, 7.);
        assert!(App::new(1440, &app.panels.save()).panels.jam_dismissed[0]);
    }
}
