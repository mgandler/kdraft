use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum StepError {
    #[error("{context} {}: {source}", path.display())]
    Io {
        context: &'static str,
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{file}: {msg}")]
    Kernel { file: String, msg: String },
    #[error("{file}: the model needs more than {limit_mb} MB of kernel memory (raise the STEP memory limit in Settings)")]
    MemoryLimit { file: String, limit_mb: u64 },
    #[error("{file}: stopped after {secs} s (raise the STEP time limit in Settings)")]
    Timeout { file: String, secs: u64 },
    #[error("{file}: the STEP worker failed: {msg}")]
    Worker { file: String, msg: String },
    #[error("{file}: {source}")]
    Codec {
        file: String,
        source: crate::codec::CodecError,
    },
    #[error("{file}: this build of kdraft has no STEP support (built without the `step` feature)")]
    NoKernel { file: String },
    #[error("{file}: stopped, the drawing no longer needs it")]
    Cancelled { file: String },
}

impl StepError {
    pub fn io(context: &'static str, path: &std::path::Path, source: std::io::Error) -> StepError {
        StepError::Io {
            context,
            path: path.to_path_buf(),
            source,
        }
    }
}
