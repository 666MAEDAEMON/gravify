//! Text in the registry of the current user, and the two things that are switched on there: the start at sign-in and
//! `spotify:` links. Behavior: `docs/spec/window-and-native.md` sections 4.2 and 5.1.

use ::windows::core::{HSTRING, PCWSTR};
use ::windows::Win32::Foundation::ERROR_SUCCESS;
use ::windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegDeleteTreeW, RegGetValueW, RegSetKeyValueW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    REG_SZ, RRF_RT_REG_DWORD, RRF_RT_REG_SZ,
};
use gravify_runtime::Autostart;

pub fn read(key: &str, name: &str) -> Option<String> {
    read_from(HKEY_CURRENT_USER, key, name)
}

/// The number that Windows goes by. The version it tells programs is an older one.
pub fn windows_build() -> Option<String> {
    read_from(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber")
}

fn read_from(root: HKEY, key: &str, name: &str) -> Option<String> {
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let mut bytes = 0u32;
    let get = |to: Option<*mut core::ffi::c_void>, bytes: &mut u32| unsafe {
        RegGetValueW(root, &key, &name, RRF_RT_REG_SZ, None, to, Some(bytes)) == ERROR_SUCCESS
    };
    if !get(None, &mut bytes) {
        return None;
    }
    let mut text = vec![0u16; (bytes as usize).div_ceil(2)];
    if !get(Some(text.as_mut_ptr().cast()), &mut bytes) {
        return None;
    }
    let end = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    Some(String::from_utf16_lossy(&text[..end]))
}

pub fn read_number(key: &str, name: &str) -> Option<u32> {
    let (mut value, mut bytes) = (0u32, 4u32);
    let to = Some((&raw mut value).cast());
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let got = unsafe { RegGetValueW(HKEY_CURRENT_USER, &key, &name, RRF_RT_REG_DWORD, None, to, Some(&mut bytes)) };
    (got == ERROR_SUCCESS).then_some(value)
}

/// An empty name is the default value of the key.
pub fn write(key: &str, name: &str, text: &str) -> Result<(), String> {
    let data: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let (key, name) = (HSTRING::from(key), HSTRING::from(name));
    let bytes = (data.len() * 2) as u32;
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, &key, &name, REG_SZ.0, Some(data.as_ptr().cast()), bytes) }
        .ok()
        .map_err(|e| e.message())
}

pub fn remove_value(key: &str, name: &str) {
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(key), &HSTRING::from(name)) };
}

pub fn remove_key(key: &str) {
    // An empty name would empty the whole registry of the user.
    if key.contains('\\') {
        let key = HSTRING::from(key);
        let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr())) };
    }
}

pub const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";

/// What Windows runs at sign-in, or nothing.
pub fn autostart_command(mode: Autostart, exe: &str) -> Option<String> {
    match mode {
        Autostart::Off => None,
        Autostart::Normal => Some(format!("\"{exe}\" --autostart")),
        Autostart::Minimized => Some(format!("\"{exe}\" --autostart --minimized")),
    }
}

pub fn set_autostart(key: &str, name: &str, mode: Autostart, exe: &str) -> Result<(), String> {
    let (old, new) = (read(key, name), autostart_command(mode, exe));
    match new {
        Some(command) if old.as_ref() != Some(&command) => write(key, name, &command),
        None if old.is_some() => {
            remove_value(key, name);
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Who opens addresses that start with `scheme:`. Another program that did so before gets them back.
pub struct Links<'a> {
    pub classes: &'a str,
    pub scheme: &'a str,
    /// Where the command of the other program is kept meanwhile.
    pub kept: &'a str,
}

pub const SPOTIFY_LINKS: Links<'static> =
    Links { classes: r"Software\Classes", scheme: "spotify", kept: r"Software\gravify\Links" };

impl Links<'_> {
    fn key(&self) -> String {
        format!(r"{}\{}", self.classes, self.scheme)
    }

    fn command_key(&self) -> String {
        format!(r"{}\shell\open\command", self.key())
    }

    pub fn set(&self, on: bool, exe: &str) -> Result<(), String> {
        let (command_key, ours) = (self.command_key(), format!("\"{exe}\" --protocol-uri=\"%1\""));
        let old = read(&command_key, "");
        let is_ours = old.as_ref() == Some(&ours);
        if on && !is_ours {
            // Another copy of gravify is nobody to give the links back to.
            if let Some(old) = old.filter(|o| !o.to_lowercase().contains("gravify")) {
                write(self.kept, self.scheme, &old)?;
            }
            if read(&self.key(), "").is_none() {
                write(&self.key(), "", "URL:spotify")?;
            }
            write(&self.key(), "URL Protocol", "")?;
            write(&command_key, "", &ours)?;
        }
        if !on && is_ours {
            match read(self.kept, self.scheme) {
                Some(old) => {
                    write(&command_key, "", &old)?;
                    remove_value(self.kept, self.scheme);
                }
                None => remove_key(&self.key()),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key nobody else uses, gone at the end.
    struct Invented(String);

    impl Invented {
        fn new(name: &str) -> Self {
            Self(format!(r"Software\GravifyTest-{name}-{}", std::process::id()))
        }
    }

    impl Drop for Invented {
        fn drop(&mut self) {
            remove_key(&self.0);
        }
    }

    #[test]
    fn autostart_writes_the_command_and_takes_it_back() {
        let key = Invented::new("run");
        let set = |mode| {
            set_autostart(&key.0, "gravify", mode, r"C:\a b\gravify.exe").unwrap();
            read(&key.0, "gravify")
        };
        assert_eq!(set(Autostart::Off), None);
        assert_eq!(set(Autostart::Normal).as_deref(), Some(r#""C:\a b\gravify.exe" --autostart"#));
        assert_eq!(set(Autostart::Minimized).as_deref(), Some(r#""C:\a b\gravify.exe" --autostart --minimized"#));
        assert_eq!(set(Autostart::Off), None);
    }

    #[test]
    fn links_go_back_to_the_program_that_had_them() {
        let key = Invented::new("links");
        let kept = format!(r"{}\kept", key.0);
        let links = Links { classes: &key.0, scheme: "invented", kept: &kept };
        let command = || read(&links.command_key(), "");

        // Nobody had them.
        links.set(false, "g.exe").unwrap();
        assert_eq!(command(), None);
        links.set(true, "g.exe").unwrap();
        assert_eq!(command().as_deref(), Some(r#""g.exe" --protocol-uri="%1""#));
        assert_eq!(read(&links.key(), "URL Protocol").as_deref(), Some(""));
        links.set(false, "g.exe").unwrap();
        assert_eq!(read(&links.key(), "URL Protocol"), None);

        // Somebody had them.
        write(&links.key(), "", "URL:other").unwrap();
        write(&links.command_key(), "", "other.exe %1").unwrap();
        links.set(true, "g.exe").unwrap();
        links.set(true, "g.exe").unwrap();
        assert!(command().unwrap().contains("g.exe"));
        links.set(false, "g.exe").unwrap();
        assert_eq!(command().as_deref(), Some("other.exe %1"));
        assert_eq!(read(&links.key(), "").as_deref(), Some("URL:other"));
        // Switched off, we leave alone what is not ours.
        links.set(false, "g.exe").unwrap();
        assert_eq!(command().as_deref(), Some("other.exe %1"));
    }
}
