use std::path::PathBuf;

/// Errors of the ODB++ reader. File names are paths inside the job.
#[derive(Debug, thiserror::Error)]
pub enum OdbError {
    #[error("{path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{0}")]
    Archive(String),
    #[error("{file}:{line}: {msg}")]
    Syntax {
        file: String,
        line: usize,
        msg: String,
    },
    #[error("{file}: {msg}")]
    File { file: String, msg: String },
    #[error("not an ODB++ job: {0}")]
    NotAJob(String),
    #[error("the job has several steps ({}); choose the board step (--step NAME)", .0.join(", "))]
    ChooseStep(Vec<String>),
    #[error("no step {step} in the job (steps: {})", .steps.join(", "))]
    NoStep { step: String, steps: Vec<String> },
    #[error("{0}")]
    Other(String),
}

impl OdbError {
    pub fn syntax(file: &str, line: usize, msg: impl Into<String>) -> OdbError {
        OdbError::Syntax {
            file: file.to_string(),
            line,
            msg: msg.into(),
        }
    }

    pub fn file(file: &str, msg: impl Into<String>) -> OdbError {
        OdbError::File {
            file: file.to_string(),
            msg: msg.into(),
        }
    }
}

pub type R<T> = Result<T, OdbError>;
