//! lemonfiber's adapter for Jellyfin: the `media.serve` and `identity.source` contracts,
//! spoken in front of one Jellyfin server and translated to its own API.

pub mod adapter;
pub mod credential;
pub mod jellyfin;
mod shape;
