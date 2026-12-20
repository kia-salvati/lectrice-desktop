//! How much memory is left, asked before a voice engine loads: sherpa-onnx ends the whole app when it can't get enough,
//! and so does the OS.

pub trait AvailableMemory: Send + Sync {
    /// What this process can still get; `None` when the OS can't tell.
    fn available_bytes(&self) -> Option<u64>;
}
