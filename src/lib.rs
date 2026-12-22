//! Unofficial Rust client for the documented [Modrinth v2 API](https://docs.modrinth.com/api/).
//!
//! The library is separate from the `modrinthctl` program and has no terminal I/O. To use it without
//! the program's dependencies, disable the default features.
//!
//! ```no_run
//! # async fn run() -> Result<(), modrinthctl::Error> {
//! use modrinthctl::Client;
//!
//! let client = Client::builder("my-tool/1.0.0").build()?;
//! let project = client.get_project("sodium").await?;
//! println!("{} has {} downloads", project.title, project.downloads);
//! # Ok(())
//! # }
//! ```

mod client;
mod endpoints;
mod error;
mod models;

pub use client::{Client, ClientBuilder, Download, Event, FilePart, PlannedRequest, Token};
pub use endpoints::{GalleryEdit, GalleryUpload, SearchQuery, VersionFilter};
pub use error::{ApiError, Error};
pub use models::*;

/// Production API base URL.
pub const PRODUCTION_URL: &str = "https://api.modrinth.com/v2";
/// Staging API base URL, documented by Modrinth for testing.
pub const STAGING_URL: &str = "https://staging-api.modrinth.com/v2";

/// Documented maximum size of a project icon (256 KiB).
pub const MAX_ICON_BYTES: u64 = 256 * 1024;
/// Documented maximum size of a gallery image (5 MiB).
pub const MAX_GALLERY_BYTES: u64 = 5 * 1024 * 1024;
/// Documented maximum page size of the search endpoint.
pub const MAX_SEARCH_LIMIT: u32 = 100;

/// MIME type for a documented image extension, or `None` if it is not accepted.
pub fn image_content_type(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "bmp" => "image/bmp",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg",
        "svgz" => "image/svgz",
        "rgb" => "image/rgb",
        _ => return None,
    })
}

/// Lowercase hexadecimal SHA-512 of `bytes`, as used by the version file endpoints.
pub fn sha512_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha512};
    hex(&Sha512::digest(bytes))
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
