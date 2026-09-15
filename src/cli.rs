use std::{ffi::OsString, fmt, path::PathBuf};

use crate::config::init::Template;

pub(crate) enum Command {
    Run,
    CheckConfig(Option<PathBuf>),
    InitConfig(Option<PathBuf>, Template),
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
        [flag, arguments @ ..] if flag == "--init-config" => parse_init_config(arguments),
        [subcommand, arguments @ ..] if subcommand == "msg" => Ok(Command::Msg(arguments.to_vec())),
        [argument, ..] => Err(Error {
            argument: argument.clone(),
        }),
    }
}

/// `--full` and the path may come in either order, each at most once.
fn parse_init_config(arguments: &[OsString]) -> Result<Command, Error> {
    let mut template = Template::Overrides;
    let mut path = None;
    for argument in arguments {
        if argument == "--full" && template == Template::Overrides {
            template = Template::Full;
        } else if path.is_none() && !argument.to_string_lossy().starts_with('-') {
            path = Some(PathBuf::from(argument));
        } else {
            return Err(Error {
                argument: argument.clone(),
            });
        }
    }
    Ok(Command::InitConfig(path, template))
}

pub(crate) fn help() -> &'static str {
    // `\n\` continuations strip leading spaces, so each line is its own literal
    concat!(
        "Usage: sweets [OPTIONS]\n",
        "       sweets msg [--json] COMMAND [ARGUMENTS]\n",
        "\n",
        "Commands:\n",
        "  msg                            Communicate with the running Sweets instance\n",
        "\n",
        "Options:\n",
        "  --check-config [PATH]          Validate a named or standard sweets.lua and exit\n",
        "  --init-config [--full] [PATH]  Create a starter sweets.lua; --full copies every default\n",
        "  -h, --help                     Print help\n",
        "  -V, --version                  Print version",
    )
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
    use super::{Command, Template, parse_arguments};
    use std::{ffi::OsString, path::Path};

    fn parse(arguments: &[&str]) -> Option<Command> {
        parse_arguments(arguments.iter().map(OsString::from).collect()).ok()
    }

    #[test]
    fn init_config_never_takes_full_as_a_path() {
        for arguments in [
            ["--init-config", "--full", "out.lua"],
            ["--init-config", "out.lua", "--full"],
        ] {
            let Some(Command::InitConfig(Some(path), Template::Full)) = parse(&arguments) else {
                panic!("{arguments:?} should parse as a full copy to out.lua");
            };
            assert_eq!(path, Path::new("out.lua"));
        }
        assert!(matches!(
            parse(&["--init-config"]),
            Some(Command::InitConfig(None, Template::Overrides))
        ));
        assert!(parse(&["--init-config", "--full", "--full"]).is_none());
        assert!(parse(&["--init-config", "a.lua", "b.lua"]).is_none());
    }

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
