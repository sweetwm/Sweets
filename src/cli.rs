use std::{ffi::OsString, fmt, path::PathBuf};

pub(crate) enum Command {
    Run,
    CheckConfig(Option<PathBuf>),
    Msg(Vec<OsString>),
    Help,
    Version,
}

pub(crate) fn parse() -> Result<Command, Error> {
    parse_arguments(std::env::args_os().skip(1).collect())
}

fn parse_arguments(arguments: Vec<OsString>) -> Result<Command, Error> {
    match arguments.as_slice() {
        [] => Ok(Command::Run),
        [flag] if flag == "--help" || flag == "-h" => Ok(Command::Help),
        [flag] if flag == "--version" || flag == "-V" => Ok(Command::Version),
        [flag] if flag == "--check-config" => Ok(Command::CheckConfig(None)),
        [flag, path] if flag == "--check-config" => {
            Ok(Command::CheckConfig(Some(PathBuf::from(path))))
        }
        [subcommand, arguments @ ..] if subcommand == "msg" => Ok(Command::Msg(arguments.to_vec())),
        [argument, ..] => Err(Error {
            argument: argument.clone(),
        }),
    }
}

pub(crate) fn help() -> &'static str {
    "Usage: sweets [OPTIONS]\n\
            sweets msg [--json] COMMAND [ARGUMENTS]\n\
     \n\
     Commands:\n\
       msg                     Communicate with the running Sweets instance\n\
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

#[cfg(test)]
mod tests {
    use super::{Command, parse_arguments};
    use std::ffi::OsString;

    #[test]
    fn msg_preserves_client_arguments() {
        let command = parse_arguments(
            ["msg", "--json", "outputs"]
                .into_iter()
                .map(OsString::from)
                .collect(),
        );
        let Ok(Command::Msg(arguments)) = command else {
            panic!("msg command should parse");
        };
        assert_eq!(arguments, ["--json", "outputs"]);
    }
}
