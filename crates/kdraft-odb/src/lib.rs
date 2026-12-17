//! Reader for ODB++ jobs: directories and `.tgz`, `.tar`, `.zip`
//! archives, files compressed one by one (`.Z`, `.gz`); matrix, steps,
//! profiles, features with all record types, standard and user-defined
//! symbols, drill tools, eda data, components. Coordinates are converted
//! to mm and kept in ODB++ orientation (y up). See docs/ODB.md.
#![forbid(unsafe_code)]
pub mod art;
pub mod board;
pub mod bom;
pub mod eda;
pub mod error;
pub mod features;
pub mod geom;
pub mod job;
pub mod lzw;
pub mod matrix;
pub mod outline;
pub mod shapes;
pub mod step;
pub mod symbols;
pub mod text;
pub mod vfs;

pub use error::OdbError;
pub use job::{fingerprint, is_job, Job, StepChoice, Summary};

/// Opens a job and builds the board model of `step` (or the obvious board
/// step); returns the board and the step read.
pub fn load_board(
    path: &std::path::Path,
    step: Option<&str>,
) -> Result<(kdraft_board::Board, String), OdbError> {
    load_board_with(path, step, None)
}

/// [`load_board`] with the outline layer the user chose: a layer name, or
/// [`outline::FORCE_PROFILE`] for the step profile whatever it holds.
/// `None` lets kdraft choose (see `outline.rs`).
pub fn load_board_with(
    path: &std::path::Path,
    step: Option<&str>,
    outline: Option<&str>,
) -> Result<(kdraft_board::Board, String), OdbError> {
    let job = Job::open(path)?;
    let step = job.board_step(step)?;
    Ok((board::board_with(&job, &step, outline)?, step))
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_compare;
