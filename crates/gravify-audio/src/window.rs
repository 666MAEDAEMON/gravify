//! A stretch of a file in memory that is searched for the beginnings of pages and frames.

use crate::decode::Fault;
use crate::stream::Reader;
use std::io::{Read, Seek, SeekFrom};

pub(crate) const READ: usize = 8 * 1024;

pub(crate) struct Window {
    pub reader: Reader,
    /// Where `buf` starts in the file.
    pub base: u64,
    pub buf: Vec<u8>,
}

impl Window {
    pub fn new(reader: Reader) -> Self {
        Self { reader, base: 0, buf: Vec::new() }
    }

    pub fn go(&mut self, at: u64) -> Result<(), Fault> {
        self.reader.seek(SeekFrom::Start(at))?;
        self.base = at;
        self.buf.clear();
        Ok(())
    }

    /// Whether so many bytes follow. What was read stays when it fails, so that the same call can be made again.
    pub fn fill(&mut self, n: usize) -> Result<bool, Fault> {
        while self.buf.len() < n {
            let had = self.buf.len();
            self.buf.resize(had + READ, 0);
            let read = self.reader.read(&mut self.buf[had..]);
            self.buf.truncate(had + *read.as_ref().unwrap_or(&0));
            if read? == 0 {
                return Ok(false);
            }
        }
        Ok(true)
    }

    pub fn drop_front(&mut self, n: usize) {
        self.buf.drain(..n);
        self.base += n as u64;
    }
}
