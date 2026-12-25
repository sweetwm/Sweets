use std::{
    ffi::OsString,
    fmt::{self, Display},
    io::{self, BufWriter, Write},
    path::PathBuf,
};

pub(crate) enum Command {
    Run { socket: Option<String> },
    CheckConfig(ConfigCheck),
    DumpConfigSchema,
    InitConfig(Option<PathBuf>),
    Msg(Vec<OsString>),
    Help,
    Version,
    SystemInfo { json: bool },
}

pub(crate) enum ConfigCheck {
    Resolved,
    File(PathBuf),
    Managed(PathBuf),
}

pub(crate) fn parse() -> Result<Command, Error> {
    parse_arguments(std::env::args_os().skip(1).collect())
}

fn parse_arguments(arguments: Vec<OsString>) -> Result<Command, Error> {
    match arguments.as_slice() {
        [] => Ok(Command::Run { socket: None }),
        [flag] if flag == "--socket" => Err(Error::MissingSocketName),
        [flag, name] if flag == "--socket" => {
            let name = name
                .to_str()
                .filter(|name| valid_socket_name(name))
                .ok_or(Error::InvalidSocketName)?;
            Ok(Command::Run {
                socket: Some(name.to_owned()),
            })
        }
        [flag, _, extra, ..] if flag == "--socket" => Err(Error::Unexpected(extra.clone())),
        [flag] if flag == "--help" || flag == "-h" => Ok(Command::Help),
        [flag] if flag == "--version" || flag == "-V" => Ok(Command::Version),
        [flag] if flag == "--system-info" => Ok(Command::SystemInfo { json: false }),
        [flag, json] if flag == "--system-info" && json == "--json" => {
            Ok(Command::SystemInfo { json: true })
        }
        [flag] if flag == "--dump-config-schema" => Ok(Command::DumpConfigSchema),
        [flag] if flag == "--check-config" => Ok(Command::CheckConfig(ConfigCheck::Resolved)),
        [flag, option, path] if flag == "--check-config" && option == "--managed" => Ok(
            Command::CheckConfig(ConfigCheck::Managed(PathBuf::from(path))),
        ),
        [flag, option, ..]
            if flag == "--check-config" && (option == "--managed" || option == "--socket") =>
        {
            Err(Error::Unexpected(option.clone()))
        }
        [flag, path] if flag == "--check-config" => {
            Ok(Command::CheckConfig(ConfigCheck::File(PathBuf::from(path))))
        }
        [flag, arguments @ ..] if flag == "--init-config" => parse_init_config(arguments),
        [subcommand, arguments @ ..] if subcommand == "msg" => Ok(Command::Msg(arguments.to_vec())),
        [argument, ..] => Err(Error::Unexpected(argument.clone())),
    }
}

fn valid_socket_name(name: &str) -> bool {
    !matches!(name, "" | "." | "..")
        && !name.starts_with('-')
        && !name.contains('/')
        && !name.chars().any(char::is_control)
}

/// an optional path; an error names the argument that was not accepted
fn parse_init_config(arguments: &[OsString]) -> Result<Command, Error> {
    match arguments {
        [] => Ok(Command::InitConfig(None)),
        [path] if !path.to_string_lossy().starts_with('-') => {
            Ok(Command::InitConfig(Some(PathBuf::from(path))))
        }
        [_, extra, ..] | [extra] => Err(Error::Unexpected(extra.clone())),
    }
}

/// writes one command's output. A reader that has already gone, as in `| head -1`,
/// is not an error; `println!` would panic there
pub(crate) fn output(write: impl FnOnce(&mut dyn Write) -> io::Result<()>) -> io::Result<()> {
    let mut out = BufWriter::new(io::stdout().lock());
    match write(&mut out).and_then(|()| out.flush()) {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        result => result,
    }
}

pub(crate) fn print(text: impl Display) -> io::Result<()> {
    output(|out| writeln!(out, "{text}"))
}

/// writes one line to stderr. If that fails there is nowhere left to report it
pub(crate) fn report(text: impl Display) {
    let _ = writeln!(io::stderr(), "{text}");
}

pub(crate) fn help() -> &'static str {
    // `\n\` continuations strip leading spaces, so each line is its own literal
    concat!(
        "Usage: sweets [OPTIONS]\n",
        "       sweets msg [--json] COMMAND [ARGUMENTS]\n",
        "\n",
        "Commands:\n",
        "  msg                    Communicate with the running Sweets instance\n",
        "\n",
        "Options:\n",
        "  --socket NAME         Listen on a named Wayland socket in XDG_RUNTIME_DIR\n",
        "  --check-config [PATH]  Validate a named or standard sweets.lua and exit\n",
        "  --check-config --managed PATH  Validate a candidate managed.lua with the other layers\n",
        "  --dump-config-schema  Print the supported Lua fields and built-in defaults as JSON\n",
        "  --init-config [PATH]   Create a starter sweets.lua with commented examples\n",
        "  -h, --help             Print help\n",
        "  --system-info [--json] Print local OS/build information without IPC\n",
        "  -V, --version          Print version",
    )
}

#[derive(Debug)]
pub(crate) enum Error {
    Unexpected(OsString),
    MissingSocketName,
    InvalidSocketName,
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unexpected(argument) => {
                writeln!(
                    formatter,
                    "unexpected argument `{}`",
                    argument.to_string_lossy()
                )?;
            }
            Self::MissingSocketName => writeln!(formatter, "--socket requires a name")?,
            Self::InvalidSocketName => writeln!(
                formatter,
                "invalid --socket name: use a nonempty UTF-8 filename other than . or .., without slashes, control characters, or a leading hyphen",
            )?,
        }
        formatter.write_str(help())
    }
}

#[cfg(test)]
mod tests {
    use super::{Command, parse_arguments};
    use std::{ffi::OsString, path::Path};

    fn parse(arguments: &[&str]) -> Option<Command> {
        parse_arguments(arguments.iter().map(OsString::from).collect()).ok()
    }

    #[test]
    fn init_config_never_takes_an_option_as_a_path() {
        assert!(matches!(
            parse(&["--init-config"]),
            Some(Command::InitConfig(None))
        ));
        let Some(Command::InitConfig(Some(path))) = parse(&["--init-config", "out.lua"]) else {
            panic!("--init-config out.lua should parse");
        };
        assert_eq!(path, Path::new("out.lua"));
        assert!(parse(&["--init-config", "--full"]).is_none());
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
