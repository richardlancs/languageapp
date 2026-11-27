//! Model inference wrapper for Clearspeak.
//!
//! Owns: the ONNX Runtime (`ort`) session wrapper, execution-provider selection
//! (CUDA on GPU hosts, CPU for dev) and the model registry (versioned model files).
//!
//! Status: Phase 0 stub. No behaviour yet; the crate exists so crate boundaries
//! and dependency direction are fixed before Phase 1 work starts.

#![forbid(unsafe_code)]
