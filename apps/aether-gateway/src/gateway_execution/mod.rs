//! Gateway execution request-lifecycle components.

mod limits;

pub use limits::{
    MAX_ERROR_BODY_BYTES, MAX_EXECUTION_STREAM_FRAME_LINE_BYTES, MAX_STREAM_BODY_CAPTURE_BYTES,
};
