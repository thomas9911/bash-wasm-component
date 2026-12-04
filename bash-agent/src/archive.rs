use std::io::{Cursor, Read};

use zip::ZipArchive;

pub const MAX_FILES: usize = 10_000;
pub const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Debug, PartialEq)]
pub struct File {
    pub path: String,
    pub content: String,
}

#[derive(Debug, Default, PartialEq)]
pub struct Extracted {
    pub files: Vec<File>,
    /// Entries that are not valid UTF-8 and cannot be loaded as text.
    pub skipped: Vec<String>,
}

/// Absolute location of an extracted file below the shell's working directory.
pub fn place(cwd: &str, path: &str) -> String {
    format!("{}/{path}", cwd.trim_end_matches('/'))
}

pub fn extract(bytes: &[u8]) -> Result<Extracted, String> {
    let mut archive =
        ZipArchive::new(Cursor::new(bytes)).map_err(|e| format!("invalid zip: {e}"))?;
    if archive.len() > MAX_FILES {
        return Err(format!("zip has more than {MAX_FILES} entries"));
    }

    let mut extracted = Extracted::default();
    let mut total: u64 = 0;
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|e| format!("invalid zip entry {index}: {e}"))?;
        if entry.is_dir() {
            continue;
        }
        // enclosed_name silently strips a leading `/`; absolute paths are rejected instead.
        // The sandbox filesystem is POSIX-style, so normalize Windows separators.
        let path = Some(entry.name_raw())
            .filter(|raw| !raw.starts_with(b"/"))
            .and_then(|_| entry.enclosed_name())
            .and_then(|p| p.to_str().map(|s| s.replace('\\', "/")))
            .ok_or_else(|| {
                format!(
                    "unsafe path in zip: {}",
                    String::from_utf8_lossy(entry.name_raw())
                )
            })?;

        total += entry.size();
        if total > MAX_TOTAL_BYTES {
            return Err(format!("zip exceeds {MAX_TOTAL_BYTES} bytes uncompressed"));
        }

        // Take guards against entries whose header understates their size.
        let mut data = Vec::new();
        entry
            .take(MAX_TOTAL_BYTES + 1)
            .read_to_end(&mut data)
            .map_err(|e| format!("cannot read {path}: {e}"))?;
        if data.len() as u64 > MAX_TOTAL_BYTES {
            return Err(format!("zip exceeds {MAX_TOTAL_BYTES} bytes uncompressed"));
        }

        match String::from_utf8(data) {
            Ok(content) => extracted.files.push(File { path, content }),
            Err(_) => extracted.skipped.push(path),
        }
    }
    Ok(extracted)
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use zip::{ZipWriter, write::SimpleFileOptions};

    use super::*;

    fn build_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in entries {
            if name.ends_with('/') {
                writer
                    .add_directory(*name, SimpleFileOptions::default())
                    .unwrap();
            } else {
                writer
                    .start_file(*name, SimpleFileOptions::default())
                    .unwrap();
                writer.write_all(data).unwrap();
            }
        }
        writer.finish().unwrap().into_inner()
    }

    #[test]
    fn extracts_nested_files_and_ignores_directories() {
        let zip = build_zip(&[
            ("src/", b""),
            ("src/main.rs", b"fn main() {}"),
            ("README.md", b"hi"),
        ]);

        let extracted = extract(&zip).unwrap();

        assert_eq!(
            extracted.files,
            vec![
                File {
                    path: "src/main.rs".into(),
                    content: "fn main() {}".into()
                },
                File {
                    path: "README.md".into(),
                    content: "hi".into()
                },
            ]
        );
        assert!(extracted.skipped.is_empty());
    }

    #[test]
    fn places_files_below_cwd() {
        assert_eq!(place("/home/user", "src/a.rs"), "/home/user/src/a.rs");
        assert_eq!(place("/home/user/", "a.rs"), "/home/user/a.rs");
        assert_eq!(place("/", "a.rs"), "/a.rs");
    }

    #[test]
    fn empty_zip_yields_nothing() {
        assert_eq!(extract(&build_zip(&[])).unwrap(), Extracted::default());
    }

    #[test]
    fn reports_non_utf8_entries_as_skipped() {
        let zip = build_zip(&[("img.bin", &[0xff, 0xfe, 0x00]), ("a.txt", b"a")]);

        let extracted = extract(&zip).unwrap();

        assert_eq!(extracted.skipped, vec!["img.bin".to_string()]);
        assert_eq!(extracted.files.len(), 1);
    }

    #[test]
    fn rejects_parent_traversal() {
        let err = extract(&build_zip(&[("../evil.txt", b"x")])).unwrap_err();
        assert!(err.contains("unsafe path"), "{err}");
    }

    #[test]
    fn rejects_absolute_paths() {
        let err = extract(&build_zip(&[("/etc/passwd", b"x")])).unwrap_err();
        assert!(err.contains("unsafe path"), "{err}");
    }

    #[test]
    fn rejects_corrupt_data() {
        let err = extract(b"definitely not a zip").unwrap_err();
        assert!(err.contains("invalid zip"), "{err}");
    }
}
