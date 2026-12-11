use super::commands::bounded;
use anyhow::{Context, Result, ensure};
use std::{process::Command, time::Duration};

#[derive(Debug, Default)]
pub struct Traffic {
    pub rx: u64,
    pub tx: u64,
}

pub struct NetworkProbe {
    pids: Vec<i32>,
    before: Traffic,
}

impl NetworkProbe {
    pub fn start(pids: impl IntoIterator<Item = i32>) -> Result<Self> {
        let pids = pids.into_iter().collect::<Vec<_>>();
        ensure!(!pids.is_empty(), "missing target process network counters");
        let before = snapshot(&pids)?;
        Ok(Self { pids, before })
    }

    pub fn finish(self) -> Result<Traffic> {
        let after = snapshot(&self.pids)?;
        Ok(Traffic {
            rx: after
                .rx
                .checked_sub(self.before.rx)
                .context("nettop RX counters regressed")?,
            tx: after
                .tx
                .checked_sub(self.before.tx)
                .context("nettop TX counters regressed")?,
        })
    }
}

fn snapshot(pids: &[i32]) -> Result<Traffic> {
    let mut command = Command::new("/usr/bin/nettop");
    command.args(["-n", "-x", "-P", "-L", "1", "-J", "bytes_in,bytes_out"]);
    for pid in pids {
        command.args(["-p", &pid.to_string()]);
    }
    let output = bounded(&mut command, Duration::from_secs(3))?;
    ensure!(output.status.success(), "nettop could not read process network counters");
    parse_snapshot(std::str::from_utf8(&output.stdout)?)
}

fn parse_snapshot(csv: &str) -> Result<Traffic> {
    let mut lines = csv.lines();
    ensure!(
        lines.next().and_then(|header| {
            let mut fields = header.split(',');
            Some((fields.nth(1)?, fields.next()?))
        }) == Some(("bytes_in", "bytes_out")),
        "nettop did not return its process-counter header"
    );
    let mut counts = Traffic::default();
    for line in lines.filter(|line| !line.trim().is_empty()) {
        let mut fields = line.split(',');
        let _ = fields.next();
        let rx: u64 = fields.next().context("missing nettop RX count")?.trim().parse()?;
        let tx: u64 = fields.next().context("missing nettop TX count")?.trim().parse()?;
        counts.rx = counts.rx.checked_add(rx).context("nettop RX count overflowed")?;
        counts.tx = counts.tx.checked_add(tx).context("nettop TX count overflowed")?;
    }
    Ok(counts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_a_single_process_snapshot_with_or_without_sockets() -> Result<()> {
        let data = ",bytes_in,bytes_out,\nPiliPlus.12,50,20,\nhelper.13,5,2,\n";
        let counts = parse_snapshot(data)?;
        assert_eq!((counts.rx, counts.tx), (55, 22));
        let idle = parse_snapshot(",bytes_in,bytes_out,\n")?;
        assert_eq!((idle.rx, idle.tx), (0, 0));
        assert!(parse_snapshot("").is_err());
        Ok(())
    }
}
