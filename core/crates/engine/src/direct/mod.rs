//! One app reaches another by its address, with no server (`contracts/direct.md`).

pub mod address;
pub mod book;
pub mod channel;
pub mod limits;
pub mod nearby;
pub mod net;
pub mod password;
pub mod prove;

/// A password on its way through the program. It cannot be printed.
#[derive(Clone, serde::Deserialize)]
pub struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("***")
    }
}
