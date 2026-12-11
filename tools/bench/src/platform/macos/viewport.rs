use super::capture;
use crate::{
    adapters::TargetName,
    viewport::{Evidence, Plan},
};
use anyhow::{Result, ensure};
use std::{path::Path, time::Duration};

pub const PLAYER_FADE: Duration = Duration::from_secs(2);

pub struct Fullscreen<'a> {
    helper: &'a Path,
    pid: i32,
    target: TargetName,
    plan: &'a Plan,
}

impl<'a> Fullscreen<'a> {
    pub fn new(helper: &'a Path, pid: i32, target: TargetName, plan: &'a Plan) -> Self {
        Self { helper, pid, target, plan }
    }

    pub fn enter(&self, original: u32) -> Result<u32> {
        let result = capture::probe(
            self.helper,
            "fullscreen-enter",
            self.pid,
            [
                original.to_string(),
                self.plan.display.id.to_string(),
                self.target.to_string(),
            ],
        )?;
        let id = result.trim().parse()?;
        ensure!(id != 0, "no fullscreen window ID");
        Ok(id)
    }

    pub fn leave(self, evidence: Option<&mut Evidence>) -> Result<()> {
        let result = capture::probe(
            self.helper,
            "fullscreen-leave",
            self.pid,
            [self.plan.display.id.to_string(), self.target.to_string()],
        );
        if let Some(evidence) = evidence {
            evidence.fullscreen_exited = Some(result.is_ok());
        }
        result.map(|_| ())
    }
}

pub fn verify_online(helper: &Path, pid: i32, id: u32, plan: &Plan) -> Result<Evidence> {
    let bounds = capture::geometry(helper, pid, id)?;
    let scale = capture::window_scale(helper, pid, id)?;
    plan.verify(id, bounds, scale)
}
