#![cfg(windows)]
// COM DLLs export these names as they are.
#![allow(linker_messages)]

pub mod com;
pub mod enumerator;
