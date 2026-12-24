//! A payments engine: reads transactions from a CSV and works out the client accounts.

#![forbid(unsafe_code)]

pub mod account;
pub mod engine;
pub mod error;
pub mod input;
pub mod money;
pub mod transaction;
