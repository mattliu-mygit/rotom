//! Rotom's black-box tests, which run the real binary on a throwaway state folder (common.rs). They
//! build into one test binary, so cargo runs them on its threads together.

mod common;
mod manifest;
mod run;
mod settings;
mod status;
