use crate::metrics::megabytes;
use anyhow::{Context, Result, ensure};
use std::{path::Path, process::Command};

pub fn run(package: &Path, installed: &Path) -> Result<()> {
    let package = package_mb(package)?;
    let installed = installed_mb(installed)?;
    println!("安装包 {package:.2} MB    安装后 {installed:.2} MB");
    Ok(())
}

pub fn package_mb(package: &Path) -> Result<f64> {
    let package = package
        .metadata()
        .with_context(|| format!("读取 {}", package.display()))?;
    ensure!(package.is_file(), "安装包必须是文件");
    Ok(megabytes(package.len()))
}

pub fn installed_mb(installed: &Path) -> Result<f64> {
    let installed = installed
        .canonicalize()
        .with_context(|| format!("读取 {}", installed.display()))?;
    ensure!(installed.is_dir(), "安装路径必须是应用目录");
    let output = Command::new("du")
        .arg("-sk")
        .arg(installed)
        .output()
        .context("读取安装目录磁盘占用")?;
    ensure!(output.status.success(), "无法统计安装目录磁盘占用");
    let kib = std::str::from_utf8(
        output
            .stdout
            .split(|b| b.is_ascii_whitespace())
            .next()
            .context("缺少磁盘占用")?,
    )?
    .parse::<u64>()?;
    let bytes = kib.checked_mul(1024).context("磁盘占用超出范围")?;
    Ok(megabytes(bytes))
}
