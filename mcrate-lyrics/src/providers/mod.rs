//! Сетевые адаптеры источников.

mod credits;
mod genius;
mod http;
mod kugou;
mod lrclib;
mod netease;

pub use genius::GeniusProvider;
pub use kugou::KugouProvider;
pub use lrclib::LrclibProvider;
pub use netease::NetEaseProvider;
