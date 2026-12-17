//! The editing engine shared by the CLI and the GUI: sessions, the command
//! registry, undo/redo, item bounds, snapping and the render pipeline.
//! Nothing here depends on a GUI toolkit.
#![forbid(unsafe_code)]

pub mod bounds;
pub mod check;
mod commands;
pub mod commands_bom;
pub mod commands_callout;
mod commands_geom;
pub mod commands_image;
mod commands_link;
pub mod commands_model;
mod commands_net;
mod commands_style;
pub mod enable;
mod error;
pub mod layer_pages;
pub mod layer_views;
pub mod links;
pub mod meta;
pub mod models;
pub mod pipeline;
pub mod registry;
pub mod session;
pub mod snap;

pub use commands::{default_layers, paper, DUPLICATE_OFFSET};
pub use commands_link::layer_set;
pub use error::EngineError;
pub use kdraft_step;
pub use registry::{ArgSpec, ArgType, CommandKind, CommandSpec, Outcome, Registry};
pub use session::{relative_board_path, BoardState, Selection, Session};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_black;
#[cfg(test)]
mod tests_bom;
#[cfg(test)]
mod tests_callout;
#[cfg(test)]
mod tests_embedded;
#[cfg(test)]
mod tests_geom;
#[cfg(test)]
mod tests_images;
#[cfg(test)]
mod tests_link_colours;
#[cfg(test)]
mod tests_links;
#[cfg(test)]
mod tests_nets;
#[cfg(test)]
mod tests_odb;
#[cfg(test)]
mod tests_palette;
#[cfg(all(test, feature = "step"))]
mod tests_step;
#[cfg(test)]
mod tests_view_name;
