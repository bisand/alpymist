//! Alpymist's processor, memory and network monitor.
//!
//! Two modules in the bar, each a program printing Waybar's line, and each
//! opening a popup under the bar when clicked: the processor and memory —
//! graphs, each core, the temperature, memory and swap, the busiest
//! processes — and the network — traffic, each link and its addresses,
//! tunnels, routes and name servers.
//!
//! The split is the power manager's. [`kernel`] and [`net`] read `/proc` and
//! `/sys`; [`system`] and [`network`] are what the readings come to;
//! [`bar`] is the bar's line; [`popup`] is what every key and click does,
//! with no pixels; [`view`] paints it with Denise. Nothing listens and
//! nothing runs as root.

#![forbid(unsafe_code)]

pub mod bar;
pub mod config;
pub mod history;
pub mod kernel;
pub mod net;
pub mod network;
#[cfg(feature = "popup")]
pub mod popup;
pub mod system;
#[cfg(feature = "popup")]
pub mod view;
