use super::{Environment, Shutdown};
use crate::{
    adapters::{AppTarget, TargetName, chrome},
    metrics::{FootprintReading, ProcessIdentity, ProcessSample},
};
use anyhow::Result;
use std::{path::Path, time::Instant};

#[derive(Debug)]
pub struct ProcessTree {
    pub roots: Vec<ProcessIdentity>,
    pub members: Vec<ProcessIdentity>,
}

pub trait ProcessTreeSampler {
    fn observe(&mut self) -> Result<ProcessTree>;
    fn sample(&self, tree: &ProcessTree) -> Vec<ProcessSample>;
}

pub trait WindowObserver {
    fn verify_window_session(&self) -> Result<()>;
    fn has_main_window(&self, members: &[ProcessIdentity]) -> Result<bool>;
}

pub trait AppController {
    type Session: ProcessTreeSampler;

    fn inspect_target(
        &self,
        name: TargetName,
        path: &Path,
        bundle_id: Option<&str>,
    ) -> Result<AppTarget>;
    fn session(&self, target: &AppTarget, chrome: Option<chrome::Launch>) -> Self::Session;
    fn launch(&self, session: &mut Self::Session) -> Result<Instant>;
    fn ensure_stopped(&self, session: &mut Self::Session) -> Result<Shutdown>;
}

pub trait EnvironmentProbe {
    fn snapshot(&self) -> Environment;
    fn footprint(&self, processes: &[ProcessIdentity]) -> Result<FootprintReading>;
}
