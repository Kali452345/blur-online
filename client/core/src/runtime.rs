//! Secure extraction and integrity verification of the bundled Windows runtime
//! (EasyTier + wintun + WinDivert). Files are extracted to a temp directory,
//! verified against a compile-time manifest, then atomically promoted.

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub zip_sha256: String,
    pub files: Vec<FileEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FileEntry {
    pub name: String,
    pub sha256: String,
    pub size: u64,
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

pub fn sha256_file(path: &Path) -> io::Result<String> {
    let mut hasher = Sha256::new();
    let mut f = fs::File::open(path)?;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// True when every file still matches the manifest. The files run as
/// administrator, so a note that they were fine once is not enough.
pub fn is_ready(dest: &Path, manifest: &Manifest) -> bool {
    let marker = fs::read_to_string(dest.join(".verified"));
    marker.is_ok_and(|s| s.trim() == manifest.zip_sha256) && verify_files(dest, manifest).is_ok()
}

fn verify_files(dir: &Path, manifest: &Manifest) -> Result<(), String> {
    for f in &manifest.files {
        let path = dir.join(&f.name);
        let meta = fs::metadata(&path).map_err(|_| format!("runtime file missing: {}", f.name))?;
        if meta.len() != f.size {
            return Err(format!(
                "size mismatch for {} (want {}, got {})",
                f.name,
                f.size,
                meta.len()
            ));
        }
        let got = sha256_file(&path).map_err(|e| format!("hash {}: {e}", f.name))?;
        if !got.eq_ignore_ascii_case(&f.sha256) {
            return Err(format!("SHA256 mismatch for {}", f.name));
        }
    }
    Ok(())
}

/// Extract `zip_bytes` into `dest`, verifying every manifest hash.
pub fn extract_runtime(
    zip_bytes: &[u8],
    manifest: &Manifest,
    dest: &Path,
) -> Result<PathBuf, String> {
    if is_ready(dest, manifest) {
        return Ok(dest.to_path_buf());
    }
    let parent = dest
        .parent()
        .ok_or_else(|| "runtime destination has no parent".to_string())?;
    fs::create_dir_all(parent).map_err(|e| format!("create runtime parent: {e}"))?;

    static SEQ: AtomicU64 = AtomicU64::new(0);
    let tag = &manifest.zip_sha256[..manifest.zip_sha256.len().min(12)];
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp = parent.join(format!(
        ".runtime-tmp-{}-{}-{}",
        std::process::id(),
        tag,
        seq
    ));
    let _ = fs::remove_dir_all(&tmp);
    let result = unpack(zip_bytes, manifest, &tmp).and_then(|()| promote(&tmp, dest));
    if result.is_err() {
        let _ = fs::remove_dir_all(&tmp);
    }
    result.map(|()| dest.to_path_buf())
}

fn unpack(zip_bytes: &[u8], manifest: &Manifest, tmp: &Path) -> Result<(), String> {
    fs::create_dir_all(tmp).map_err(|e| format!("create temp runtime: {e}"))?;
    let reader = io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| format!("open runtime zip: {e}"))?;
    for i in 0..archive.len() {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("read runtime entry {i}: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        let name = entry
            .enclosed_name()
            .ok_or_else(|| format!("unsafe path in runtime zip: {}", entry.name()))?
            .to_path_buf();
        let out = tmp.join(&name);
        if let Some(p) = out.parent() {
            fs::create_dir_all(p).map_err(|e| format!("create {}: {e}", p.display()))?;
        }
        let mut file =
            fs::File::create(&out).map_err(|e| format!("create {}: {e}", out.display()))?;
        io::copy(&mut entry, &mut file).map_err(|e| format!("extract {}: {e}", out.display()))?;
    }
    verify_files(tmp, manifest)?;
    fs::write(tmp.join(".verified"), &manifest.zip_sha256).map_err(|e| e.to_string())
}

fn promote(tmp: &Path, dest: &Path) -> Result<(), String> {
    match fs::remove_dir_all(dest) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            return Err(format!(
                "the old runtime is in use, restart Windows and try again: {e}"
            ));
        }
        _ => {}
    }
    fs::rename(tmp, dest).map_err(|e| format!("promote runtime: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn build_zip() -> Vec<u8> {
        let mut buf = Vec::new();
        {
            let mut w = zip::ZipWriter::new(io::Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default();
            w.start_file("easytier-core.exe", opts).unwrap();
            w.write_all(b"fake-binary").unwrap();
            w.start_file("wintun.dll", opts).unwrap();
            w.write_all(b"fake-dll").unwrap();
            w.finish().unwrap();
        }
        buf
    }

    #[test]
    fn extracts_and_reverifies() {
        let zip = build_zip();
        let dir = std::env::temp_dir().join(format!("blur-online-zip-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let manifest = Manifest {
            version: "2.6.4".into(),
            zip_sha256: sha256_bytes(&zip),
            files: vec![
                FileEntry {
                    name: "easytier-core.exe".into(),
                    sha256: sha256_bytes(b"fake-binary"),
                    size: 11,
                },
                FileEntry {
                    name: "wintun.dll".into(),
                    sha256: sha256_bytes(b"fake-dll"),
                    size: 8,
                },
            ],
        };
        let out = extract_runtime(&zip, &manifest, &dir).unwrap();
        assert!(out.join("easytier-core.exe").is_file());
        assert!(is_ready(&dir, &manifest));
        // Cached extraction is returned without rewriting.
        extract_runtime(&zip, &manifest, &dir).unwrap();
        // A same-size swap is noticed on the next start and repaired.
        fs::write(dir.join("easytier-core.exe"), b"evil-binary").unwrap();
        assert!(!is_ready(&dir, &manifest));
        extract_runtime(&zip, &manifest, &dir).unwrap();
        assert_eq!(
            fs::read(dir.join("easytier-core.exe")).unwrap(),
            b"fake-binary"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rejects_hash_mismatch_and_traversal() {
        let zip = build_zip();
        let dir = std::env::temp_dir().join(format!("blur-online-zip-bad-{}", std::process::id()));
        let bad_dir =
            std::env::temp_dir().join(format!("blur-online-zip-hash-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&bad_dir);
        let manifest = Manifest {
            version: "2.6.4".into(),
            zip_sha256: sha256_bytes(&zip),
            files: vec![FileEntry {
                name: "easytier-core.exe".into(),
                sha256: "00".repeat(32),
                size: 11,
            }],
        };
        assert!(extract_runtime(&zip, &manifest, &bad_dir).is_err());

        let mut buf = Vec::new();
        {
            let mut w = zip::ZipWriter::new(io::Cursor::new(&mut buf));
            let opts = SimpleFileOptions::default();
            w.start_file("../escape", opts).unwrap();
            w.write_all(b"x").unwrap();
            w.finish().unwrap();
        }
        let m = Manifest {
            version: "x".into(),
            zip_sha256: sha256_bytes(&buf),
            files: vec![],
        };
        let bad = extract_runtime(&buf, &m, &dir);
        assert!(bad.is_err(), "path traversal must be rejected");
        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&bad_dir);
    }
}
