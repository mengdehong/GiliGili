use super::{
    commands::{bounded, status_detail},
    processes::identity,
};
use crate::metrics::{FootprintReading, ProcessIdentity};
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeMap, fmt, process::Command, time::Duration};

#[derive(Debug)]
pub(super) struct ProcessSetChanged;

impl fmt::Display for ProcessSetChanged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("selected process identities changed during footprint capture")
    }
}

impl std::error::Error for ProcessSetChanged {}

pub fn capture(processes: &[ProcessIdentity]) -> Result<FootprintReading> {
    ensure!(!processes.is_empty(), "no PIDs available for footprint");
    let verify = || {
        if processes.iter().all(|p| identity(p.pid) == Some(*p)) {
            Ok(())
        } else {
            Err(ProcessSetChanged)
        }
    };
    verify()?;
    let pids = processes.iter().map(|p| p.pid).collect::<Vec<_>>();
    let output = bounded(
        Command::new("/usr/bin/footprint")
            .args(["--noCategories", "--format", "bytes"])
            .args(pids.iter().map(i32::to_string)),
        Duration::from_secs(5),
    )?;
    verify()?;
    ensure!(output.status.success(), "footprint failed: {}", status_detail(&output));
    parse(&String::from_utf8_lossy(&output.stdout), &pids)
}

fn parse(output: &str, pids: &[i32]) -> Result<FootprintReading> {
    let mut entries = BTreeMap::new();
    let mut auxiliary = BTreeMap::new();
    let mut aggregate = None;
    let mut last_pid: Option<i32> = None;
    for line in output.lines().map(str::trim) {
        if let Some(raw) = line.strip_prefix("Summary Footprint:") {
            aggregate = bytes(raw);
        } else if let Some(raw) = line.strip_prefix("phys_footprint:") {
            if let (Some(pid), Some(bytes)) = (last_pid, bytes(raw)) {
                auxiliary.insert(pid, bytes);
            }
        } else if let Some((header, raw)) = line.split_once("Footprint:") {
            last_pid = header
                .rsplit_once("]:")
                .and_then(|(header, _)| header.rsplit_once('['))
                .and_then(|(_, pid)| pid.parse().ok());
            if let (Some(pid), Some(bytes)) = (last_pid, bytes(raw)) {
                entries.insert(pid, bytes);
            }
        }
    }
    ensure!(
        !pids.is_empty() && pids.iter().all(|pid| entries.contains_key(pid)),
        "footprint output did not include every requested PID"
    );
    let dedup_bytes = match pids {
        [pid] => entries.get(pid).copied(),
        _ => aggregate,
    }
    .context("missing byte total in footprint output")?;
    Ok(FootprintReading {
        dedup_bytes,
        auxiliary_phys_footprint_bytes: pids.iter().map(|pid| auxiliary.get(pid).copied()).sum(),
    })
}

fn bytes(text: &str) -> Option<u64> {
    let mut words = text.split_whitespace();
    let value = words.next()?.replace(',', "").parse().ok()?;
    (words.next()? == "B").then_some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uses_shared_summary_for_multiple_pids_and_keeps_auxiliary() -> Result<()> {
        let example = "App [10]: 64-bit Footprint: 500 B (16384 bytes per page)\n\
                       phys_footprint: 515 B\n\
                       Helper [11]: 64-bit Footprint: 100 B (16384 bytes per page)\n\
                       phys_footprint: 125 B\n\
                       Summary Footprint: 570 B\n";
        let output = parse(example, &[10, 11])?;
        assert_eq!(output.dedup_bytes, 570);
        assert_eq!(output.auxiliary_phys_footprint_bytes, Some(640));
        assert!(parse(example, &[10, 12]).is_err());
        assert!(parse(example.split("Summary").next().unwrap_or_default(), &[10, 11]).is_err());
        Ok(())
    }

    #[test]
    fn accepts_single_pid_without_summary() -> Result<()> {
        let reading = parse("App [10]: 64-bit Footprint: 1,500 B (16384 bytes per page)", &[10])?;
        assert_eq!(reading.dedup_bytes, 1_500);
        assert_eq!(reading.auxiliary_phys_footprint_bytes, None);
        Ok(())
    }
}
