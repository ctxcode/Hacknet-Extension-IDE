//! Embedded project templates for `hnx new` / "创建新扩展".
//!
//! The template is deliberately minimal and *must* pass `hnx check` with zero
//! errors. Unlike the old VSIX template, its starting mission does not call
//! `addRank` without a declared Faction (which crashes in normal play while
//! passing VerificationTests).

use std::fs;
use std::path::Path;

pub struct TemplateFile {
    pub rel_path: &'static str,
    pub bytes: &'static [u8],
    pub text: bool,
}

const TEMPLATE_DIR: &str = "../../../templates/extension-basic";

macro_rules! text_file {
    ($rel:literal) => {
        TemplateFile {
            rel_path: $rel,
            bytes: include_bytes!(concat!("../../../templates/extension-basic/", $rel)),
            text: true,
        }
    };
}

macro_rules! binary_file {
    ($rel:literal) => {
        TemplateFile {
            rel_path: $rel,
            bytes: include_bytes!(concat!("../../../templates/extension-basic/", $rel)),
            text: false,
        }
    };
}

pub fn basic_template_files() -> Vec<TemplateFile> {
    let _ = TEMPLATE_DIR;
    vec![
        text_file!("ExtensionInfo.xml"),
        text_file!("Nodes/PlayerComp.xml"),
        text_file!("Nodes/ISP.xml"),
        text_file!("Nodes/MailServer.xml"),
        text_file!("Actions/StartingActions.xml"),
        text_file!("Missions/Mission-Start.xml"),
        binary_file!("Logo.png"),
    ]
}

pub fn basic_template_dirs() -> &'static [&'static str] {
    &[
        "Nodes",
        "Missions",
        "Actions",
        "Factions",
        "Themes",
        "People",
        "Web",
        "HackerScripts",
        "Docs",
        "Plugins",
    ]
}

#[derive(Debug)]
pub struct WrittenTemplate {
    pub created: Vec<String>,
    pub skipped_existing: Vec<String>,
}

#[derive(Debug, thiserror::Error)]
pub enum TemplateError {
    #[error("destination `{0}` already exists and is not empty (use overwrite to replace files)")]
    DestinationNotEmpty(String),
    #[error("invalid extension name: {0}")]
    InvalidName(String),
    #[error("invalid source extension: {0}")]
    InvalidSource(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}

/// Write the basic extension scaffold into `dest`.
///
/// With `overwrite == false`, existing files are skipped (never clobbered) and
/// any non-empty destination directory is rejected, mirroring the user-consent
/// rule for destructive operations.
pub fn write_basic_template(
    dest: &Path,
    extension_name: Option<&str>,
    overwrite: bool,
) -> Result<WrittenTemplate, TemplateError> {
    if let Some(name) = extension_name {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 128 {
            return Err(TemplateError::InvalidName(
                "name must be 1..=128 characters".into(),
            ));
        }
        if trimmed.chars().any(|c| c == '\0' || c == '<' || c == '>') {
            return Err(TemplateError::InvalidName(
                "name must not contain NUL, '<' or '>'".into(),
            ));
        }
    }
    if dest.exists() {
        let mut entries = fs::read_dir(dest)?;
        if entries.next().is_some() && !overwrite {
            return Err(TemplateError::DestinationNotEmpty(
                dest.display().to_string(),
            ));
        }
    }
    fs::create_dir_all(dest)?;
    for dir in basic_template_dirs() {
        fs::create_dir_all(dest.join(dir))?;
    }

    let mut created = Vec::new();
    let mut skipped_existing = Vec::new();
    for file in basic_template_files() {
        let target = dest.join(file.rel_path);
        if target.exists() && !overwrite {
            skipped_existing.push(file.rel_path.to_string());
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent)?;
        }
        if file.text {
            let mut text = String::from_utf8(file.bytes.to_vec())
                .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
            if file.rel_path == "ExtensionInfo.xml" {
                if let Some(name) = extension_name {
                    let escaped = xml_escape(name.trim());
                    text = text.replace("<Name>New Extension</Name>", &format!("<Name>{escaped}</Name>"));
                }
            }
            fs::write(&target, text)?;
        } else {
            fs::write(&target, file.bytes)?;
        }
        created.push(file.rel_path.to_string());
    }
    Ok(WrittenTemplate {
        created,
        skipped_existing,
    })
}

