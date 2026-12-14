//! The LILYGO T-Echo's parts as tasks drive them, on the board's pins
//! (`bark_board`): what the node and the console both run, under an
//! executor and the embassy clock.

#![no_std]

pub mod battery;
pub mod clock_chip;
pub mod discharge;
pub mod display;
pub mod ext_flash;
pub mod fault;
pub mod id;
pub mod kept;
pub mod power;
pub mod protect;
pub mod radio;
pub mod start;
pub mod touch;
pub mod update;
pub mod usb;
pub mod usb_log;
