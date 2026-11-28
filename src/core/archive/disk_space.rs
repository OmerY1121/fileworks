use std::io::{self, Seek, SeekFrom, Write};
use std::path::Path;

pub(super) const RESERVED_BYTES: u64 = 64 * 1024 * 1024;
const WRITE_INTERVAL: u64 = 4 * 1024 * 1024;

fn verify_space(available: u64, required: u64) -> io::Result<()> {
    if available < RESERVED_BYTES || required > available - RESERVED_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::StorageFull,
            format!(
                "Insufficient disk space: \
                 {required} bytes required, \
                 {available} bytes available, \
                 {RESERVED_BYTES} bytes reserved"
            ),
        ));
    }

    Ok(())
}

pub(super) fn ensure_space(directory: &Path, required: u64) -> io::Result<()> {
    verify_space(fs2::available_space(directory)?, required)
}

struct SpaceWriter<W, F> {
    inner: W,
    probe: F,
    remaining: u64,
}

impl<W, F> SpaceWriter<W, F> {
    fn new(inner: W, probe: F) -> Self {
        Self {
            inner,
            probe,
            remaining: 0,
        }
    }
}

impl<W, F> Write for SpaceWriter<W, F>
where
    W: Write,
    F: FnMut() -> io::Result<u64>,
{
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        if buffer.is_empty() {
            return Ok(0);
        }

        if self.remaining == 0 {
            let available = (self.probe)()?;

            verify_space(available, 1)?;

            self.remaining = (available - RESERVED_BYTES).min(WRITE_INTERVAL);
        }

        let count = buffer.len().min(self.remaining as usize);

        let written = self.inner.write(&buffer[..count])?;

        self.remaining -= written as u64;

        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

impl<W, F> Seek for SpaceWriter<W, F>
where
    W: Seek,
{
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        self.inner.seek(position)
    }
}

pub(super) fn seekable_space_writer<'a, W>(output: W, directory: &'a Path) -> impl Write + Seek + 'a
where
    W: Write + Seek + 'a,
{
    SpaceWriter::new(output, move || fs2::available_space(directory))
}

pub(super) fn space_writer<'a, W: Write + 'a>(output: W, directory: &'a Path) -> impl Write + 'a {
    SpaceWriter::new(output, move || fs2::available_space(directory))
}

#[cfg(test)]
mod tests;
