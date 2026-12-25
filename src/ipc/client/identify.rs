use std::{io::Write, path::PathBuf};

use sweets_ipc::{ErrorCode, Outcome, Request, RequestKind, ResponseData};

use super::{Error, server_error, transact};

pub(super) fn print_current(
    path: &PathBuf,
    json: bool,
    output: &mut impl Write,
) -> Result<(), Error> {
    let response = transact(path, request(RequestKind::InputActivity))?;
    let id = match response.outcome {
        Outcome::Success(ResponseData::InputActivity(activity)) => activity.input,
        Outcome::Error(error) => return Err(server_error(error)),
        _ => {
            return Err(Error::Protocol(
                "expected input activity snapshot".to_owned(),
            ));
        }
    };
    let Some(id) = id else {
        return Ok(());
    };
    let response = transact(path, request(RequestKind::Input(id)))?;
    match &response.outcome {
        Outcome::Success(ResponseData::Input(input)) => if json {
            writeln!(
                output,
                "{}",
                serde_json::to_string(&response).map_err(Error::Serialize)?
            )
        } else {
            writeln!(output, "{:?}: {:?}", input.id.0, input.name)
        }
        .map_err(Error::Output),
        Outcome::Error(error) if error.code == ErrorCode::NotFound => Ok(()),
        Outcome::Error(error) => Err(server_error(error.clone())),
        _ => Err(Error::Protocol("expected input device snapshot".to_owned())),
    }
}

fn request(request: RequestKind) -> Request {
    Request {
        version: sweets_ipc::PROTOCOL_VERSION,
        id: 1,
        request,
    }
}