const IMPORT_SKIP_DIRS: &[&str] = &[
    ".git", ".hnx", "_audit", "snapshots", "node_modules", "target", "dist", ".vs", ".idea",
];

fn copy_extension_into(
    src: &Path,
    dest: &Path,
    rel: &str,
    overwrite: bool,
    created: &mut Vec<String>,
    skipped: &mut Vec<String>,
) -> Result<(), TemplateError> {
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let child_rel = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        if path.is_dir() {
            if IMPORT_SKIP_DIRS.contains(&name.to_ascii_lowercase().as_str()) {
                continue;
            }
            fs::create_dir_all(dest.join(&child_rel))?;
            copy_extension_into(&path, dest, &child_rel, overwrite, created, skipped)?;
        } else {
            let target = dest.join(&child_rel);
            if target.exists() && !overwrite {
                skipped.push(child_rel);
                continue;
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(&path, &target)?;
            created.push(child_rel);
        }
    }
    Ok(())
}

fn replace_name_tag(text: &str, name: &str) -> Option<String> {
    let start = text.find("<Name>")?;
    let after = start + "<Name>".len();
    let end_rel = text[after..].find("</Name>")?;
    let end = after + end_rel;
    let mut out = String::with_capacity(text.len() + name.len());
    out.push_str(&text[..start]);
    out.push_str("<Name>");
    out.push_str(&xml_escape(name.trim()));
    out.push_str(&text[end..]);
    Some(out)
}

/// 导入一个已有的 Hacknet 扩展目录到 `dest`（保留资源文件，跳过版本库/缓存目录）。
/// `rename` 非空时同步改写 `ExtensionInfo.xml` 的 `<Name>`。
pub fn import_extension(
    src: &Path,
    dest: &Path,
    rename: Option<&str>,
    overwrite: bool,
) -> Result<WrittenTemplate, TemplateError> {
    if !src.is_dir() || !src.join("ExtensionInfo.xml").is_file() {
        return Err(TemplateError::InvalidSource(format!(
            "{} 不是有效的扩展目录（缺少 ExtensionInfo.xml）",
            src.display()
        )));
    }
    if let Some(name) = rename {
        let trimmed = name.trim();
        if !trimmed.is_empty() {
            if trimmed.chars().count() > 128 {
                return Err(TemplateError::InvalidName("name must be 1..=128 characters".into()));
            }
            if trimmed.chars().any(|c| c == '\0' || c == '<' || c == '>') {
                return Err(TemplateError::InvalidName(
                    "name must not contain NUL, '<' or '>'".into(),
                ));
            }
        }
    }
    let src_canon = fs::canonicalize(src)?;
    if dest.exists() {
        let dest_canon = fs::canonicalize(dest)?;
        if dest_canon == src_canon || dest_canon.starts_with(&src_canon) {
            return Err(TemplateError::InvalidSource(
                "目标目录不能是源扩展目录或其子目录".into(),
            ));
        }
        let mut entries = fs::read_dir(dest)?;
        if entries.next().is_some() && !overwrite {
            return Err(TemplateError::DestinationNotEmpty(
                dest.display().to_string(),
            ));
        }
    }
    fs::create_dir_all(dest)?;
    let mut created = Vec::new();
    let mut skipped = Vec::new();
    copy_extension_into(src, dest, "", overwrite, &mut created, &mut skipped)?;

    if let Some(name) = rename.filter(|n| !n.trim().is_empty()) {
        let info = dest.join("ExtensionInfo.xml");
        if info.is_file() {
            let text = fs::read_to_string(&info)?;
            if let Some(next) = replace_name_tag(&text, name) {
                if next != text {
                    fs::write(&info, next)?;
                }
            }
        }
    }

    Ok(WrittenTemplate {
        created,
        skipped_existing: skipped,
    })
}

// ---------------------------------------------------------------------------
// 导出扩展为 zip（存储方式，不引入额外依赖；跳过 .git/.hnx 等内部目录）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ExportSummary {
    pub files: usize,
    pub bytes: u64,
}

const DOS_TIME: u16 = 0;
/// 固定时间戳 2026-01-01，保证同一份工程导出结果可复现。
const DOS_DATE: u16 = 0x5C21;

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

