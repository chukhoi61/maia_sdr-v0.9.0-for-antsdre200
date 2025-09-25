//! Colormaps.
//!
//! This module contains different colormaps that can be used to plot the
//! waterfall.

pub mod inferno;
pub mod turbo;
pub mod viridis;

pub use turbo::COLORMAP as TURBO;
pub use viridis::COLORMAP as VIRIDIS;
pub use inferno::COLORMAP as INFERNO;