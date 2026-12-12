mod render;

use crate::{adapters::TargetName, metrics::median, online::Video};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

pub const CLIENTS: [(TargetName, &str, &str); 4] = [
    (TargetName::Giligili, "GiliGili", "#5AB8FF"),
    (TargetName::Bilibili, "哔哩哔哩官方", "#FB5D8D"),
    (TargetName::Piliplus, "PiliPlus", "#5AB77E"),
    (TargetName::Chrome, "Chrome 网页端", "#EA4335"),
];

pub const SETTLE_SECS: u64 = 15;

#[derive(Serialize, Deserialize)]
pub struct Benchmark {
    pub environment: String,
    pub date: String,
    pub daily: String,
    pub four_k: String,
    pub codec: String,
    pub chrome_extensions: Option<u32>,
    pub seconds: u64,
    pub clients: Vec<Client>,
}

#[derive(Serialize, Deserialize)]
pub struct Client {
    pub name: TargetName,
    pub version: String,
    pub package_mb: Option<f64>,
    pub installed_mb: Option<f64>,
    pub cold_s: Vec<f64>,
    #[serde(default)]
    pub tab_s: Vec<f64>,
    pub home: Vec<Usage>,
    pub daily: Vec<Usage>,
    pub four_k: Vec<Usage>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Usage {
    pub cpu: f64,
    pub memory_mb: f64,
}

impl std::fmt::Display for Usage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:.2} MB    CPU {:.2}%", self.memory_mb, self.cpu)
    }
}

impl Client {
    fn validate(&self, rounds: usize) -> Result<()> {
        let web = self.name == TargetName::Chrome;
        ensure!(
            self.installed_mb.is_some() != web && (!web || self.package_mb.is_none()),
            "安装数据与客户端不匹配"
        );
        ensure!(self.tab_s.len() == if web { rounds } else { 0 }, "新标签页轮数有误");
        ensure!(self.cold_s.len() == rounds, "冷启动轮数有误");
        for samples in [&self.home, &self.daily, &self.four_k] {
            ensure!(samples.len() == rounds, "资源采样轮数有误");
            ensure!(
                samples.iter().all(|s| s.cpu.is_finite()
                    && s.cpu >= 0.
                    && s.memory_mb.is_finite()
                    && s.memory_mb > 0.),
                "资源采样值有误"
            );
        }
        ensure!(
            self.cold_s
                .iter()
                .chain(&self.tab_s)
                .chain(&self.package_mb)
                .chain(&self.installed_mb)
                .all(|n| n.is_finite() && *n > 0.),
            "启动时间或安装体积有误"
        );
        Ok(())
    }
}

impl Benchmark {
    fn validate(&self) -> Result<()> {
        Video::from_bvid(&self.daily)?;
        Video::from_bvid(&self.four_k)?;
        ensure!(
            !self.codec.trim().is_empty() && !self.environment.trim().is_empty(),
            "缺少编码或环境信息"
        );
        ensure!(self.seconds > 0, "采样时长应大于零");
        let runs = self.clients.first().context("缺少测试数据")?.cold_s.len();
        ensure!(runs > 0 && self.clients.len() == CLIENTS.len(), "需要四端的完整测试数据");
        for (target, _, _) in CLIENTS {
            let client = self
                .clients
                .iter()
                .find(|c| c.name == target)
                .with_context(|| format!("缺少 {target}"))?;
            client.validate(runs).with_context(|| format!("{target} 数据无效"))?;
        }
        Ok(())
    }

    pub fn write(&self, out: &Path) -> Result<()> {
        self.validate()?;
        fs::create_dir_all(out)?;
        let temp = tempfile::tempdir_in(out)?;
        let (markdown, html) = render::report(self)?;
        let png = Path::new("screenshot/benchmark.png");
        fs::create_dir_all(out.join("screenshot"))?;
        render::screenshot(temp.path(), &html)?;
        fs::write(temp.path().join("BENCHMARK.md"), markdown)?;
        fs::rename(temp.path().join("benchmark.png"), out.join(png))?;
        fs::rename(temp.path().join("BENCHMARK.md"), out.join("BENCHMARK.md"))?;
        println!("{}\n{}", out.join("BENCHMARK.md").display(), out.join(png).display());
        Ok(())
    }
}

pub fn export(input: &Path, out: &Path) -> Result<()> {
    let report: Benchmark =
        serde_json::from_slice(&fs::read(input).with_context(|| format!("读取 {}", input.display()))?)?;
    report.write(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> Result<Benchmark> {
        Ok(serde_json::from_str(include_str!("../../tests/benchmark.json"))?)
    }

    #[test]
    fn summary_uses_measured_medians_and_matches_the_published_report() -> Result<()> {
        let mut data = fixture()?;
        data.clients.reverse();
        data.validate()?;
        let (md, html) = render::report(&data)?;
        assert_eq!(md, include_str!("../../../../docs/BENCHMARK.md"));
        assert_eq!(html.matches("<section").count(), 8);
        assert!(!html.contains("<table"));
        for value in [
            "0.577/0.913",
            "260.67",
            "333.96",
            "H.264（AVC）",
            &data.daily,
            &data.four_k,
        ] {
            assert!(html.contains(value) && md.contains(value));
        }
        Ok(())
    }

    #[test]
    fn changing_samples_updates_both_formats() -> Result<()> {
        let mut data = fixture()?;
        for (sample, value) in data.clients[0].daily.iter_mut().zip([191., 150., 1.]) {
            sample.cpu = value;
        }
        for c in &mut data.clients {
            c.package_mb = None;
        }
        data.environment = "<script>alert(42)</script>".into();
        let (md, html) = render::report(&data)?;
        assert!(md.contains("| 150.00 |") && html.contains("<strong>150.00</strong>"));
        assert!(!html.contains("<script>") && !md.contains("安装包"));
        Ok(())
    }

    #[test]
    fn incomplete_or_invalid_samples_are_rejected() -> Result<()> {
        let mut missing = fixture()?;
        missing.clients[0].home.pop();
        assert!(missing.validate().is_err());
        let mut duplicate = fixture()?;
        duplicate.clients[0].name = TargetName::Chrome;
        assert!(duplicate.validate().is_err());
        let mut invalid = fixture()?;
        invalid.clients[0].daily[0].cpu = -1.;
        assert!(invalid.validate().is_err());
        Ok(())
    }
}