fn put_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn collect_export_files(
    dir: &Path,
    rel: &str,
    out: &mut Vec<(String, std::path::PathBuf)>,
) -> Result<(), TemplateError> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let child_rel = if rel.is_empty() {
            name.clone()
        } else {
            format!("{rel}/{name}")
        };
        let ft = entry.file_type()?;
        if ft.is_dir() {
            if IMPORT_SKIP_DIRS.contains(&name.to_ascii_lowercase().as_str()) {
                continue;
            }
            collect_export_files(&path, &child_rel, out)?;
        } else if ft.is_file() {
            out.push((child_rel, path));
        }
    }
    Ok(())
}

/// 把扩展目录打包成 zip（顶层带扩展目录名，解压到 `Extensions/` 即可使用）。
/// 跳过 `.git`、`.hnx` 等内部目录；同名输出文件若在工程内会被排除。
pub fn export_extension_zip(
    project_dir: &Path,
    out_zip: &Path,
) -> Result<ExportSummary, TemplateError> {
    if !project_dir.is_dir() || !project_dir.join("ExtensionInfo.xml").is_file() {
        return Err(TemplateError::InvalidSource(format!(
            "{} 不是有效的扩展目录（缺少 ExtensionInfo.xml）",
            project_dir.display()
        )));
    }
    let folder = project_dir
        .file_name()
        .map(|s| s.to_string_lossy().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "extension".to_string());
    let mut files: Vec<(String, std::path::PathBuf)> = Vec::new();
    collect_export_files(project_dir, "", &mut files)?;
    files.sort_by(|a, b| a.0.cmp(&b.0));
    if files.len() > u16::MAX as usize {
        return Err(TemplateError::InvalidSource("扩展文件数量过多".into()));
    }
    let out_abs = fs::canonicalize(out_zip).unwrap_or_else(|_| out_zip.to_path_buf());
    files.retain(|(_, path)| *path != out_zip && *path != out_abs);
    if let Some(parent) = out_zip.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let mut buf: Vec<u8> = Vec::with_capacity(64 * 1024);
    let mut central: Vec<u8> = Vec::new();
    let mut count: u16 = 0;
    let mut total_bytes: u64 = 0;
    for (rel, path) in &files {
        let data = fs::read(path)?;
        if data.len() > u32::MAX as usize {
            return Err(TemplateError::InvalidSource(format!(
                "文件过大，无法打包：{rel}"
            )));
        }
        let crc = crc32(&data);
        let name = format!("{folder}/{rel}");
        let name_bytes = name.as_bytes();
        if name_bytes.len() > u16::MAX as usize {
            return Err(TemplateError::InvalidSource("文件路径过长".into()));
        }
        let name_len = name_bytes.len() as u16;
        let size = data.len() as u32;
        let offset = buf.len() as u32;

        // 本地文件头
        put_u32(&mut buf, 0x0403_4b50);
        put_u16(&mut buf, 20);
        put_u16(&mut buf, 0x0800);
        put_u16(&mut buf, 0);
        put_u16(&mut buf, DOS_TIME);
        put_u16(&mut buf, DOS_DATE);
        put_u32(&mut buf, crc);
        put_u32(&mut buf, size);
        put_u32(&mut buf, size);
        put_u16(&mut buf, name_len);
        put_u16(&mut buf, 0);
        buf.extend_from_slice(name_bytes);
        buf.extend_from_slice(&data);

        // 中央目录项
        put_u32(&mut central, 0x0201_4b50);
        put_u16(&mut central, 20);
        put_u16(&mut central, 20);
        put_u16(&mut central, 0x0800);
        put_u16(&mut central, 0);
        put_u16(&mut central, DOS_TIME);
        put_u16(&mut central, DOS_DATE);
        put_u32(&mut central, crc);
        put_u32(&mut central, size);
        put_u32(&mut central, size);
        put_u16(&mut central, name_len);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0);
        put_u16(&mut central, 0);
        put_u32(&mut central, 0);
        put_u32(&mut central, offset);
        central.extend_from_slice(name_bytes);

        count += 1;
        total_bytes += data.len() as u64;
    }

    let cd_offset = buf.len() as u32;
    let cd_size = central.len() as u32;
    buf.extend_from_slice(&central);
    // 中央目录结束记录
    put_u32(&mut buf, 0x0605_4b50);
    put_u16(&mut buf, 0);
    put_u16(&mut buf, 0);
    put_u16(&mut buf, count);
    put_u16(&mut buf, count);
    put_u32(&mut buf, cd_size);
    put_u32(&mut buf, cd_offset);
    put_u16(&mut buf, 0);

    fs::write(out_zip, &buf)?;
    Ok(ExportSummary {
        files: files.len(),
        bytes: total_bytes,
    })
}

