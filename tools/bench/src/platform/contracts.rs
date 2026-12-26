use super::{Environment, Shutdown};
#[cfg(target_os = "macos")]
use crate::adapters::chrome;
use crate::{
    adapters::{AppTarget, TargetName},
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

#[allow(dead_code)]
pub trait WindowObserver {
    fn verify_window_session(&self) -> Result<()>;
    fn has_main_window(&self, members: &[ProcessIdentity]) -> Result<bool>;
}

#[allow(dead_code)]
pub trait AppController {
    type Session: ProcessTreeSampler;

    fn inspect_target(
        &self,
        name: TargetName,
        path: &Path,
        bundle_id: Option<&str>,
    ) -> Result<AppTarget>;
    #[cfg(target_os = "macos")]
    fn session(&self, target: &AppTarget, chrome: Option<chrome::Launch>) -> Self::Session;
    #[cfg(not(target_os = "macos"))]
    fn session(&self, target: &AppTarget) -> Self::Session;
    fn launch(&self, session: &mut Self::Session) -> Result<Instant>;
    fn ensure_stopped(&self, session: &mut Self::Session) -> Result<Shutdown>;
}

#[allow(dead_code)]
pub trait EnvironmentProbe {
    fn snapshot(&self) -> Environment;
    fn footprint(&self, processes: &[ProcessIdentity]) -> Result<FootprintReading>;
}
