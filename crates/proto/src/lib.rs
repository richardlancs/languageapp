//! Generated gRPC code for `proto/scoring.proto` and `proto/freespeech.proto`.
//!
//! Both the scoring service (server) and the api-gateway (client) depend on this
//! crate, so the wire types are compiled exactly once.

#![forbid(unsafe_code)]
#![allow(missing_docs, clippy::all)]

/// `clearspeak.scoring.v1`.
pub mod scoring {
    /// Version 1 of the scoring contract.
    pub mod v1 {
        tonic::include_proto!("clearspeak.scoring.v1");
    }
}

/// `clearspeak.freespeech.v1` (Phase 3).
pub mod freespeech {
    /// Version 1 of the free-speech contract.
    pub mod v1 {
        tonic::include_proto!("clearspeak.freespeech.v1");
    }
}
