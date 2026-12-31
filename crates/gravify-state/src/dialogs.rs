//! Inputs from the host. The picker, decoding and upload run away from the frame.
use gravify_model::ImageSet;

#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    pub preview: ImageSet,
    /// Opaque handle owned by the host, never a file path.
    pub handle: u64,
    pub mime: String,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CoverError {
    Format,
    FileSize,
    Small,
    Big,
    Upload,
}

impl Cover {
    pub fn validate(&self) -> Result<(), CoverError> {
        if !matches!(self.mime.as_str(), "image/jpeg" | "image/png") {
            Err(CoverError::Format)
        } else if self.bytes > 10 * 1024 * 1024 {
            Err(CoverError::FileSize)
        } else if self.width.min(self.height) < 300 {
            Err(CoverError::Small)
        } else if self.width.max(self.height) > 10_000 {
            Err(CoverError::Big)
        } else {
            Ok(())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SleepTimer {
    Minutes(u8),
    EndOfItem,
    Off,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TimerOptions {
    pub duration: bool,
    pub end: bool,
    pub clear: bool,
    pub active: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_limits_are_inclusive_on_both_axes() {
        let mut c = Cover {
            preview: Default::default(),
            handle: 1,
            mime: "image/png".into(),
            bytes: 10 * 1024 * 1024,
            width: 300,
            height: 10000,
        };
        assert_eq!(c.validate(), Ok(()));
        c.height += 1;
        assert_eq!(c.validate(), Err(CoverError::Big));
        c.width -= 1;
        assert_eq!(c.validate(), Err(CoverError::Small));
        c.bytes += 1;
        assert_eq!(c.validate(), Err(CoverError::FileSize));
        c.mime = "image/gif".into();
        assert_eq!(c.validate(), Err(CoverError::Format));
    }
}
