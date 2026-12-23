//! Rotom's black-box tests, which run the real binary on a throwaway state folder (common.rs). They
//! build into one test binary, so cargo runs them on its threads together.

mod common;
mod devin_lookup;
mod fake_devin;
mod fake_http;
mod fake_slack;
mod link_swap;
mod linux;
mod manifest;
mod page;
mod pings;
mod replies;
mod requests;
mod run;
mod settings;
mod status;