pub fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_writes_and_never_clobbers_without_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("MyExt");
        let written = write_basic_template(&root, Some("My Extension"), false).unwrap();
        assert_eq!(written.created.len(), 7);
        assert!(root.join("ExtensionInfo.xml").is_file());
        assert!(root.join("Nodes/PlayerComp.xml").is_file());
        assert!(root.join("Missions/Mission-Start.xml").is_file());
        assert!(root.join("Logo.png").is_file());
        let info = fs::read_to_string(root.join("ExtensionInfo.xml")).unwrap();
        assert!(info.contains("<Name>My Extension</Name>"));
        // second write without overwrite refuses because directory is non-empty
        assert!(matches!(
            write_basic_template(&root, None, false),
            Err(TemplateError::DestinationNotEmpty(_))
        ));
        // user modification survives a skip pass even with overwrite=false on empty? not applicable
        fs::write(root.join("Notes.txt"), "keep").unwrap();
        assert!(root.join("Notes.txt").is_file());
    }

    #[test]
    fn import_extension_copies_files_and_renames() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("SourceExt");
        write_basic_template(&src, Some("Old Name"), false).unwrap();
        fs::write(src.join("Plugins/readme.txt"), "keep me").unwrap();
        fs::create_dir_all(src.join(".git")).unwrap();
        fs::write(src.join(".git/config"), "[core]").unwrap();

        let dest = dir.path().join("Imported");
        let res = import_extension(&src, &dest, Some("Imported Name"), false).unwrap();
        assert!(dest.join("ExtensionInfo.xml").is_file());
        assert!(dest.join("Nodes/PlayerComp.xml").is_file());
        assert!(dest.join("Plugins/readme.txt").is_file());
        assert!(!dest.join(".git").exists());
        let info = fs::read_to_string(dest.join("ExtensionInfo.xml")).unwrap();
        assert!(info.contains("<Name>Imported Name</Name>"));
        assert!(res.created.iter().any(|p| p == "ExtensionInfo.xml"));

        // 目标非空且未允许覆盖时拒绝
        assert!(matches!(
            import_extension(&src, &dest, None, false),
            Err(TemplateError::DestinationNotEmpty(_))
        ));
        // 源无效时拒绝
        let empty = dir.path().join("Empty");
        fs::create_dir_all(&empty).unwrap();
        assert!(matches!(
            import_extension(&empty, &dir.path().join("Out"), None, false),
            Err(TemplateError::InvalidSource(_))
        ));
    }

    #[test]
    fn invalid_name_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("x");
        assert!(matches!(
            write_basic_template(&root, Some("   "), false),
            Err(TemplateError::InvalidName(_))
        ));
        assert!(matches!(
            write_basic_template(&root, Some("<bad>"), false),
            Err(TemplateError::InvalidName(_))
        ));
    }

    #[test]
    fn export_zip_packs_extension_and_skips_internal_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("DemoExt");
        write_basic_template(&root, Some("Demo"), false).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".git/config"), "secret").unwrap();
        fs::create_dir_all(root.join("Docs")).unwrap();
        fs::write(root.join("Docs/readme.txt"), "hello export").unwrap();

        let out = dir.path().join("DemoExt.zip");
        let summary = export_extension_zip(&root, &out).unwrap();
        assert_eq!(summary.files, 8); // 模板 7 个 + Docs/readme.txt
        let bytes = fs::read(&out).unwrap();
        assert_eq!(&bytes[0..4], b"PK\x03\x04");
        // 中央目录结束记录里应记录 8 个条目
        let eocd = bytes.len() - 22;
        assert_eq!(&bytes[eocd..eocd + 4], b"PK\x05\x06");
        assert_eq!(u16::from_le_bytes([bytes[eocd + 10], bytes[eocd + 11]]), 8);
        // 文件名在 zip 中带扩展目录前缀，且不含 .git
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("DemoExt/ExtensionInfo.xml"), "missing manifest entry");
        assert!(text.contains("DemoExt/Docs/readme.txt"), "missing docs entry");
        assert!(!text.contains("DemoExt/.git"), ".git must be skipped");

        // 无 manifest 的目录拒绝导出
        let empty = dir.path().join("Empty");
        fs::create_dir_all(&empty).unwrap();
        assert!(matches!(
            export_extension_zip(&empty, &dir.path().join("bad.zip")),
            Err(TemplateError::InvalidSource(_))
        ));
    }
}
