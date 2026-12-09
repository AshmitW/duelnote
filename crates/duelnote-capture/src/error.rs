use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("could not read {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("{0}")]
    Stream(#[from] std::io::Error),
    #[error("the video container could not be read: {0}")]
    Container(String),
    #[error("the file has no video track")]
    NoVideoTrack,
    #[error(
        "the video is {0}; Duelnote reads H.264 video (what phones, capture software and OBS record)"
    )]
    UnsupportedCodec(String),
    #[error("the H.264 setup data is malformed")]
    BadAvcConfig,
    #[error("a video packet is malformed")]
    BadPacket,
    #[error("the H.264 decoder failed: {0}")]
    Decode(String),
    #[error("{0}")]
    Device(String),
}

pub type Result<T> = std::result::Result<T, CaptureError>;
