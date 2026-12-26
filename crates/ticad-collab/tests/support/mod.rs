//! Test support for co-editing (ARCH_NET_003): an impaired UDP link and a multi-process harness.
//! A test file uses it with `mod support;`.

// Each test binary uses its own part of the kit.
#![allow(dead_code)]

pub mod netem;
pub mod procs;
