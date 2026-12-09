//! The one ONNX Runtime environment every model shares (only one is allowed
//! per process). Telemetry is off: nothing leaves the machine.

use std::{path::Path, sync::OnceLock};

use ort::{environment::Environment, session::Session};

use crate::read::ReadError;

static ENVIRONMENT: OnceLock<Environment> = OnceLock::new();

pub(crate) fn load_session(model_path: &Path) -> Result<Session, ReadError> {
    let load_err = |reason: String| ReadError::Load {
        path: model_path.display().to_string(),
        reason,
    };
    let env = match ENVIRONMENT.get() {
        Some(env) => env,
        None => {
            let env = ort::init()
                .with_name("duelnote")
                .with_telemetry(false)
                .build()
                .map_err(|e| load_err(e.to_string()))?;
            ENVIRONMENT.get_or_init(|| env)
        }
    };
    Session::builder(env)
        .and_then(|mut b| b.commit_from_file(model_path))
        .map_err(|e| load_err(e.to_string()))
}
