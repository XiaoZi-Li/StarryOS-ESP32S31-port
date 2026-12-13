//! The core functionality of a monolithic kernel, including loading user
//! programs and managing processes.

#![no_std]
#![feature(likely_unlikely)]
#![feature(bstr)]
#![allow(missing_docs)]
#![allow(clippy::not_unsafe_ptr_arg_deref)]

extern crate alloc;
extern crate axruntime;

#[macro_use]
extern crate axlog;

pub mod entry;

#[cfg(feature = "esp32s31")]
pub mod board;

#[cfg(feature = "esp32s31")]
pub mod dma;

#[cfg(feature = "esp32s31")]
pub mod eth;

#[cfg(feature = "esp32s31")]
pub mod net_s31;

#[cfg(feature = "net-diag")]
pub mod net_diag;

mod config;
mod file;
mod mm;
mod pseudofs;
mod syscall;
mod task;
mod time;
