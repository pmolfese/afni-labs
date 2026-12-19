//! Manual alignment is a self-contained sumaru viewer. Afniru informs the
//! interaction design; no afniru source, binary, or runtime is linked here.
mod app;
mod export;
mod gizmo;
mod gpu;
mod history;
mod job;
mod refinement;
mod session;
mod ui;

use clap::Args;
use std::path::PathBuf;

#[derive(Debug, Args)]
pub struct AlignArgs {
    /// Fixed anatomical volume (NIfTI or AFNI HEAD/BRIK).
    #[arg(long)]
    pub fixed: Option<PathBuf>,
    /// Moving EPI reference volume (NIfTI or AFNI HEAD/BRIK).
    #[arg(long)]
    pub moving: Option<PathBuf>,
    /// Zero-based frame of the fixed dataset.
    #[arg(long, default_value_t = 0, requires = "fixed")]
    pub fixed_frame: usize,
    /// Zero-based frame of the moving dataset. Default is explicitly frame zero.
    #[arg(long, default_value_t = 0, requires = "moving")]
    pub moving_frame: usize,
}

pub fn run(args: AlignArgs) -> anyhow::Result<()> {
    app::run(args)
}
