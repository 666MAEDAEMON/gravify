//! How a sound output of Windows is connected. The picker names some of them by that and not by their name.
use gravify_state::settings::Link;
use windows::core::{Result, GUID, HSTRING};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{
    DigitalAudioDisplayDevice, Headphones, Headset, IMMDeviceEnumerator, MMDeviceEnumerator,
    PKEY_AudioEndpoint_FormFactor,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED, STGM_READ};

/// The part of Windows that found the device, such as `USB` or `HDAUDIO`.
const ENUMERATOR: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 24 };

/// For ids with the prefix of the borrowed player. What cannot be read is unknown.
pub fn link(id: &str) -> (Link, bool) {
    read(id.split_once(':').map_or(id, |(_, id)| id)).unwrap_or_default()
}

fn read(id: &str) -> Result<(Link, bool)> {
    unsafe {
        // It may have been done on this thread already.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let known = devices.GetDevice(&HSTRING::from(id))?.OpenPropertyStore(STGM_READ)?;
        let form = u32::try_from(&known.GetValue(&PKEY_AudioEndpoint_FormFactor)?)? as i32;
        let found_by = known.GetValue(&ENUMERATOR).map(|v| v.to_string()).unwrap_or_default();
        Ok((sort(form, &found_by), form == Headphones.0 || form == Headset.0))
    }
}

fn sort(form: i32, found_by: &str) -> Link {
    match found_by.to_ascii_uppercase().as_str() {
        _ if form == DigitalAudioDisplayDevice.0 => Link::Display,
        "USB" => Link::Usb,
        "HDAUDIO" | "INTELAUDIO" | "PCI" => Link::BuiltIn,
        name if name.starts_with("BTH") => Link::Bluetooth,
        "ROOT" | "SWD" => Link::Virtual,
        _ => Link::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_connection_follows_from_who_found_the_device() {
        let speakers = 1;
        for (found_by, link) in [
            ("HDAUDIO", Link::BuiltIn),
            ("USB", Link::Usb),
            ("BTHENUM", Link::Bluetooth),
            ("BTHHFENUM", Link::Bluetooth),
            ("ROOT", Link::Virtual),
            ("", Link::Unknown),
        ] {
            assert_eq!(sort(speakers, found_by), link, "{found_by}");
        }
        assert_eq!(sort(DigitalAudioDisplayDevice.0, "HDAUDIO"), Link::Display);
        assert_eq!(link("wasapi:nothing"), (Link::Unknown, false));
    }

    /// `cargo test -p gravify-engine outputs -- --ignored --nocapture` says it for the outputs of this PC, without names.
    #[test]
    #[ignore = "needs the sound outputs of this PC"]
    fn outputs_of_this_pc() {
        let usual = rustify_audio::Player::usual_output();
        for (id, _) in rustify_audio::Player::outputs() {
            println!("{:?} usual={}", link(&id), usual.as_ref() == Some(&id));
        }
    }
}
