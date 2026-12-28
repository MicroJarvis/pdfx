//! Session-only native grant. The API may corroborate a local path, never choose one.
use super::{Error, Result, api::valid_key};
use pdfx_library::import::MAX_PDF_BYTES;
use std::{
    fs::{Metadata, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
};

#[derive(Clone)]
pub struct Storage {
    root: PathBuf,
    identity: Metadata,
}

#[derive(Clone)]
pub struct Attachment {
    pub key: String,
    pub name: String,
}

fn same(a: &Metadata, b: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        a.dev() == b.dev() && a.ino() == b.ino()
    }
    #[cfg(not(unix))]
    {
        a.created().is_ok() && a.created().ok() == b.created().ok()
    }
}

fn info(path: &Path) -> Result<Metadata> {
    let meta = path.symlink_metadata().map_err(|_| Error::Missing)?;
    if meta.is_symlink() {
        return Err(Error::Unsafe);
    }
    Ok(meta)
}
impl Storage {
    pub fn grant(path: &Path) -> Result<Self> {
        let root = path.canonicalize().map_err(|_| Error::Missing)?;
        let identity = info(&root)?;
        if !identity.is_dir()
            || root.file_name() != Some("storage".as_ref())
            || root.to_string_lossy().starts_with("//")
        {
            return Err(Error::Storage);
        }
        Ok(Self { root, identity })
    }
    fn check(&self, dir: &Path, path: &Path) -> Result<Metadata> {
        if !same(&info(&self.root)?, &self.identity) || !info(dir)?.is_dir() {
            return Err(Error::Unsafe);
        }
        let file = info(path)?;
        if !file.is_file() || path.canonicalize().ok().as_deref() != Some(path) {
            return Err(Error::Unsafe);
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if file.nlink() != 1 || file.dev() != self.identity.dev() {
                return Err(Error::Unsafe);
            }
        }
        if file.len() > MAX_PDF_BYTES {
            return Err(Error::Size);
        }
        Ok(file)
    }
    pub fn read(&self, file: &Attachment, url: Option<&str>) -> Result<Vec<u8>> {
        if !valid_key(&file.key) || !valid_name(&file.name) {
            return Err(Error::Unsafe);
        }
        let dir = self.root.join(&file.key);
        let path = dir.join(&file.name);
        if let Some(raw) = url {
            let raw = raw.trim();
            let parsed = tauri::Url::parse(raw).map_err(|_| Error::Unsafe)?;
            if !raw.starts_with("file:///")
                || raw.starts_with("file:////")
                || parsed.query().is_some()
                || parsed.fragment().is_some()
                || parsed.host().is_some()
                || parsed.to_file_path().ok().as_ref() != Some(&path)
            {
                return Err(Error::Unsafe);
            }
        }
        let before = self.check(&dir, &path)?;
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            #[cfg(target_os = "macos")]
            options.custom_flags(0x20000000 | 4); // O_NOFOLLOW_ANY | O_NONBLOCK
            #[cfg(target_os = "linux")]
            options.custom_flags(0o400000 | 0o4000); // O_NOFOLLOW | O_NONBLOCK
        }
        let input = options.open(&path).map_err(|_| Error::Missing)?;
        let stable = || -> Result<()> {
            for meta in [
                input.metadata().map_err(|_| Error::Missing)?,
                self.check(&dir, &path)?,
            ] {
                if !same(&before, &meta)
                    || before.len() != meta.len()
                    || before.modified().ok() != meta.modified().ok()
                {
                    return Err(Error::Changed);
                }
            }
            Ok(())
        };
        stable()?;
        let mut bytes = Vec::new();
        let mut reader = (&input).take(MAX_PDF_BYTES + 1);
        reader
            .by_ref()
            .take(5)
            .read_to_end(&mut bytes)
            .map_err(|_| Error::Missing)?;
        if bytes != b"%PDF-" {
            return Err(Error::InvalidPdf);
        }
        reader.read_to_end(&mut bytes).map_err(|_| Error::Missing)?;
        stable()?;
        if bytes.len() as u64 != before.len() {
            return Err(Error::Changed);
        }
        Ok(bytes)
    }
}

pub fn valid_name(name: &str) -> bool {
    name.len() <= 255
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
        && Path::new(name)
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
}
