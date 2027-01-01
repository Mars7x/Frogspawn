#![allow(unsafe_code)]
//! The framework needs the UIKit main thread after the current event has returned.
#[cfg(any(target_os = "ios", test))]
mod data;
#[cfg(target_os = "ios")]
pub use bridge::*;
#[cfg(target_os = "ios")]
mod bridge;
