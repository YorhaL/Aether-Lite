pub const MAX_ERROR_BODY_BYTES: usize = 16_384;
pub const MAX_STREAM_PREFETCH_FRAMES: usize = 5;
pub const MAX_STREAM_PREFETCH_BYTES: usize = 16_384;

/// Hard ceiling for secondary audit stream copies, independent of forwarding.
pub const MAX_STREAM_BODY_CAPTURE_BYTES: usize = 64 * 1024 * 1024;
/// Bounds newline-delimited base64 execution frames.
pub const MAX_EXECUTION_STREAM_FRAME_LINE_BYTES: usize = 128 * 1024 * 1024;
