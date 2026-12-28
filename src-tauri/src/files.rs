//! Writing files that only the user can read.

use std::{
    fs,
    io::{self, Write},
    path::Path,
};

/// Replaces the file, but never leaves half of one behind.
pub fn write(dir: &Path, name: &str, content: &[u8]) -> io::Result<()> {
    create_dir(dir)?;
    let new = dir.join(format!("{name}.new"));
    // It may be left over, with other permissions.
    let _ = fs::remove_file(&new);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(&new)?.write_all(content)?;
    fs::rename(new, dir.join(name))
}

/// On Windows, only the user can read their folder for programs anyway.
pub fn create_dir(dir: &Path) -> io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Puts a file aside that cannot be read, so that nothing overwrites it.
pub fn put_aside(file: &Path) {
    let _ = fs::rename(file, file.with_extension("broken.json"));
}
