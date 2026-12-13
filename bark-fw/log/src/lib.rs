//! The `log` crate, as the node's code calls it, with its five macros
//! replaced: a line here carries its level and its message, not the
//! file, line and module `log`'s own macros build into every call. The
//! node's log prints none of them (`bark_parts::usb_log`), and they cost
//! about 40 bytes of flash a line, 9.8 KB in all
//! (`docs/image-size-2026-12-14.md`).
//!
//! As with `log`'s macros, a line below the level `log` is built for is
//! left out of the image, and one below the filter set at run time is
//! dropped when logged.

#![no_std]

pub use log::*;

/// Logs `args` at `level` if the filter lets it through; one call for
/// every line, so that a line costs only its message's arguments.
#[doc(hidden)]
#[inline(never)]
pub fn __emit(level: Level, args: core::fmt::Arguments<'_>) {
    if level <= max_level() {
        logger().log(&Record::builder().args(args).level(level).build());
    }
}

/// Logs a line at `$level`, if `log` is built for it.
#[doc(hidden)]
#[macro_export]
macro_rules! __line {
    ($level:expr, $($arg:tt)+) => {
        if $level <= $crate::STATIC_MAX_LEVEL {
            $crate::__emit($level, ::core::format_args!($($arg)+))
        }
    };
}

/// Logs an error.
#[macro_export]
macro_rules! error {
    ($($arg:tt)+) => { $crate::__line!($crate::Level::Error, $($arg)+) };
}

/// Logs a warning.
#[macro_export]
macro_rules! warn {
    ($($arg:tt)+) => { $crate::__line!($crate::Level::Warn, $($arg)+) };
}

/// Logs information.
#[macro_export]
macro_rules! info {
    ($($arg:tt)+) => { $crate::__line!($crate::Level::Info, $($arg)+) };
}

/// Logs a debugging line.
#[macro_export]
macro_rules! debug {
    ($($arg:tt)+) => { $crate::__line!($crate::Level::Debug, $($arg)+) };
}

/// Logs a trace line.
#[macro_export]
macro_rules! trace {
    ($($arg:tt)+) => { $crate::__line!($crate::Level::Trace, $($arg)+) };
}
