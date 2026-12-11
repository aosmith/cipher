// Crypto module for global mesh encryption
// Phase 2: Sealed Box Encryption

pub mod authorship;
pub mod sealed_box;

pub use authorship::{now_millis, verify_authored, Authored, Authorship};
pub use sealed_box::{ContentPayload, GossipEnvelope};
