//! PENTAFRAME desk: the farm's computers as one desk.
//!
//! * [`lane`]: mouse and keyboard events in sealed UDP packets (the farm's own format).
//! * [`layout`]: the screens in a row and one pointer across them.
//! * [`keys`]: typing text and key combinations as Linux key codes.
//! * [`files`]: files straight from one computer to another, in parallel, sealed.
//! * Linux only: [`uinput`] presses events, [`capture`] reads and takes the physical
//!   devices, [`run`] has the `serve` and `share` programs.

pub mod files;
pub mod keys;
pub mod lane;
pub mod layout;

#[cfg(target_os = "linux")]
pub mod capture;
#[cfg(target_os = "linux")]
pub mod run;
#[cfg(target_os = "linux")]
pub mod uinput;

#[cfg(test)]
mod tests;
