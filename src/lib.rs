// 风格 lint:统一豁免内联格式参数(避免改动 vendored 文件)。
#![allow(clippy::uninlined_format_args)]

pub mod auth;
pub mod cli;
pub mod config;
pub mod error;
pub mod models;
pub mod proxy;
pub mod search;
pub mod tokens;
pub mod translate;
