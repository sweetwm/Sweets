use std::{ffi::OsString, fmt, path::PathBuf};

pub(crate) enum Command {
    Run,
    CheckConfig(Option<PathBuf>),
    Help,
    Version,
}

pub(crate) fn parse() -> Result<Command, Error> {
    let arguments = std::env::args_os().skip(1).collect::<Vec<_>>();
    match arguments.as_slice() {
        [] => Ok(Command::Run),
        [flag] if flag == "--help" || flag == "-h" => Ok(Command::Help),
        [flag] if flag == "--version" || flag == "-V" => Ok(Command::Version),
        [flag] if flag == "--check-config" => Ok(Command::CheckConfig(None)),
        [flag, path] if flag == "--check-config" => {
            Ok(Command::CheckConfig(Some(PathBuf::from(path))))
        }
        [argument, ..] => Err(Error {
            argument: argument.clone(),
        }),
    }
}

pub(crate) fn help() -> &'static str {
    "Usage: sweets [--check-config [PATH]]\n\
     \n\
     Options:\n\
       --check-config [PATH]  Validate a named or standard sweets.lua and exit\n\
       -h, --help             Print help\n\
       -V, --version          Print version"
}

#[derive(Debug)]
pub(crate) struct Error {
    argument: OsString,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "unexpected argument `{}`\n{}",
            self.argument.to_string_lossy(),
            help()
        )
    }
}
