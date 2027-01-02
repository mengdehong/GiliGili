use std::{
    fs,
    io::{self, Cursor, Read, Seek},
    path::{Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use flate2 as _;
use ring::signature::{UnparsedPublicKey, ED25519};
use sha2::{Digest, Sha256};
use zip::ZipArchive;

pub fn read_signed(source: impl Read, key: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    source
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "读取组件失败")?;
    if bytes.len() as u64 > limit || bytes.len() <= 64 {
        return Err("组件大小无效".into());
    }
    let public = STANDARD.decode(key).map_err(|_| "无效的组件公钥")?;
    let (payload, signature) = bytes.split_at(bytes.len() - 64);
    UnparsedPublicKey::new(&ED25519, public)
        .verify(payload, signature)
        .map_err(|_| "组件签名或内容校验失败")?;
    bytes.truncate(bytes.len() - 64);
    Ok(bytes)
}

const PACKAGE_LIMIT: u64 = 128 * 1024 * 1024;
const WORKER_LIMIT: u64 = 256 * 1024 * 1024;

pub fn unpack(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
    writer: &mut fs::File,
    limit: u64,
    executable: bool,
) -> io::Result<()> {
    let file = archive.by_name(name)?;
    let size = file.size();
    if !file.is_file() || size == 0 || size > limit {
        return Err(io::Error::other("组件文件大小无效"));
    }
    if io::copy(&mut file.take(size + 1), writer)? != size {
        return Err(io::Error::other("组件文件不完整"));
    }
    if executable {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            writer.set_permissions(fs::Permissions::from_mode(0o700))?;
        }
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(DIGITS[usize::from(byte >> 4)] as char);
        out.push(DIGITS[usize::from(byte & 0x0f)] as char);
    }
    out
}

fn matches_worker(path: &Path, expected: &str) -> io::Result<bool> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_file() || meta.len() > WORKER_LIMIT {
        return Ok(false);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o100 == 0 {
            return Ok(false);
        }
    }
    let mut hash = Sha256::new();
    let mut reader = fs::File::open(path)?.take(WORKER_LIMIT + 1);
    let mut buffer = [0u8; 8192];
    loop {
        let count = reader.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        hash.update(&buffer[..count]);
    }
    Ok(hex(&hash.finalize()) == expected)
}

pub struct Archive<'a> {
    pub name: &'a str,
    pub size: u64,
    pub sha256: &'a str,
}

pub fn ensure(
    directory: &Path,
    pin: &str,
    download: impl FnOnce(Archive<'_>, &mut fs::File) -> Result<(), String>,
) -> Result<PathBuf, String> {
    let mut parts = pin.split(':');
    let [Some(name), Some(key), Some(digest), Some(size), Some(sha256), None] =
        std::array::from_fn(|_| parts.next())
    else {
        return Err("组件发布信息无效".into());
    };
    let size = size.parse::<u64>().map_err(|_| "组件发布信息无效")?;
    if !name.ends_with(".ggf")
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        || !(65..=PACKAGE_LIMIT).contains(&size)
        || [digest, sha256]
            .iter()
            .any(|s| s.len() != 64 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("组件发布信息无效".into());
    }
    fs::create_dir_all(directory).map_err(|_| "无法创建组件目录")?;
    let lock = fs::File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join("install.lock"))
        .map_err(|_| "无法打开组件安装锁")?;
    lock.lock().map_err(|_| "无法锁定组件目录")?;
    let suffix = std::env::consts::EXE_SUFFIX;
    let path = directory.join(format!("{digest}{suffix}"));
    if matches_worker(&path, digest).unwrap_or(false) {
        return Ok(path);
    }
    let bytes = {
        let mut output = tempfile::tempfile_in(directory).map_err(|_| "无法创建组件下载文件")?;
        download(Archive { name, size, sha256 }, &mut output)?;
        output.rewind().map_err(|_| "无法读取组件下载文件")?;
        read_signed(output, key, size)?
    };
    let mut archive = ZipArchive::new(Cursor::new(bytes.as_slice())).map_err(|_| "组件格式无效")?;
    let mut file = tempfile::NamedTempFile::new_in(directory).map_err(|_| "无法创建临时组件")?;
    unpack(&mut archive, "worker", file.as_file_mut(), WORKER_LIMIT, true)
        .and_then(|_| file.as_file().sync_all())
        .map_err(|_| "解压组件失败")?;
    if !matches_worker(file.path(), digest).map_err(|_| "无法检查组件")? {
        return Err("组件与此版本不匹配".into());
    }
    file.persist(&path).map_err(|_| "无法安装组件")?;
    if let Ok(entries) = fs::read_dir(directory) {
        for entry in entries.flatten() {
            if entry.path() != path
                && entry
                    .file_name()
                    .to_str()
                    .and_then(|n| n.strip_suffix(suffix))
                    .is_some_and(|n| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit()))
            {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use std::io::Write;

    #[test]
    fn verifies_before_replacing_and_reuses_offline() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let key = Ed25519KeyPair::from_seed_unchecked(&[17; 32]).unwrap();
        let worker = b"component";
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file("worker", zip::write::SimpleFileOptions::default())?;
        zip.write_all(worker)?;
        let mut package = zip.finish()?.into_inner();
        package.extend_from_slice(key.sign(&package).as_ref());
        let pin = format!(
            "test.ggf:{}:{}:{}:{}",
            STANDARD.encode(key.public_key()),
            hex(&Sha256::digest(worker)),
            package.len(),
            hex(&Sha256::digest(&package))
        );
        let install = |pin: &str, bytes: &[u8]| {
            ensure(dir.path(), pin, |archive, output| {
                assert_eq!(archive.name, "test.ggf");
                assert_eq!(archive.size, package.len() as u64);
                assert_eq!(archive.sha256, hex(&Sha256::digest(&package)));
                output.write_all(bytes).map_err(|e| e.to_string())
            })
        };
        let path = install(&pin, &package)?;
        assert_eq!(fs::read(&path)?, worker);
        assert_eq!(ensure(dir.path(), &pin, |_, _| Err("offline".into()))?, path);
        let other = pin.replace(&hex(&Sha256::digest(worker)), &format!("{:064}", 1));
        assert!(install(&other, &package).is_err());
        assert_eq!(fs::read(&path)?, worker);
        fs::write(&path, b"changed")?;
        let mut corrupt = package.clone();
        corrupt[0] ^= 1;
        assert!(install(&pin, &corrupt).is_err());
        assert_eq!(fs::read(install(&pin, &package)?)?, worker);
        Ok(())
    }
}
